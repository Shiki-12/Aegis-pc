import { useState, type ReactNode } from "react";
import {
  BatteryCharging,
  Check,
  Clock,
  Copy,
  Cpu,
  Eye,
  EyeOff,
  HardDrive,
  KeyRound,
  Laptop,
  Layers,
  MemoryStick,
  Monitor,
  Network,
  RefreshCw,
  Server,
  ShieldAlert,
  ShieldCheck,
  Sparkles,
  Terminal,
  type LucideIcon,
} from "lucide-react";
import { formatMessage } from "../../i18n/format";
import { useI18n } from "../../i18n/I18nContext";
import type { TranslationSchema } from "../../i18n/types";
import { linuxHelperReady, supportsUacElevation } from "../../services/platform";
import type { HardwareProfile, PlatformInfo } from "../../types/agent";
import { AegisLogo } from "../AegisLogo";
import { formatUptime } from "./formatters";

interface AboutComputerSubTabProps {
  profile: HardwareProfile | null;
  platform: PlatformInfo;
  refreshing: boolean;
  onRefresh: () => void;
  onRestartAsAdmin?: () => void;
  onAskAiAboutPc: (prompt: string) => void;
}

const FASTFETCH_PALETTE = [
  "#52525B",
  "#F43F5E",
  "#10B981",
  "#F59E0B",
  "#3B82F6",
  "#A855F7",
  "#06B6D4",
  "#E4E4E7",
];

function isRealValue(v?: string | null): v is string {
  if (!v) return false;
  const trimmed = v.trim();
  if (!trimmed) return false;
  const lower = trimmed.toLowerCase();
  return (
    lower !== "n/a" &&
    lower !== "unknown" &&
    lower !== "pc windows pc" &&
    lower !== "to be filled by o.e.m." &&
    lower !== "default string" &&
    lower !== "none"
  );
}

