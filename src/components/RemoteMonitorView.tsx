import { useEffect, useState } from "react";
import QRCode from "qrcode";
import {
  Check,
  Copy,
  ExternalLink,
  Globe,
  KeyRound,
  Power,
  RefreshCw,
  ShieldCheck,
  Smartphone,
  Terminal,
  Wifi,
  AlertTriangle,
} from "lucide-react";
import { formatMessage } from "../i18n/format";
import { useI18n } from "../i18n/I18nContext";
import { aegisBridge } from "../services/aegisBridge";
import { isLinuxPlatform, isWindowsPlatform } from "../services/platform";
import type { PlatformInfo, RemoteMonitorStatus } from "../types/agent";

interface RemoteMonitorViewProps {
  platform: PlatformInfo;
  status: RemoteMonitorStatus;
  onStatusChange: (next: RemoteMonitorStatus) => void;
}

const WINDOWS_CLOUDFLARED_INSTALL_CMD = "winget install Cloudflare.cloudflared";
const CLOUDFLARED_DOCS_HINT = "https://developers.cloudflare.com/cloudflare-one/connections/connect-networks/downloads/";

function linuxCloudflaredInstallCommand(platform: PlatformInfo): string {
  const distro = `${platform.distro} ${platform.osVersion}`.toLowerCase();
  if (distro.includes("arch") || distro.includes("manjaro")) {
    return "sudo pacman -S cloudflared";
  }
  if (
    distro.includes("fedora") ||
    distro.includes("rhel") ||
    distro.includes("red hat") ||
    distro.includes("centos") ||
    distro.includes("rocky") ||
    distro.includes("alma")
  ) {
    return "sudo dnf install cloudflared";
  }
  if (distro.includes("suse") || distro.includes("opensuse")) {
    return "sudo zypper install cloudflared";
  }
  if (
    distro.includes("debian") ||
    distro.includes("ubuntu") ||
    distro.includes("mint") ||
    distro.includes("pop")
  ) {
    return "sudo apt install cloudflared";
  }
  return CLOUDFLARED_DOCS_HINT;
}

