import {
  Activity,
  ArrowDown,
  ArrowUp,
  ArrowUpRight,
  Bell,
  Check,
  ChevronUp,
  Copy,
  Cpu,
  Gauge,
  HardDrive,
  LayoutGrid,
  Server,
  SlidersHorizontal,
  Sparkles,
  Thermometer,
  Wifi,
  Zap,
} from "lucide-react";
import { useState } from "react";
import type {
  AppNetworkLeaderboard,
  FleetStatusSnapshot,
  GroupedProcessesSnapshot,
  PillConfig,
} from "../types/agent";
import { useI18n } from "../i18n/I18nContext";
import { PillAppIcon } from "./PillAppIcon";
import { PillCustomizePopover } from "./PillCustomizePopover";

export type PillTab = "system" | "network" | "apps" | "fleet";

interface PillExpandedPanelProps {
  isDark: boolean;
  clockText: string;
  dateText: string;
  healthScore: number;
  cpuPercent: number;
  ramPercent: number;
  ramUsedGb: number;
  ramTotalGb: number;
  diskFreeGb: number;
  tempC: number | null;
  tempStatus: string;
  awaitingApproval: boolean;
  activeTab: PillTab;
  customizing: boolean;
  pillConfig: PillConfig;
  networkData: AppNetworkLeaderboard | null;
  activeAdapterName: string | null;
  groupedApps: GroupedProcessesSnapshot | null;
  fleetStatus: FleetStatusSnapshot | null;
  trimBusy: boolean;
  trimToast: string | null;
  activePowerMode?: string;
  canTrim?: boolean;
  onSelectPowerMode?: (mode: "saver" | "balanced" | "performance") => void;
  onSelectTab: (tab: PillTab) => void;
  onToggleCustomize: () => void;
  onChangeConfig: (next: PillConfig) => void;
  onCollapse: () => void;
  onFocusBoost: () => void;
  onOpenMainTab: (tab: string, subTab?: string) => void;
  onDismissNotice: () => void;
}