function formatNeofetchClipboard(p: HardwareProfile, t: TranslationSchema): string {
  const hostLine = p.computerName || "PC";
  const lines = [hostLine, "-".repeat(Math.min(Math.max(hostLine.length, 10), 40))];
  const push = (label: string, val?: string | null) => {
    if (isRealValue(val)) lines.push(`${label}: ${val}`);
  };

  push(t.about.labelOs, p.osVersionFull || `${p.osName}${p.osBuild ? ` (Build ${p.osBuild})` : ""}`);
  if (isRealValue(p.model) || isRealValue(p.manufacturer)) {
    const host =
      isRealValue(p.manufacturer) && isRealValue(p.model) && !p.model.startsWith(p.manufacturer)
        ? `${p.model} (${p.manufacturer})`
        : p.model || p.manufacturer;
    push(t.about.labelHost, host);
  }
  push(
    t.about.labelSystemType,
    `${p.osArchitecture || p.architecture || "64-bit"}${p.systemType ? ` • ${p.systemType}` : ""}`,
  );
  if (p.uptimeSeconds) push(t.about.uptime, formatUptime(p.uptimeSeconds));
  if (isRealValue(p.biosVersion)) {
    push(
      t.about.labelBios,
      `${p.biosVendor ? `${p.biosVendor} ` : ""}${p.biosVersion}${p.biosReleaseDate ? ` (${p.biosReleaseDate})` : ""}`,
    );
  }
  push(t.about.labelMotherboard, p.motherboard);

  const cpuClock = p.cpuBaseMhz ? ` @ ${(p.cpuBaseMhz / 1000).toFixed(2)} GHz` : "";
  push(t.about.labelCpu, `${p.cpuModel} (${p.cpuPhysicalCores}C/${p.cpuLogicalCores}T${cpuClock})`);

  const gpus = p.gpus && p.gpus.length > 0 ? p.gpus : isRealValue(p.gpuName) ? [{ name: p.gpuName, vramGb: p.gpuVramGb, driverVersion: null }] : [];
  gpus.forEach((g, idx) => {
    const extras: string[] = [];
    if (g.vramGb != null) {
      extras.push(formatMessage(t.about.clipboardVram, { value: g.vramGb.toFixed(1) }));
    }
    if (isRealValue(g.driverVersion)) {
      extras.push(formatMessage(t.about.clipboardDriver, { version: g.driverVersion }));
    }
    push(
      gpus.length > 1 ? formatMessage(t.about.labelGpuNumbered, { index: idx + 1 }) : t.about.labelGpu,
      `${g.name}${extras.length ? ` (${extras.join(" • ")})` : ""}`,
    );
  });

  for (const d of p.displays || []) {
    const parts = [`${d.widthPx} × ${d.heightPx}`];
    if (d.refreshRateHz) parts.push(`@ ${d.refreshRateHz} Hz`);
    const meta: string[] = [];
    if (d.scalePercent) {
      meta.push(formatMessage(t.about.clipboardScale, { percent: d.scalePercent }));
    }
    if (isRealValue(d.orientation)) meta.push(d.orientation);
    push(
      t.about.labelDisplay,
      `${parts.join(" ")}${meta.length ? ` (${meta.join(" • ")})` : ""}`,
    );
  }

  const ramParts: string[] = [];
  if (p.ramInstalledGb && Math.abs(p.ramInstalledGb - p.ramTotalGb) > 0.3) {
    ramParts.push(
      formatMessage(t.about.clipboardInstalled, {
        installed: p.ramInstalledGb.toFixed(1),
        usable: p.ramTotalGb.toFixed(1),
      }),
    );
  } else {
    ramParts.push(`${p.ramTotalGb.toFixed(1)} GB`);
  }
  if (isRealValue(p.ramType) && p.ramType !== "RAM") {
    ramParts.push(`${p.ramType}${p.ramSpeedMhz ? ` @ ${p.ramSpeedMhz} MHz` : ""}`);
  }
  if (p.ramSlotsUsed != null) {
    ramParts.push(
      p.ramSlotsTotal
        ? formatMessage(t.about.clipboardSlots, {
            used: p.ramSlotsUsed,
            total: p.ramSlotsTotal,
          })
        : `${p.ramSlotsUsed} ${t.about.slotsUsed}`,
    );
  }
  push(t.about.labelMemory, ramParts.join(" • "));

  for (const drv of p.storageDrives) {
    const used = Math.max(0, drv.totalGb - drv.freeGb);
    const label = isRealValue(drv.model) ? `${drv.model} (${drv.kind})` : drv.kind;
    push(
      `${t.about.labelStorage} (${drv.mount})`,
      `${label} — ${formatMessage(t.about.clipboardUsed, {
        used: used.toFixed(1),
        total: drv.totalGb.toFixed(1),
        free: drv.freeGb.toFixed(1),
      })}`,
    );
  }

  if (p.battery) {
    const bParts: string[] = [];
    if (p.battery.chargePercent != null) bParts.push(`${p.battery.chargePercent}%`);
    bParts.push(`(${p.battery.status})`);
    if (p.battery.healthPercent != null) {
      bParts.push(
        `• ${formatMessage(t.about.clipboardHealth, { percent: p.battery.healthPercent })}`,
      );
    }
    push(t.about.labelBattery, bParts.join(" "));
  }

  const netParts = [p.primaryAdapterName, p.localIpv4, p.defaultGateway ? `GW ${p.defaultGateway}` : null].filter(isRealValue);
  if (netParts.length > 0) push(t.about.labelNetwork, netParts.join(" • "));

  return lines.join("\n");
}