export function RemoteMonitorView({
  platform,
  status,
  onStatusChange,
}: RemoteMonitorViewProps) {
  const { t } = useI18n();
  const windowsPlatform = isWindowsPlatform(platform);
  const linuxPlatform = isLinuxPlatform(platform);
  const cloudflaredInstallCmd = windowsPlatform
    ? WINDOWS_CLOUDFLARED_INSTALL_CMD
    : linuxPlatform
      ? linuxCloudflaredInstallCommand(platform)
      : CLOUDFLARED_DOCS_HINT;
  const cloudflaredInstallKey = "cloudflared-install";
  const [busy, setBusy] = useState(false);
  const [wantTunnel, setWantTunnel] = useState(
    status.tunnelState === "STARTING" || status.tunnelState === "CONNECTED",
  );
  const [qrMode, setQrMode] = useState<"local" | "public">("local");
  const [qrDataUrl, setQrDataUrl] = useState<string>("");
  const [copiedKey, setCopiedKey] = useState<string | null>(null);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);

  // Auto-select tunnel tab when tunnel becomes connected
  useEffect(() => {
    if (status.publicUrlWithToken && qrMode === "local" && wantTunnel) {
      setQrMode("public");
    } else if (!status.publicUrlWithToken && qrMode === "public") {
      setQrMode("local");
    }
  }, [qrMode, status.publicUrlWithToken, wantTunnel]);

  const activeQrUrl =
    qrMode === "public" && status.publicUrlWithToken
      ? status.publicUrlWithToken
      : status.localUrlWithToken ?? status.localUrl ?? "";

  const activeDisplayUrl =
    qrMode === "public" && status.publicUrl
      ? status.publicUrl
      : status.localUrl ?? "";

  // Generate offline pure SVG QR code whenever target URL updates
  useEffect(() => {
    let cancelled = false;
    if (!status.running || !activeQrUrl) {
      setQrDataUrl("");
      return;
    }

    QRCode.toDataURL(activeQrUrl, {
      margin: 1,
      width: 220,
      color: {
        dark: "#141416",
        light: "#FFFFFF",
      },
    })
      .then((dataUrl) => {
        if (!cancelled) setQrDataUrl(dataUrl);
      })
      .catch(() => {
        if (!cancelled) setQrDataUrl("");
      });

    return () => {
      cancelled = true;
    };
  }, [activeQrUrl, status.running]);

  const copyText = (key: string, text: string) => {
    if (typeof navigator === "undefined" || !navigator.clipboard) return;
    void navigator.clipboard.writeText(text).then(() => {
      setCopiedKey(key);
      window.setTimeout(() => {
        setCopiedKey((prev) => (prev === key ? null : prev));
      }, 1800);
    });
  };

  const handleToggleServer = async () => {
    setBusy(true);
    setErrorMsg(null);
    try {
      if (status.running) {
        const next = await aegisBridge.stopRemoteMonitor();
        setWantTunnel(false);
        onStatusChange(next);
      } else {
        const next = await aegisBridge.startRemoteMonitor(wantTunnel);
        onStatusChange(next);
      }
    } catch (err) {
      setErrorMsg(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  const handleToggleTunnel = async () => {
    const nextTunnel = !wantTunnel;
    setWantTunnel(nextTunnel);
    setErrorMsg(null);

    if (!status.running) return;
    setBusy(true);
    try {
      // Restart cleanly with updated tunnel preference
      const next = await aegisBridge.startRemoteMonitor(nextTunnel);
      onStatusChange(next);
    } catch (err) {
      setErrorMsg(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  const handleRegeneratePin = async () => {
    setBusy(true);
    setErrorMsg(null);
    try {
      const next = await aegisBridge.regenerateRemotePin();
      onStatusChange(next);
    } catch (err) {
      setErrorMsg(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  const handleToggleRemoteControl = async () => {
    setBusy(true);
    setErrorMsg(null);
    try {
      const next = await aegisBridge.setRemoteControlEnabled(!status.remoteControlEnabled);
      onStatusChange(next);
    } catch (err) {
      setErrorMsg(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  const handleKillSwitch = async () => {
    setBusy(true);
    setErrorMsg(null);
    try {
      const next = await aegisBridge.stopRemoteMonitor();
      setWantTunnel(false);
      onStatusChange(next);
    } catch (err) {
      setErrorMsg(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  const tunnelBadge = (() => {
    if (!status.running)
      return { label: t.remote.standby, cls: "aegis-subtle-surface aegis-text-muted" };
    if (status.tunnelState === "CONNECTED") {
      return {
        label: t.remote.tunnelActive,
        cls: "bg-emerald-500/15 text-emerald-600 border border-emerald-500/25",
      };
    }
    if (status.tunnelState === "STARTING") {
      return {
        label: t.remote.tunnelConnecting,
        cls: "bg-amber-500/15 text-amber-600 border border-amber-500/30",
      };
    }
    if (status.tunnelState === "UNAVAILABLE") {
      return {
        label: t.remote.tunnelUnavailable,
        cls: "bg-amber-500/15 text-amber-600 border border-amber-500/30",
      };
    }
    if (status.tunnelState === "ERROR") {
      return {
        label: t.remote.tunnelError,
        cls: "bg-rose-500/15 text-rose-600 border border-rose-500/30",
      };
    }
    return { label: t.remote.tunnelOff, cls: "aegis-subtle-surface aegis-text-muted" };
  })();

  return (
    <div className="flex flex-col gap-5 pb-6">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div>
          <h2 className="aegis-glass-heading flex items-center gap-2 text-lg font-semibold tracking-tight">
            <Smartphone className="h-4.5 w-4.5" />
            {t.remote.title}
          </h2>
          <p className="aegis-glass-label text-xs">{t.remote.subtitle}</p>
        </div>

        <span
          className={`inline-flex items-center gap-1.5 rounded-full px-3 py-1 text-[11px] font-semibold ${
            status.running
              ? "border border-emerald-500/30 bg-emerald-500/15 text-emerald-600"
              : "aegis-subtle-surface aegis-text-muted"
          }`}
        >
          <span
            className={`h-1.5 w-1.5 rounded-full ${
              status.running ? "bg-emerald-500" : "bg-zinc-400"
            }`}
          />
          {status.running
            ? formatMessage(t.remote.activeWithClients, { count: status.connectedClients })
            : t.remote.offNoOverhead}
        </span>
      </div>

      {errorMsg && (
        <div className="flex items-center gap-2 rounded-2xl border border-rose-500/35 bg-rose-500/12 px-4 py-2.5 text-xs font-medium text-rose-600">
          <AlertTriangle className="h-4 w-4 shrink-0" />
          <span>{errorMsg}</span>
        </div>
      )}

      <div className="grid grid-cols-1 items-start gap-4 lg:grid-cols-12">
        {/* Left Column: Controls & Security */}
        <div className="flex flex-col gap-4 lg:col-span-7">
          <section className="aegis-card flex flex-col gap-4 rounded-[24px] p-5">
            <div className="flex items-center justify-between gap-4">
              <div className="flex items-start gap-3">
                <span className="aegis-subtle-surface aegis-text-primary flex h-10 w-10 shrink-0 items-center justify-center rounded-2xl">
                  <Wifi className="h-4.5 w-4.5" />
                </span>
                <div>
                  <h3 className="aegis-text-primary text-sm font-semibold">
                    {t.remote.localWifiTitle}
                  </h3>
                  <p className="aegis-text-muted mt-0.5 text-xs">
                    {formatMessage(t.remote.localWifiSub, { port: status.port })}
                  </p>
                </div>
              </div>

              <button
                type="button"
                disabled={busy}
                onClick={() => void handleToggleServer()}
                className={`inline-flex shrink-0 items-center gap-1.5 rounded-full px-4 py-2 text-xs font-semibold transition disabled:opacity-50 ${
                  status.running
                    ? "border border-emerald-500/30 bg-emerald-500/15 text-emerald-700 hover:bg-emerald-500/25"
                    : "bg-[#141416] text-white hover:bg-zinc-800"
                }`}
              >
                <Power className="h-3.5 w-3.5" />
                {status.running ? t.common.active : t.remote.enable}
              </button>
            </div>

            <div className="border-t border-zinc-500/12 pt-4">
              <div className="flex flex-wrap items-start justify-between gap-3">
                <div className="flex items-start gap-3">
                  <span className="aegis-subtle-surface aegis-text-primary flex h-10 w-10 shrink-0 items-center justify-center rounded-2xl">
                    <Globe className="h-4.5 w-4.5" />
                  </span>
                  <div>
                    <div className="flex flex-wrap items-center gap-2">
                      <h3 className="aegis-text-primary text-sm font-semibold">
                        {t.remote.internetTunnelTitle}
                      </h3>
                      <span
                        className={`rounded-full px-2 py-0.5 text-[10px] font-semibold ${tunnelBadge.cls}`}
                      >
                        {tunnelBadge.label}
                      </span>
                    </div>
                    <p className="aegis-text-muted mt-0.5 text-xs">
                      {t.remote.internetTunnelSub}
                    </p>
                  </div>
                </div>

                <button
                  type="button"
                  disabled={busy}
                  onClick={() => void handleToggleTunnel()}
                  role="switch"
                  aria-checked={wantTunnel}
                  className={`relative h-7 w-12 shrink-0 rounded-full transition-colors ${
                    wantTunnel ? "bg-[#141416]" : "bg-zinc-400/35"
                  }`}
                >
                  <span
                    className={`absolute top-1 h-5 w-5 rounded-full bg-white shadow transition-transform ${
                      wantTunnel ? "left-6" : "left-1"
                    }`}
                  />
                </button>
              </div>

              {!status.cloudflaredInstalled && (
                <div className="aegis-subtle-surface mt-3 flex flex-col gap-2 rounded-2xl p-3">
                  <div className="flex items-center gap-2 text-[11px] font-semibold text-amber-600">
                    <Terminal className="h-3.5 w-3.5 shrink-0" />
                    <span>
                      {windowsPlatform
                        ? t.remote.cloudflaredOptionalWindows
                        : t.remote.cloudflaredOptionalGeneric}
                    </span>
                  </div>
                  <div className="flex items-center justify-between gap-2 rounded-xl bg-black/8 px-3 py-1.5">
                    <code className="aegis-text-primary truncate font-mono text-[11px]">
                      {cloudflaredInstallCmd}
                    </code>
                    <button
                      type="button"
                      onClick={() => copyText(cloudflaredInstallKey, cloudflaredInstallCmd)}
                      className="aegis-text-secondary inline-flex shrink-0 items-center gap-1 rounded-full px-2 py-0.5 text-[10px] font-semibold hover:bg-white/40"
                    >
                      {copiedKey === cloudflaredInstallKey ? (
                        <Check className="h-3 w-3 text-emerald-600" />
                      ) : (
                        <Copy className="h-3 w-3" />
                      )}
                      {copiedKey === cloudflaredInstallKey ? t.common.copied : t.common.copy}
                    </button>
                  </div>
                </div>
              )}

              {status.tailscaleUrl && status.running && (
                <div className="aegis-subtle-surface mt-3 flex items-center justify-between gap-2 rounded-2xl px-3.5 py-2 text-xs">
                  <div className="min-w-0">
                    <span className="aegis-text-muted text-[10px] font-semibold uppercase">
                      {t.remote.tailscaleDetected}
                    </span>
                    <p className="aegis-text-primary truncate font-mono text-[11px]">
                      {status.tailscaleUrl}
                    </p>
                  </div>
                  <button
                    type="button"
                    onClick={() => copyText("tailscale", status.tailscaleUrl!)}
                    className="aegis-subtle-surface aegis-text-primary inline-flex shrink-0 items-center gap-1 rounded-full px-2.5 py-1 text-[10px] font-semibold"
                  >
                    {copiedKey === "tailscale" ? (
                      <Check className="h-3 w-3 text-emerald-600" />
                    ) : (
                      <Copy className="h-3 w-3" />
                    )}
                    {t.remote.copy}
                  </button>
                </div>
              )}
            </div>
          </section>

          {/* Session Security Card */}
          <section className="aegis-obsidian flex flex-col gap-4 rounded-[24px] p-5">
            <div className="flex flex-wrap items-start justify-between gap-3">
              <div>
                <p className="inline-flex items-center gap-1.5 text-[11px] font-medium tracking-wider text-zinc-400 uppercase">
                  <KeyRound className="h-3.5 w-3.5" />
                  {t.remote.pinLabel}
                </p>
                <div className="mt-2 flex items-center gap-3">
                  <span className="font-mono text-4xl font-semibold tracking-[0.22em] text-white tabular-nums">
                    {status.running ? status.pin : "••••••"}
                  </span>
                  {status.running && (
                    <button
                      type="button"
                      disabled={busy}
                      onClick={() => void handleRegeneratePin()}
                      title={t.remote.regenPinTitle}
                      className="inline-flex h-8 w-8 items-center justify-center rounded-full bg-white/10 text-white transition hover:bg-white/20 disabled:opacity-50"
                    >
                      <RefreshCw className="h-3.5 w-3.5" />
                    </button>
                  )}
                </div>
              </div>

              <span
                className={`inline-flex items-center gap-1.5 rounded-full border px-3 py-1 text-[10px] font-semibold ${
                  status.remoteControlEnabled
                    ? "border-emerald-500/30 bg-emerald-500/15 text-emerald-300"
                    : "border-zinc-500/30 bg-white/10 text-zinc-300"
                }`}
              >
                <ShieldCheck className="h-3.5 w-3.5" />
                {status.remoteControlEnabled ? t.remote.remoteControlOn : t.remote.readOnlyMode}
              </span>
            </div>

            <div className="flex items-center justify-between gap-3 rounded-2xl border border-white/10 bg-white/5 px-3.5 py-2.5">
              <div>
                <p className="text-xs font-semibold text-white">{t.remote.rcToggle}</p>
                <p className="text-[11px] text-zinc-400">{t.remote.rcNote}</p>
              </div>
              <button
                type="button"
                disabled={busy}
                role="switch"
                aria-checked={status.remoteControlEnabled}
                onClick={() => void handleToggleRemoteControl()}
                className={`relative h-6 w-11 shrink-0 rounded-full transition-colors ${
                  status.remoteControlEnabled ? "bg-emerald-500" : "bg-zinc-600"
                }`}
              >
                <span
                  className={`absolute top-0.5 h-5 w-5 rounded-full bg-white shadow transition-transform ${
                    status.remoteControlEnabled ? "left-5.5" : "left-0.5"
                  }`}
                />
              </button>
            </div>

            <div className="flex flex-wrap items-center justify-between gap-3 border-t border-white/10 pt-3.5 text-xs">
              <span className="text-zinc-300 tabular-nums">
                {status.running
                  ? `${status.connectedClients} ${t.remote.clientsConnected}`
                  : t.common.offline}
              </span>

              {status.running && (
                <button
                  type="button"
                  disabled={busy}
                  onClick={() => void handleKillSwitch()}
                  className="inline-flex items-center gap-1.5 rounded-full border border-rose-500/40 bg-rose-500/15 px-3.5 py-1.5 text-xs font-semibold text-rose-200 transition hover:bg-rose-500/25 disabled:opacity-50"
                >
                  <Power className="h-3.5 w-3.5" />
                  {t.remote.disconnectAll}
                </button>
              )}
            </div>
          </section>

          {/* Remote Command Audit Log */}
          <section className="aegis-card flex flex-col gap-3 rounded-[24px] p-5">
            <div className="flex items-center justify-between">
              <h3 className="aegis-text-primary text-sm font-semibold">
                {t.remote.commandLogTitle}
              </h3>
              <span className="aegis-text-muted text-[11px] tabular-nums">
                {formatMessage(t.remote.latestCount, { count: status.recentActions.length })}
              </span>
            </div>
            {status.recentActions.length === 0 ? (
              <p className="aegis-text-muted text-xs">{t.remote.noActions}</p>
            ) : (
              <div className="aegis-scroll max-h-44 space-y-2 overflow-y-auto pr-1">
                {status.recentActions.slice(0, 8).map((entry) => (
                  <div
                    key={entry.id}
                    className="aegis-subtle-surface flex items-start justify-between gap-3 rounded-2xl px-3.5 py-2 text-xs"
                  >
                    <div className="min-w-0">
                      <p className="aegis-text-primary truncate font-semibold">
                        {entry.targetLabel}{" "}
                        <span
                          className={`ml-1 rounded-full px-1.5 py-0.5 text-[9px] font-bold ${
                            entry.success
                              ? "bg-emerald-500/15 text-emerald-600"
                              : "bg-rose-500/15 text-rose-600"
                          }`}
                        >
                          {entry.success ? t.remote.statusOk : t.remote.statusDenied}
                        </span>
                      </p>
                      <p className="aegis-text-muted mt-0.5 text-[11px]">{entry.message}</p>
                    </div>
                    <span className="aegis-text-muted shrink-0 font-mono text-[10px] tabular-nums">
                      {entry.timestamp}
                    </span>
                  </div>
                ))}
              </div>
            )}
          </section>
        </div>

        {/* Right Column: QR Code & Quick Preview */}
        <section className="aegis-card flex flex-col items-center gap-4 rounded-[24px] p-5 text-center lg:col-span-5">
          <div className="flex w-full items-center justify-between gap-2">
            <h3 className="aegis-text-primary text-sm font-semibold">{t.remote.scanQrTitle}</h3>
            {status.running && status.publicUrlWithToken && (
              <div className="aegis-subtle-surface flex rounded-full p-0.5 text-[10px] font-semibold">
                <button
                  type="button"
                  onClick={() => setQrMode("local")}
                  className={`rounded-full px-2.5 py-1 transition ${
                    qrMode === "local"
                      ? "bg-[#141416] text-white"
                      : "aegis-text-secondary"
                  }`}
                >
                  {t.remote.wifiTab}
                </button>
                <button
                  type="button"
                  onClick={() => setQrMode("public")}
                  className={`rounded-full px-2.5 py-1 transition ${
                    qrMode === "public"
                      ? "bg-[#141416] text-white"
                      : "aegis-text-secondary"
                  }`}
                >
                  {t.remote.cellularTab}
                </button>
              </div>
            )}
          </div>

          {status.running && qrDataUrl ? (
            <div className="flex h-[228px] w-[228px] items-center justify-center rounded-[20px] border border-zinc-200 bg-white p-2 shadow-sm">
              <img
                src={qrDataUrl}
                alt={t.remote.qrAria}
                className="h-[212px] w-[212px]"
              />
            </div>
          ) : (
            <div className="aegis-subtle-surface flex h-[228px] w-[228px] flex-col items-center justify-center gap-2 rounded-[20px] p-5">
              <Smartphone className="aegis-text-muted h-9 w-9 opacity-60" />
              <p className="aegis-text-muted text-xs leading-relaxed">
                {status.running ? t.remote.waitingNetwork : t.remote.enableServerForQr}
              </p>
            </div>
          )}

          {status.running && activeDisplayUrl && (
            <div className="w-full space-y-2.5">
              <div className="aegis-subtle-surface truncate rounded-xl px-3 py-2 font-mono text-[11px] aegis-text-primary">
                {activeDisplayUrl}
              </div>

              <div className="grid grid-cols-1 gap-2 sm:grid-cols-2">
                <button
                  type="button"
                  onClick={() => copyText("qr-url", activeQrUrl)}
                  className="aegis-subtle-surface aegis-text-primary inline-flex items-center justify-center gap-1.5 rounded-full px-3.5 py-2 text-xs font-semibold transition hover:opacity-85"
                >
                  {copiedKey === "qr-url" ? (
                    <Check className="h-3.5 w-3.5 text-emerald-600" />
                  ) : (
                    <Copy className="h-3.5 w-3.5" />
                  )}
                  {copiedKey === "qr-url" ? t.common.copied : t.remote.copyLink}
                </button>

                <button
                  type="button"
                  onClick={() => void aegisBridge.openExternalUrl(activeQrUrl)}
                  className="inline-flex items-center justify-center gap-1.5 rounded-full bg-[#141416] px-3.5 py-2 text-xs font-semibold text-white transition hover:bg-zinc-800"
                >
                  <ExternalLink className="h-3.5 w-3.5" />
                  {t.remote.pcPreview}
                </button>
              </div>
              <p className="aegis-text-muted text-[10px]">
                {t.remote.qrTokenNote}
              </p>
            </div>
          )}
        </section>
      </div>
    </div>
  );
}