export function PillExpandedPanel({
  isDark,
  clockText,
  dateText,
  healthScore,
  cpuPercent,
  ramPercent,
  ramUsedGb,
  ramTotalGb,
  diskFreeGb,
  tempC,
  tempStatus,
  awaitingApproval,
  activeTab,
  customizing,
  pillConfig,
  networkData,
  activeAdapterName,
  groupedApps,
  fleetStatus,
  trimBusy,
  trimToast,
  activePowerMode = "balanced",
  canTrim = true,
  onSelectPowerMode,
  onSelectTab,
  onToggleCustomize,
  onChangeConfig,
  onCollapse,
  onFocusBoost,
  onOpenMainTab,
  onDismissNotice,
}: PillExpandedPanelProps) {
  const { t } = useI18n();
  const [copiedCode, setCopiedCode] = useState(false);
  const showFleetTab =
    fleetStatus !== null &&
    (fleetStatus.role !== "standalone" || fleetStatus.clientAdminNotices.length > 0);
  const pillSurface = isDark ? "aegis-pill-dark" : "aegis-pill-light";
  const tileCls = isDark
    ? "bg-white/[0.06] border border-white/[0.1]"
    : "bg-black/[0.04] border border-black/[0.07]";
  const mutedCls = isDark ? "text-zinc-400" : "text-zinc-500";
  const iconBtnCls = isDark
    ? "bg-white/[0.08] text-zinc-200 hover:bg-white/[0.15]"
    : "bg-black/[0.06] text-zinc-700 hover:bg-black/[0.12]";
  const segWrapCls = isDark ? "bg-white/[0.08]" : "bg-black/[0.06]";
  const segActiveCls = isDark ? "bg-white text-[#141416]" : "bg-[#141416] text-white";
  const trackCls = isDark ? "bg-white/12" : "bg-black/10";

  const barTone = (pct: number) =>
    pct >= 85 ? "bg-rose-500" : pct >= 68 ? "bg-amber-400" : isDark ? "bg-emerald-400" : "bg-[#141416]";

  const topNet = networkData?.apps.slice(0, 4) ?? [];
  const maxNetBps = Math.max(1, topNet[0]?.totalBps ?? 1);
  const topApps = groupedApps?.apps.slice(0, 5) ?? [];
  const maxAppRam = Math.max(1, topApps[0]?.totalRamMb ?? 1);

  return (
    <div
      className={`${pillSurface} aegis-pill-enter flex h-[324px] w-[376px] flex-col overflow-hidden rounded-[26px] p-3.5 select-none`}
    >
      {/* Header — drag region strictly separated from buttons */}
      <div className="flex shrink-0 items-center justify-between gap-2 pb-2.5">
        <div
          data-tauri-drag-region
          className="flex min-w-0 flex-1 cursor-grab items-baseline gap-2 active:cursor-grabbing"
        >
          <span
            data-tauri-drag-region
            className="text-[19px] font-semibold tracking-tight tabular-nums"
          >
            {clockText}
          </span>
          <span
            data-tauri-drag-region
            className={`truncate text-[10.5px] font-medium ${mutedCls}`}
          >
            {dateText}
          </span>
          <span
            data-tauri-drag-region
            className={`shrink-0 rounded-full px-1.5 py-0.5 text-[9.5px] font-bold tabular-nums ${
              healthScore >= 80
                ? "bg-emerald-500/18 text-emerald-400"
                : healthScore >= 60
                  ? "bg-amber-500/20 text-amber-400"
                  : "bg-rose-500/20 text-rose-400"
            }`}
          >
            {healthScore}
          </span>
        </div>

        <div className="relative z-20 flex shrink-0 items-center gap-1">
          <button
            type="button"
            onClick={onToggleCustomize}
            title={t.pill.customizeTitle}
            className={`inline-flex h-6.5 w-6.5 items-center justify-center rounded-full transition ${
              customizing ? segActiveCls : iconBtnCls
            }`}
          >
            <SlidersHorizontal className="h-3.5 w-3.5" />
          </button>
          <button
            type="button"
            onClick={() => onOpenMainTab("health")}
            title={t.pill.expandTooltip}
            className={`inline-flex h-6.5 w-6.5 items-center justify-center rounded-full transition ${iconBtnCls}`}
          >
            <ArrowUpRight className="h-3.5 w-3.5" />
          </button>
          <button
            type="button"
            onClick={onCollapse}
            title={t.pill.collapseTooltip}
            className={`inline-flex h-6.5 w-6.5 items-center justify-center rounded-full transition ${iconBtnCls}`}
          >
            <ChevronUp className="h-3.5 w-3.5" />
          </button>
        </div>
      </div>

      {/* Segmented Tab Switcher */}
      {!customizing && (
        <div
          className={`mb-2.5 grid shrink-0 gap-1 rounded-full p-1 ${segWrapCls} ${
            showFleetTab ? "grid-cols-4" : "grid-cols-3"
          }`}
        >
          {(
            [
              { id: "system", label: t.pill.tabSystem, icon: Activity },
              { id: "network", label: t.pill.tabNetwork, icon: Wifi },
              { id: "apps", label: t.pill.tabApps, icon: LayoutGrid },
              ...(showFleetTab
                ? [{ id: "fleet" as const, label: t.pill.tabFleet, icon: Server }]
                : []),
            ] as const
          ).map((tabItem) => {
            const Icon = tabItem.icon;
            const active = activeTab === tabItem.id;
            return (
              <button
                key={tabItem.id}
                type="button"
                onClick={() => onSelectTab(tabItem.id)}
                className={`inline-flex items-center justify-center gap-1.5 rounded-full py-1 text-[11px] font-semibold transition ${
                  active ? segActiveCls : `${mutedCls} hover:opacity-90`
                }`}
              >
                <Icon className="h-3 w-3" />
                {tabItem.label}
              </button>
            );
          })}
        </div>
      )}

      {/* Body */}
      <div className="aegis-scroll min-h-0 flex-1 overflow-y-auto pr-0.5">
        {customizing ? (
          <PillCustomizePopover
            config={pillConfig}
            isDark={isDark}
            onChange={onChangeConfig}
          />
        ) : activeTab === "system" ? (
          <div className="flex h-full flex-col justify-between gap-2">
            <div className="grid grid-cols-2 gap-2">
              <div className={`rounded-2xl p-2.5 ${tileCls}`}>
                <div className={`flex items-center gap-1 text-[10px] font-semibold ${mutedCls}`}>
                  <Cpu className="h-3 w-3" />
                  CPU
                </div>
                <p className="mt-1 text-lg font-semibold leading-none tabular-nums">
                  {cpuPercent}%
                </p>
                <div className={`mt-2 h-1 w-full overflow-hidden rounded-full ${trackCls}`}>
                  <div
                    className={`h-full rounded-full transition-all duration-300 ${barTone(cpuPercent)}`}
                    style={{ width: `${Math.max(4, Math.min(100, cpuPercent))}%` }}
                  />
                </div>
              </div>

              <div className={`rounded-2xl p-2.5 ${tileCls}`}>
                <div className={`flex items-center gap-1 text-[10px] font-semibold ${mutedCls}`}>
                  <Gauge className="h-3 w-3" />
                  RAM
                </div>
                <div className="mt-1 flex items-baseline justify-between gap-1">
                  <p className="text-lg font-semibold leading-none tabular-nums">{ramPercent}%</p>
                  <span className={`text-[9.5px] tabular-nums ${mutedCls}`}>
                    {ramUsedGb}/{ramTotalGb}G
                  </span>
                </div>
                <div className={`mt-2 h-1 w-full overflow-hidden rounded-full ${trackCls}`}>
                  <div
                    className={`h-full rounded-full transition-all duration-300 ${barTone(ramPercent)}`}
                    style={{ width: `${Math.max(4, Math.min(100, ramPercent))}%` }}
                  />
                </div>
              </div>

              <div className={`rounded-2xl p-2.5 ${tileCls}`}>
                <div className={`flex items-center gap-1 text-[10px] font-semibold ${mutedCls}`}>
                  <HardDrive className="h-3 w-3" />
                  {t.pill.diskLabel}
                </div>
                <p className="mt-1 text-lg font-semibold leading-none tabular-nums">
                  {diskFreeGb}G
                </p>
                <p className={`mt-1.5 text-[9.5px] ${mutedCls}`}>{t.pill.availableSpace}</p>
              </div>

              <div className={`rounded-2xl p-2.5 ${tileCls}`}>
                <div className={`flex items-center gap-1 text-[10px] font-semibold ${mutedCls}`}>
                  <Thermometer className="h-3 w-3" />
                  {t.settings.slotThermal}
                </div>
                <p className="mt-1 text-lg font-semibold leading-none tabular-nums">
                  {tempC !== null ? `${Math.round(tempC)}°C` : "—"}
                </p>
                <p className={`mt-1.5 text-[9.5px] ${mutedCls}`}>
                  {tempC !== null ? tempStatus : t.pill.openDetails}
                </p>
              </div>
            </div>

            {trimToast && (
              <div className="rounded-xl border border-emerald-500/30 bg-emerald-500/15 px-3 py-1.5 text-center text-[10.5px] font-semibold text-emerald-400">
                {trimToast}
              </div>
            )}

            {onSelectPowerMode && (
              <div className={`grid grid-cols-3 gap-1 rounded-full p-0.5 ${segWrapCls}`}>
                {(
                  [
                    { key: "saver", label: t.common.powerSaver },
                    { key: "balanced", label: t.common.powerBalanced },
                    { key: "performance", label: t.common.powerPerformance },
                  ] as const
                ).map((m) => (
                  <button
                    key={m.key}
                    type="button"
                    onClick={() => onSelectPowerMode(m.key)}
                    className={`rounded-full py-1 text-[9.5px] font-semibold transition ${
                      activePowerMode === m.key
                        ? segActiveCls
                        : `${mutedCls} hover:opacity-90`
                    }`}
                  >
                    {m.label}
                  </button>
                ))}
              </div>
            )}

            <div className="grid grid-cols-2 gap-2">
              {canTrim && (
                <button
                  type="button"
                  disabled={trimBusy}
                  onClick={onFocusBoost}
                  className={`inline-flex items-center justify-center gap-1.5 rounded-full py-2 text-[11px] font-semibold transition disabled:opacity-50 ${
                    isDark
                      ? "bg-white/[0.1] text-white hover:bg-white/[0.16]"
                      : "bg-black/[0.07] text-[#141416] hover:bg-black/[0.12]"
                  }`}
                >
                  <Zap className="h-3.5 w-3.5 text-amber-400" />
                  {trimBusy ? t.pill.trimming : t.pill.focusBoost}
                </button>
              )}

              {awaitingApproval ? (
                <button
                  type="button"
                  onClick={() => onOpenMainTab("plan")}
                  className="inline-flex items-center justify-center gap-1 rounded-full bg-amber-400 py-2 text-[11px] font-bold text-zinc-950 transition hover:bg-amber-300"
                >
                  <Sparkles className="h-3.5 w-3.5" />
                  {t.pill.reviewPlan}
                </button>
              ) : (
                <button
                  type="button"
                  onClick={() => onOpenMainTab("deep-audit")}
                  className={`inline-flex items-center justify-center gap-1.5 rounded-full py-2 text-[11px] font-semibold transition ${segActiveCls}`}
                >
                  <Sparkles className="h-3.5 w-3.5" />
                  {t.pill.deepAudit}
                </button>
              )}
            </div>
          </div>
        ) : activeTab === "network" ? (
          <div className="flex h-full flex-col justify-between gap-2">
            <div>
              <div className={`mb-2 flex items-center justify-between rounded-2xl px-3 py-2 ${tileCls}`}>
                <div className="flex items-center gap-3 tabular-nums">
                  <span className="inline-flex items-center gap-1 text-xs font-bold">
                    <ArrowDown className="h-3.5 w-3.5 text-emerald-400" />
                    {(((networkData?.totalDownloadBps ?? 0) * 8) / 1_000_000).toFixed(1)} Mbps
                  </span>
                  <span className={`inline-flex items-center gap-1 text-xs font-semibold ${mutedCls}`}>
                    <ArrowUp className="h-3.5 w-3.5 text-sky-400" />
                    {(((networkData?.totalUploadBps ?? 0) * 8) / 1_000_000).toFixed(1)} Mbps
                  </span>
                </div>
                <span className={`max-w-[90px] truncate text-[9.5px] font-medium ${mutedCls}`}>
                  {activeAdapterName ?? t.pill.wifiFallback}
                </span>
              </div>

              <div className="space-y-1.5">
                {topNet.length === 0 ? (
                  <p className={`py-6 text-center text-[11px] ${mutedCls}`}>{t.pill.noTraffic}</p>
                ) : (
                  topNet.map((app) => {
                    const pct = Math.max(6, Math.min(100, (app.totalBps / maxNetBps) * 100));
                    return (
                      <div key={app.appKey} className="flex items-center gap-2.5 px-1">
                        <PillAppIcon
                          iconDataUrl={app.iconDataUrl}
                          processName={app.processName}
                          isDark={isDark}
                          size={24}
                        />
                        <div className="min-w-0 flex-1">
                          <div className="flex items-center justify-between gap-2 text-[11px]">
                            <span className="truncate font-semibold">{app.friendlyName}</span>
                            <span className="shrink-0 font-semibold tabular-nums">
                              ↓{app.downloadMbps.toFixed(1)}
                              <span className={`ml-0.5 text-[9px] font-normal ${mutedCls}`}>
                                Mbps
                              </span>
                            </span>
                          </div>
                          <div className={`mt-1 h-1 w-full overflow-hidden rounded-full ${trackCls}`}>
                            <div
                              className="h-full rounded-full bg-sky-400 transition-all duration-300"
                              style={{ width: `${pct}%` }}
                            />
                          </div>
                        </div>
                      </div>
                    );
                  })
                )}
              </div>
            </div>

            <button
              type="button"
              onClick={() => onOpenMainTab("details", "network")}
              className={`self-end text-[10.5px] font-semibold transition hover:underline ${mutedCls}`}
            >
              {t.pill.viewNetDetails}
            </button>
          </div>
        ) : activeTab === "apps" ? (
          <div className="flex h-full flex-col justify-between gap-2">
            <div className="space-y-1.5">
              {topApps.length === 0 ? (
                <p className={`py-10 text-center text-[11px] ${mutedCls}`}>
                  {t.pill.loadingApps}
                </p>
              ) : (
                topApps.map((app) => {
                  const pct = Math.max(6, Math.min(100, (app.totalRamMb / maxAppRam) * 100));
                  const barCls =
                    app.severity === "HEAVY"
                      ? "bg-rose-500"
                      : app.severity === "MODERATE"
                        ? "bg-amber-400"
                        : "bg-sky-400";
                  return (
                    <div key={app.appKey} className="flex items-center gap-2.5 px-1">
                      <PillAppIcon
                        iconDataUrl={app.iconDataUrl}
                        processName={app.processName}
                        isDark={isDark}
                        size={24}
                      />
                      <div className="min-w-0 flex-1">
                        <div className="flex items-center justify-between gap-2 text-[11px]">
                          <div className="flex min-w-0 items-center gap-1.5">
                            <span className="truncate font-semibold">{app.friendlyName}</span>
                            {app.processCount > 1 && (
                              <span className={`shrink-0 text-[9.5px] tabular-nums ${mutedCls}`}>
                                {app.processCount}
                              </span>
                            )}
                          </div>
                          <div className="flex shrink-0 items-baseline gap-2 tabular-nums">
                            <span className="font-semibold">
                              {app.totalRamMb >= 1024
                                ? `${(app.totalRamMb / 1024).toFixed(1)}G`
                                : `${Math.round(app.totalRamMb)}M`}
                            </span>
                            <span className={`text-[9.5px] ${mutedCls}`}>
                              {app.totalCpuPercent.toFixed(0)}%
                            </span>
                          </div>
                        </div>
                        <div className={`mt-1 h-1 w-full overflow-hidden rounded-full ${trackCls}`}>
                          <div
                            className={`h-full rounded-full transition-all duration-300 ${barCls}`}
                            style={{ width: `${pct}%` }}
                          />
                        </div>
                      </div>
                    </div>
                  );
                })
              )}
            </div>

            <button
              type="button"
              onClick={() => onOpenMainTab("details", "processes")}
              className={`self-end text-[10.5px] font-semibold transition hover:underline ${mutedCls}`}
            >
              {t.pill.manageProcesses}
            </button>
          </div>
        ) : activeTab === "fleet" && fleetStatus ? (
          <div className="flex h-full flex-col justify-between gap-2">
            {fleetStatus.role === "server" ? (
              <div className="space-y-2">
                <div className="grid grid-cols-3 gap-1.5">
                  <div className={`rounded-2xl p-2 text-center ${tileCls}`}>
                    <p className={`text-[9.5px] font-semibold ${mutedCls}`}>{t.pill.fleetOnline}</p>
                    <p className="mt-0.5 text-sm font-bold text-emerald-400 tabular-nums">
                      {fleetStatus.nodes.filter((n) => n.status === "ONLINE").length}/
                      {fleetStatus.nodes.length}
                    </p>
                  </div>
                  <div className={`rounded-2xl p-2 text-center ${tileCls}`}>
                    <p className={`text-[9.5px] font-semibold ${mutedCls}`}>{t.pill.fleetFlagged}</p>
                    <p className="mt-0.5 text-sm font-bold text-amber-400 tabular-nums">
                      {fleetStatus.nodes.filter((n) => n.flags.length > 0).length}
                    </p>
                  </div>
                  <div className={`rounded-2xl p-2 text-center ${tileCls}`}>
                    <p className={`text-[9.5px] font-semibold ${mutedCls}`}>{t.pill.fleetHighLoad}</p>
                    <p className="mt-0.5 text-sm font-bold text-rose-400 tabular-nums">
                      {
                        fleetStatus.nodes.filter(
                          (n) => n.status === "ONLINE" && (n.ramPercent >= 85 || n.cpuPercent >= 85),
                        ).length
                      }
                    </p>
                  </div>
                </div>

                {fleetStatus.joinCode && (
                  <div className={`flex items-center justify-between rounded-2xl px-3 py-2 ${tileCls}`}>
                    <div className="min-w-0">
                      <p className={`text-[9.5px] ${mutedCls}`}>
                        {fleetStatus.serverIp}:{fleetStatus.serverPort}
                      </p>
                      <p className="font-mono text-xs font-bold tracking-wider">
                        {t.pill.fleetJoinCode}: {fleetStatus.joinCode}
                      </p>
                    </div>
                    <button
                      type="button"
                      onClick={() => {
                        if (fleetStatus.joinCode) {
                          void navigator.clipboard.writeText(fleetStatus.joinCode);
                          setCopiedCode(true);
                          window.setTimeout(() => setCopiedCode(false), 1600);
                        }
                      }}
                      className={`inline-flex items-center gap-1 rounded-full px-2.5 py-1 text-[10px] font-semibold ${iconBtnCls}`}
                    >
                      {copiedCode ? <Check className="h-3 w-3 text-emerald-400" /> : <Copy className="h-3 w-3" />}
                      {copiedCode ? t.pill.fleetCopied : t.common.copy}
                    </button>
                  </div>
                )}

                <div className="space-y-1">
                  {fleetStatus.nodes.filter((n) => n.flags.length > 0 || n.ramPercent >= 85 || n.cpuPercent >= 85).length === 0 ? (
                    <p className={`py-3 text-center text-[11px] ${mutedCls}`}>{t.pill.fleetAllHealthy}</p>
                  ) : (
                    fleetStatus.nodes
                      .filter((n) => n.flags.length > 0 || n.ramPercent >= 85 || n.cpuPercent >= 85)
                      .slice(0, 3)
                      .map((n) => (
                        <div
                          key={n.nodeId}
                          className={`flex items-center justify-between rounded-xl px-2.5 py-1.5 text-[10.5px] ${tileCls}`}
                        >
                          <span className="truncate font-semibold">{n.displayName}</span>
                          <span className="shrink-0 font-mono text-[10px] tabular-nums text-amber-400">
                            CPU {n.cpuPercent}% • RAM {n.ramPercent}%
                          </span>
                        </div>
                      ))
                  )}
                </div>
              </div>
            ) : (
              <div className="space-y-2">
                <div className={`flex items-center justify-between rounded-2xl px-3 py-2 ${tileCls}`}>
                  <div className="min-w-0">
                    <p className={`text-[9.5px] font-semibold ${mutedCls}`}>
                      {t.pill.fleetManagedBy}
                    </p>
                    <p className="truncate text-xs font-bold">
                      {fleetStatus.clientServerName || t.pill.fleetHubFallback}
                    </p>
                  </div>
                  <span className="shrink-0 font-mono text-[10px] text-emerald-400">
                    {fleetStatus.clientLastHeartbeatAt || t.pill.fleetLiveBadge}
                  </span>
                </div>

                {fleetStatus.clientAdminNotices.length === 0 ? (
                  <p className={`py-6 text-center text-[11px] ${mutedCls}`}>
                    {t.pill.fleetNoNotices}
                  </p>
                ) : (
                  <div className="space-y-1.5">
                    {fleetStatus.clientAdminNotices.slice(0, 3).map((notice) => (
                      <div
                        key={notice.id}
                        className="rounded-xl border border-amber-400/35 bg-amber-400/12 px-2.5 py-2 text-[10.5px]"
                      >
                        <div className="flex items-center justify-between gap-2">
                          <span className="inline-flex items-center gap-1 font-bold text-amber-400">
                            <Bell className="h-3 w-3" />
                            {notice.title}
                          </span>
                          <span className={`font-mono text-[9px] ${mutedCls}`}>
                            {notice.timestamp}
                          </span>
                        </div>
                        <p className="mt-0.5 line-clamp-2 text-[10px] opacity-90">
                          {notice.message}
                        </p>
                      </div>
                    ))}
                  </div>
                )}
              </div>
            )}

            <div className="flex items-center justify-between gap-2">
              {fleetStatus.role === "client" && fleetStatus.clientAdminNotices.length > 0 ? (
                <button
                  type="button"
                  onClick={onDismissNotice}
                  className={`text-[10.5px] font-semibold hover:underline ${mutedCls}`}
                >
                  {t.pill.fleetClearNotice}
                </button>
              ) : (
                <span />
              )}
              <button
                type="button"
                onClick={() => onOpenMainTab("fleet")}
                className={`text-[10.5px] font-semibold hover:underline ${mutedCls}`}
              >
                {fleetStatus.role === "server" ? t.pill.fleetOpenHub : t.pill.fleetOpenView} →
              </button>
            </div>
          </div>
        ) : null}
      </div>
    </div>
  );
}