function SpecRow({
  icon: Icon,
  label,
  children,
}: {
  icon: LucideIcon;
  label: string;
  children: ReactNode;
}) {
  return (
    <div className="grid grid-cols-1 items-baseline gap-0.5 py-1.5 sm:grid-cols-[136px_1fr] sm:gap-3">
      <dt className="flex items-center gap-2 text-[11.5px] font-medium aegis-text-muted">
        <Icon className="h-3.5 w-3.5 shrink-0 opacity-70" />
        <span className="truncate">{label}</span>
      </dt>
      <dd className="min-w-0 text-[12px] leading-relaxed aegis-text-primary">{children}</dd>
    </div>
  );
}

function SectionLabel({ children }: { children: ReactNode }) {
  return (
    <p className="aegis-text-muted mb-1 text-[10px] font-semibold tracking-[0.09em] uppercase opacity-65">
      {children}
    </p>
  );
}

export function AboutComputerSubTab({
  profile,
  platform,
  refreshing,
  onRefresh,
  onRestartAsAdmin,
  onAskAiAboutPc,
}: AboutComputerSubTabProps) {
  const { t } = useI18n();
  const canElevate = supportsUacElevation(platform) && Boolean(onRestartAsAdmin);
  const helperReady = linuxHelperReady(platform);
  const [copied, setCopied] = useState(false);
  const [showPlatformIds, setShowPlatformIds] = useState(false);

  if (!profile) {
    return (
      <div className="aegis-card flex min-h-[280px] flex-col items-center justify-center rounded-[24px] p-8 text-center">
        <Monitor className="aegis-text-muted h-6 w-6 animate-pulse" />
        <p className="aegis-text-muted mt-3 text-xs">{t.about.loading}</p>
      </div>
    );
  }

  const isLaptop =
    (profile.systemType || "").toLowerCase() === "laptop" || Boolean(profile.battery);
  const DeviceIcon = isLaptop ? Laptop : Server;

  const osText =
    profile.osVersionFull ||
    `${profile.osName}${profile.osDisplayVersion ? ` ${profile.osDisplayVersion}` : ""}${
      profile.osBuild ? ` (OS Build ${profile.osBuild})` : ""
    }`;

  const hostText =
    isRealValue(profile.manufacturer) &&
    isRealValue(profile.model) &&
    !profile.model.toLowerCase().startsWith(profile.manufacturer.toLowerCase())
      ? `${profile.model} (${profile.manufacturer})`
      : profile.model || profile.manufacturer;

  const sysTypeParts: string[] = [];
  if (isRealValue(profile.osArchitecture || profile.architecture)) {
    sysTypeParts.push(profile.osArchitecture || profile.architecture || "");
  }
  if (isRealValue(profile.systemType)) {
    sysTypeParts.push(profile.systemType!);
  }

  const biosText = isRealValue(profile.biosVersion)
    ? `${isRealValue(profile.biosVendor) ? `${profile.biosVendor} ` : ""}${profile.biosVersion}${
        isRealValue(profile.biosReleaseDate) ? ` (${profile.biosReleaseDate})` : ""
      }`
    : null;

  const cpuCacheParts: string[] = [];
  if (profile.cpuL2CacheKb) {
    cpuCacheParts.push(`L2 ${(profile.cpuL2CacheKb / 1024).toFixed(profile.cpuL2CacheKb % 1024 === 0 ? 0 : 1)} MB`);
  }
  if (profile.cpuL3CacheKb) {
    cpuCacheParts.push(`L3 ${(profile.cpuL3CacheKb / 1024).toFixed(profile.cpuL3CacheKb % 1024 === 0 ? 0 : 1)} MB`);
  }
  if (profile.virtualizationEnabled !== null && profile.virtualizationEnabled !== undefined) {
    cpuCacheParts.push(
      `${t.about.virtualization}: ${profile.virtualizationEnabled ? t.common.enabled : t.common.disabled}`,
    );
  }

  const gpuList =
    profile.gpus && profile.gpus.length > 0
      ? profile.gpus
      : isRealValue(profile.gpuName)
        ? [{ name: profile.gpuName, vramGb: profile.gpuVramGb, driverVersion: null, driverDate: null }]
        : [];

  const netParts: string[] = [];
  if (isRealValue(profile.primaryAdapterName)) netParts.push(profile.primaryAdapterName);
  if (isRealValue(profile.localIpv4)) netParts.push(profile.localIpv4);
  if (isRealValue(profile.defaultGateway)) netParts.push(`GW ${profile.defaultGateway}`);
  if (profile.linkSpeedMbps) netParts.push(`${profile.linkSpeedMbps} Mbps`);

  const hasPlatformIds = isRealValue(profile.deviceId) || isRealValue(profile.productId);

  const handleCopy = async () => {
    try {
      await navigator.clipboard.writeText(formatNeofetchClipboard(profile, t));
      setCopied(true);
      window.setTimeout(() => setCopied(false), 1800);
    } catch {
      // Clipboard blocked silently
    }
  };

  return (
    <div className="flex flex-col gap-3.5">
      {/* Slim Amber Standard Mode Banner (ONLY when !isAdmin and helper is not ready) */}
      {!profile.isAdmin && !helperReady && (
        <div className="flex flex-wrap items-center justify-between gap-2.5 rounded-2xl border border-amber-500/35 bg-amber-500/10 px-4 py-2.5">
          <div className="flex min-w-0 items-center gap-2.5">
            <ShieldAlert className="h-4 w-4 shrink-0 text-amber-500" />
            <p className="text-[11.5px] font-medium text-amber-800 dark:text-amber-200">
              {canElevate ? t.about.standardModeBanner : t.platform.aboutStandardNote}
            </p>
          </div>
          {canElevate && onRestartAsAdmin && (
            <button
              type="button"
              onClick={onRestartAsAdmin}
              className="shrink-0 rounded-full border border-amber-500/40 bg-amber-500/18 px-3 py-1 text-[11px] font-semibold text-amber-900 transition hover:bg-amber-500/28 dark:text-amber-100"
            >
              {t.about.restartAdminBtn}
            </button>
          )}
        </div>
      )}
      {helperReady && !profile.isAdmin && (
        <div className="flex flex-wrap items-center gap-2.5 rounded-2xl border border-emerald-500/30 bg-emerald-500/10 px-4 py-2.5">
          <ShieldCheck className="h-4 w-4 shrink-0 text-emerald-500" />
          <p className="text-[11.5px] font-medium text-emerald-800 dark:text-emerald-200">
            {t.platform.aboutHelperNote}
          </p>
        </div>
      )}

      {/* Single Apple-Glass Fastfetch / Neofetch Container */}
      <section className="aegis-card grid grid-cols-1 gap-6 rounded-[24px] p-6 lg:grid-cols-[252px_1fr] lg:gap-8 lg:p-7">
        {/* LEFT: Vertically Centered Official Logo Panel + Fastfetch Palette + Actions */}
        <div className="flex flex-col items-center lg:border-r lg:border-zinc-500/14 lg:pr-7">
          <div className="my-auto flex w-full flex-col items-center py-4 text-center">
            <AegisLogo
              size={116}
              paddingClassName="p-3.5"
              className="shadow-xl ring-1 ring-white/25"
            />

            <div className="mt-4 inline-flex items-center gap-1.5 rounded-full bg-zinc-500/14 px-2.5 py-0.5 text-[10px] font-bold tracking-wider uppercase aegis-text-primary">
              <DeviceIcon className="h-3 w-3" />
              {profile.systemType || (isLaptop ? t.about.typeLaptop : t.about.typeDesktop)}
            </div>

            {isRealValue(profile.model) && (
              <p className="aegis-text-primary mt-2 max-w-[210px] text-[13px] font-semibold leading-snug tracking-tight">
                {profile.model}
              </p>
            )}

            {/* Classic minimal 8-dot Fastfetch color strip */}
            <div className="mt-3.5 flex items-center gap-1.5" aria-hidden="true">
              {FASTFETCH_PALETTE.map((hex) => (
                <span
                  key={hex}
                  className="h-2.5 w-2.5 rounded-full ring-1 ring-black/10"
                  style={{ backgroundColor: hex }}
                />
              ))}
            </div>
          </div>

          <div className="mt-4 flex w-full flex-col gap-2 pt-2">
            <button
              type="button"
              onClick={() => onAskAiAboutPc(t.about.askAiPrompt)}
              className="inline-flex w-full items-center justify-center gap-1.5 rounded-full bg-[#141416] px-4 py-2 text-xs font-semibold text-white transition hover:bg-zinc-800"
            >
              <Sparkles className="h-3.5 w-3.5" />
              {t.about.askAiBtn}
            </button>
            <div className="grid grid-cols-2 gap-2">
              <button
                type="button"
                onClick={() => void handleCopy()}
                className="aegis-subtle-surface aegis-text-primary inline-flex items-center justify-center gap-1.5 rounded-full px-3 py-1.5 text-[11px] font-semibold transition hover:opacity-85"
              >
                {copied ? (
                  <Check className="h-3 w-3 text-emerald-500" />
                ) : (
                  <Copy className="h-3 w-3" />
                )}
                {copied ? t.common.copied : t.about.copySpecs}
              </button>
              <button
                type="button"
                disabled={refreshing}
                onClick={onRefresh}
                className="aegis-subtle-surface aegis-text-primary inline-flex items-center justify-center gap-1.5 rounded-full px-3 py-1.5 text-[11px] font-semibold transition hover:opacity-85 disabled:opacity-50"
              >
                <RefreshCw className={`h-3 w-3 ${refreshing ? "animate-spin" : ""}`} />
                {t.common.refresh}
              </button>
            </div>
          </div>
        </div>

        {/* RIGHT: Clean Grouped Fastfetch Spec Sheet (Strict Auto-Hide, Zero Visual Clutter) */}
        <div className="flex min-w-0 flex-col gap-4">
          {/* Header: Hostname + privilege badge */}
          <div className="flex flex-wrap items-center justify-between gap-2 border-b border-zinc-500/18 pb-3">
            <div className="flex min-w-0 items-center gap-2.5">
              <Terminal className="h-4 w-4 shrink-0 opacity-70 aegis-text-primary" />
              <h3 className="aegis-text-primary truncate font-mono text-[15px] font-bold tracking-tight">
                {profile.computerName}
              </h3>
            </div>
            <span
              className={`inline-flex items-center gap-1.5 rounded-full px-2.5 py-0.5 text-[10px] font-bold uppercase tracking-wide ${
                profile.isAdmin || helperReady
                  ? "bg-emerald-500/15 text-emerald-500"
                  : "border border-amber-500/30 bg-amber-500/12 text-amber-500"
              }`}
            >
              {profile.isAdmin || helperReady ? (
                <ShieldCheck className="h-3 w-3" />
              ) : (
                <ShieldAlert className="h-3 w-3" />
              )}
              {profile.isAdmin
                ? t.about.adminBadge
                : helperReady
                  ? t.about.helperBadge
                  : t.about.standardBadge}
            </span>
          </div>

          {/* Group 1: System & OS */}
          <div>
            <SectionLabel>{t.about.systemSection}</SectionLabel>
            <dl>
              {isRealValue(osText) && (
                <SpecRow icon={Layers} label={t.about.labelOs}>
                  <span className="font-medium">{osText}</span>
                </SpecRow>
              )}
              {isRealValue(hostText) && (
                <SpecRow icon={DeviceIcon} label={t.about.labelHost}>
                  <span className="font-medium">{hostText}</span>
                </SpecRow>
              )}
              {sysTypeParts.length > 0 && (
                <SpecRow icon={Terminal} label={t.about.labelSystemType}>
                  <span className="aegis-text-secondary">{sysTypeParts.join(" • ")}</span>
                </SpecRow>
              )}
              {profile.uptimeSeconds ? (
                <SpecRow icon={Clock} label={t.about.uptime}>
                  <span className="font-mono text-[11.5px] tabular-nums">
                    {formatUptime(profile.uptimeSeconds)}
                  </span>
                </SpecRow>
              ) : null}
              {biosText && (
                <SpecRow icon={KeyRound} label={t.about.labelBios}>
                  <span className="font-mono text-[11.5px] aegis-text-secondary">{biosText}</span>
                </SpecRow>
              )}
              {isRealValue(profile.motherboard) && (
                <SpecRow icon={Layers} label={t.about.labelMotherboard}>
                  <span className="aegis-text-secondary">{profile.motherboard}</span>
                </SpecRow>
              )}
            </dl>
          </div>

          {/* Group 2: Hardware & Display */}
          <div className="border-t border-zinc-500/12 pt-3.5">
            <SectionLabel>{t.about.hardwareSection}</SectionLabel>
            <dl>
              {isRealValue(profile.cpuModel) && (
                <SpecRow icon={Cpu} label={t.about.labelCpu}>
                  <div className="flex flex-wrap items-baseline gap-x-2 gap-y-0.5">
                    <span className="font-medium">{profile.cpuModel}</span>
                    <span className="font-mono text-[11px] tabular-nums aegis-text-muted">
                      {profile.cpuPhysicalCores}C/{profile.cpuLogicalCores}T
                      {profile.cpuBaseMhz ? ` • ${(profile.cpuBaseMhz / 1000).toFixed(2)} GHz` : ""}
                    </span>
                  </div>
                </SpecRow>
              )}
              {cpuCacheParts.length > 0 && (
                <SpecRow icon={Cpu} label={t.about.cacheLabel}>
                  <span className="font-mono text-[11px] aegis-text-secondary">
                    {cpuCacheParts.join(" • ")}
                  </span>
                </SpecRow>
              )}
              {gpuList.map((gpu, idx) => (
                <SpecRow
                  key={`${gpu.name}-${idx}`}
                  icon={Monitor}
                  label={
                    gpuList.length > 1
                      ? formatMessage(t.about.labelGpuNumbered, { index: idx + 1 })
                      : t.about.labelGpu
                  }
                >
                  <div className="flex flex-wrap items-baseline gap-x-2 gap-y-0.5">
                    <span className="font-medium">{gpu.name}</span>
                    {(gpu.vramGb != null || isRealValue(gpu.driverVersion)) && (
                      <span className="font-mono text-[11px] aegis-text-muted">
                        {[
                          gpu.vramGb != null
                            ? formatMessage(t.about.clipboardVram, {
                                value: gpu.vramGb.toFixed(1),
                              })
                            : null,
                          isRealValue(gpu.driverVersion) ? `v${gpu.driverVersion}` : null,
                        ]
                          .filter(Boolean)
                          .join(" • ")}
                      </span>
                    )}
                  </div>
                </SpecRow>
              ))}
              {(profile.displays || []).map((d, idx) => {
                const meta: string[] = [];
                if (d.scalePercent) meta.push(`${d.scalePercent}%`);
                if (isRealValue(d.orientation)) meta.push(d.orientation);
                return (
                  <SpecRow
                    key={`${d.name}-${idx}`}
                    icon={Monitor}
                    label={
                      (profile.displays?.length || 0) > 1
                        ? formatMessage(t.about.labelDisplayNumbered, { index: idx + 1 })
                        : t.about.labelDisplay
                    }
                  >
                    <div className="flex flex-wrap items-baseline gap-x-2">
                      <span className="font-mono text-[11.5px] font-medium tabular-nums">
                        {d.widthPx} × {d.heightPx}
                        {d.refreshRateHz ? ` @ ${d.refreshRateHz} Hz` : ""}
                      </span>
                      {meta.length > 0 && (
                        <span className="text-[11px] aegis-text-muted">{meta.join(" • ")}</span>
                      )}
                    </div>
                  </SpecRow>
                );
              })}

              {/* Memory */}
              <SpecRow icon={MemoryStick} label={t.about.labelMemory}>
                <div className="space-y-0.5">
                  <div className="flex flex-wrap items-baseline gap-x-2 gap-y-0.5">
                    {profile.ramInstalledGb &&
                    Math.abs(profile.ramInstalledGb - profile.ramTotalGb) > 0.3 ? (
                      <span className="font-medium tabular-nums">
                        {profile.ramInstalledGb.toFixed(1)} GB {t.about.installedLabel}
                        <span className="ml-1.5 font-normal aegis-text-muted">
                          ({profile.ramTotalGb.toFixed(1)} GB {t.about.usableLabel})
                        </span>
                      </span>
                    ) : (
                      <span className="font-medium tabular-nums">
                        {profile.ramTotalGb.toFixed(1)} GB
                      </span>
                    )}
                    <span className="font-mono text-[11px] aegis-text-muted">
                      {[
                        isRealValue(profile.ramType) && profile.ramType !== "RAM"
                          ? `${profile.ramType}${profile.ramSpeedMhz ? ` ${profile.ramSpeedMhz} MHz` : ""}`
                          : null,
                        profile.ramSlotsUsed != null
                          ? `${profile.ramSlotsUsed}${profile.ramSlotsTotal ? `/${profile.ramSlotsTotal}` : ""} ${t.about.slotsUsed}`
                          : null,
                      ]
                        .filter(Boolean)
                        .join(" • ")}
                    </span>
                  </div>
                  {profile.ramModules && profile.ramModules.length > 0 && (
                    <p className="font-mono text-[10.5px] aegis-text-muted">
                      {profile.ramModules
                        .map(
                          (m, i) =>
                            `${m.bankLabel || formatMessage(t.about.labelSlotNumbered, { index: i + 1 })}: ${m.capacityGb.toFixed(0)} GB${
                              m.speedMhz ? ` @ ${m.speedMhz} MHz` : ""
                            }`,
                        )
                        .join("  •  ")}
                    </p>
                  )}
                </div>
              </SpecRow>
            </dl>
          </div>

          {/* Group 3: Storage & Power */}
          {(profile.storageDrives.length > 0 || Boolean(profile.battery)) && (
            <div className="border-t border-zinc-500/12 pt-3.5">
              <SectionLabel>{t.about.storagePowerSection}</SectionLabel>
              <dl className="space-y-1">
                {profile.storageDrives.map((drive, idx) => {
                  const usedGb = Math.max(0, drive.totalGb - drive.freeGb);
                  const usedPct =
                    drive.totalGb > 0
                      ? Math.min(100, Math.round((usedGb / drive.totalGb) * 100))
                      : 0;
                  return (
                    <SpecRow
                      key={`${drive.mount}-${idx}`}
                      icon={HardDrive}
                      label={`${t.about.labelStorage} (${drive.mount})`}
                    >
                      <div className="space-y-1.5">
                        <div className="flex flex-wrap items-center justify-between gap-2">
                          <div className="flex min-w-0 items-center gap-1.5">
                            <span className="truncate font-medium">
                              {isRealValue(drive.model) ? drive.model : drive.kind}
                            </span>
                            <span className="shrink-0 rounded bg-zinc-500/14 px-1.5 py-0.2 font-mono text-[9.5px] font-semibold aegis-text-secondary">
                              {drive.kind}
                            </span>
                            {isRealValue(drive.healthStatus) && (
                              <span className="shrink-0 rounded bg-emerald-500/15 px-1.5 py-0.2 text-[9.5px] font-semibold text-emerald-500">
                                {drive.healthStatus}
                              </span>
                            )}
                          </div>
                          <span className="shrink-0 font-mono text-[10.5px] tabular-nums aegis-text-muted">
                            {usedGb.toFixed(1)} / {drive.totalGb.toFixed(1)} GB •{" "}
                            <span className="aegis-text-secondary">
                              {drive.freeGb.toFixed(1)} GB {t.about.freeShort}
                            </span>
                          </span>
                        </div>
                        <div className="h-1.5 w-full overflow-hidden rounded-full bg-zinc-500/18">
                          <div
                            className={`h-full rounded-full transition-all ${
                              usedPct >= 88
                                ? "bg-rose-500"
                                : usedPct >= 75
                                  ? "bg-amber-500"
                                  : "bg-emerald-500"
                            }`}
                            style={{ width: `${usedPct}%` }}
                          />
                        </div>
                      </div>
                    </SpecRow>
                  );
                })}

                {profile.battery && (
                  <SpecRow icon={BatteryCharging} label={t.about.labelBattery}>
                    <div className="flex flex-wrap items-baseline gap-x-2">
                      <span className="font-mono text-[11.5px] font-medium tabular-nums">
                        {profile.battery.chargePercent != null
                          ? `${profile.battery.chargePercent}%`
                          : profile.battery.status}
                      </span>
                      <span className="text-[11px] aegis-text-muted">
                        {[
                          profile.battery.chargePercent != null ? profile.battery.status : null,
                          profile.battery.healthPercent != null
                            ? `${t.about.healthWord} ${profile.battery.healthPercent}%`
                            : null,
                          profile.battery.cycleCount != null
                            ? formatMessage(t.about.cyclesUnit, {
                                count: profile.battery.cycleCount,
                              })
                            : null,
                        ]
                          .filter(Boolean)
                          .join(" • ")}
                      </span>
                    </div>
                  </SpecRow>
                )}
              </dl>
            </div>
          )}

          {/* Group 4: Network & Optional Masked Hardware IDs */}
          {(netParts.length > 0 || hasPlatformIds) && (
            <div className="border-t border-zinc-500/12 pt-3.5">
              <SectionLabel>{t.about.networkSection}</SectionLabel>
              <dl>
                {netParts.length > 0 && (
                  <SpecRow icon={Network} label={t.about.labelNetwork}>
                    <span className="font-mono text-[11px] tabular-nums aegis-text-secondary">
                      {netParts.join(" • ")}
                    </span>
                  </SpecRow>
                )}
              </dl>

              {hasPlatformIds && (
                <div className="mt-2 pt-1">
                  <button
                    type="button"
                    onClick={() => setShowPlatformIds((v) => !v)}
                    className="aegis-text-muted inline-flex items-center gap-1.5 rounded-full px-2 py-1 text-[11px] font-medium transition hover:bg-zinc-500/10 hover:opacity-95"
                  >
                    {showPlatformIds ? (
                      <EyeOff className="h-3.5 w-3.5" />
                    ) : (
                      <Eye className="h-3.5 w-3.5" />
                    )}
                    {showPlatformIds ? t.platform.hidePlatformIds : t.platform.showPlatformIds}
                  </button>

                  {showPlatformIds && (
                    <div className="aegis-subtle-surface mt-2 space-y-1 rounded-xl px-3.5 py-2.5 font-mono text-[10.5px]">
                      {isRealValue(profile.deviceId) && (
                        <p className="aegis-text-secondary break-all">
                          <span className="aegis-text-muted">{t.about.deviceIdLabel}</span>{" "}
                          {profile.deviceId}
                        </p>
                      )}
                      {isRealValue(profile.productId) && (
                        <p className="aegis-text-secondary break-all">
                          <span className="aegis-text-muted">{t.about.productIdLabel}</span>{" "}
                          {profile.productId}
                        </p>
                      )}
                    </div>
                  )}
                </div>
              )}
            </div>
          )}
        </div>
      </section>
    </div>
  );
}
