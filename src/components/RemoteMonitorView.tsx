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
import { useI18n } from "../i18n/I18nContext";
import { aegisBridge } from "../services/aegisBridge";
import type { RemoteMonitorStatus } from "../types/agent";
import { CloudRemotePanel } from "./CloudRemotePanel";

interface RemoteMonitorViewProps {
  status: RemoteMonitorStatus;
  onStatusChange: (next: RemoteMonitorStatus) => void;
  signedIn: boolean;
  onOpenAccount: () => void;
}

const CLOUDFLARED_INSTALL_CMD = "winget install Cloudflare.cloudflared";

export function RemoteMonitorView({
  status,
  onStatusChange,
  signedIn,
  onOpenAccount,
}: RemoteMonitorViewProps) {
  const { t } = useI18n();
  const [remoteTab, setRemoteTab] = useState<"cloud" | "lan">("cloud");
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
    if (!status.running) return { label: "Standby", cls: "aegis-subtle-surface aegis-text-muted" };
    if (status.tunnelState === "CONNECTED") {
      return { label: t.remote.tunnelActive, cls: "bg-emerald-500/15 text-emerald-600 border border-emerald-500/25" };
    }
    if (status.tunnelState === "STARTING") {
      return { label: t.remote.tunnelConnecting, cls: "bg-amber-500/15 text-amber-600 border border-amber-500/30" };
    }
    if (status.tunnelState === "UNAVAILABLE") {
      return { label: "cloudflared N/A", cls: "bg-amber-500/15 text-amber-600 border border-amber-500/30" };
    }
    if (status.tunnelState === "ERROR") {
      return { label: "Tunnel Error", cls: "bg-rose-500/15 text-rose-600 border border-rose-500/30" };
    }
    return { label: "Off", cls: "aegis-subtle-surface aegis-text-muted" };
  })();

  return (
    <div className="flex flex-col gap-5 pb-6">
      <div className="aegis-subtle-surface inline-flex w-fit rounded-full p-1">
        <button
          type="button"
          onClick={() => setRemoteTab("cloud")}
          className={`rounded-full px-3 py-1.5 text-xs font-semibold ${
            remoteTab === "cloud" ? "bg-[#141416] text-white" : "aegis-text-muted"
          }`}
        >
          {t.remote.tabCloud}
        </button>
        <button
          type="button"
          onClick={() => setRemoteTab("lan")}
          className={`rounded-full px-3 py-1.5 text-xs font-semibold ${
            remoteTab === "lan" ? "bg-[#141416] text-white" : "aegis-text-muted"
          }`}
        >
          {t.remote.tabLan}
        </button>
      </div>

      {remoteTab === "cloud" ? (
        <CloudRemotePanel signedIn={signedIn} onOpenAccount={onOpenAccount} />
      ) : (
        <>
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
            ? `Active • ${status.connectedClients} device(s) connected`
            : "Off (0% Overhead)"}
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
                    Local Wi-Fi Server
                  </h3>
                  <p className="aegis-text-muted mt-0.5 text-xs">
                    PIN-protected local server on your Wi-Fi / LAN network (port{" "}
                    <span className="font-mono tabular-nums">{status.port}</span>).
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
                {status.running ? "Active" : "Enable"}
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
                        Internet Tunnel (4G / 5G)
                      </h3>
                      <span
                        className={`rounded-full px-2 py-0.5 text-[10px] font-semibold ${tunnelBadge.cls}`}
                      >
                        {tunnelBadge.label}
                      </span>
                    </div>
                    <p className="aegis-text-muted mt-0.5 text-xs">
                      {t.remote.tunnelHint}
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
                      `cloudflared` optional — Local Wi-Fi Mode works directly without it.
                    </span>
                  </div>
                  <div className="flex items-center justify-between gap-2 rounded-xl bg-black/8 px-3 py-1.5">
                    <code className="aegis-text-primary truncate font-mono text-[11px]">
                      {CLOUDFLARED_INSTALL_CMD}
                    </code>
                    <button
                      type="button"
                      onClick={() => copyText("winget-cf", CLOUDFLARED_INSTALL_CMD)}
                      className="aegis-text-secondary inline-flex shrink-0 items-center gap-1 rounded-full px-2 py-0.5 text-[10px] font-semibold hover:bg-white/40"
                    >
                      {copiedKey === "winget-cf" ? (
                        <Check className="h-3 w-3 text-emerald-600" />
                      ) : (
                        <Copy className="h-3 w-3" />
                      )}
                      {copiedKey === "winget-cf" ? t.remote.copied : t.remote.copy}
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
                  6-Digit Pairing PIN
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
                {status.remoteControlEnabled ? t.remote.remoteControlActive : t.remote.readOnlyMode}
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
                  Disconnect All Sessions
                </button>
              )}
            </div>
          </section>

          {/* Remote Command Audit Log */}
          <section className="aegis-card flex flex-col gap-3 rounded-[24px] p-5">
            <div className="flex items-center justify-between">
              <h3 className="aegis-text-primary text-sm font-semibold">Remote Command Log</h3>
              <span className="aegis-text-muted text-[11px] tabular-nums">
                {status.recentActions.length} latest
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
                          {entry.success ? "OK" : "DITOLAK"}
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
            <h3 className="aegis-text-primary text-sm font-semibold">Scan QR from Phone</h3>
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
                  Wi-Fi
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
                  4G/5G
                </button>
              </div>
            )}
          </div>

          {status.running && qrDataUrl ? (
            <div className="flex h-[228px] w-[228px] items-center justify-center rounded-[20px] border border-zinc-200 bg-white p-2 shadow-sm">
              <img
                src={qrDataUrl}
                alt="QR Code to open AegisPC Remote Monitor on your phone"
                className="h-[212px] w-[212px]"
              />
            </div>
          ) : (
            <div className="aegis-subtle-surface flex h-[228px] w-[228px] flex-col items-center justify-center gap-2 rounded-[20px] p-5">
              <Smartphone className="aegis-text-muted h-9 w-9 opacity-60" />
              <p className="aegis-text-muted text-xs leading-relaxed">
                {status.running
                  ? "Waiting for active network address..."
                  : "Enable Local Wi-Fi Server to generate an automatic pairing QR Code."}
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
                  {copiedKey === "qr-url" ? "Copied" : "Copy Link"}
                </button>

                <button
                  type="button"
                  onClick={() => void aegisBridge.openExternalUrl(activeQrUrl)}
                  className="inline-flex items-center justify-center gap-1.5 rounded-full bg-[#141416] px-3.5 py-2 text-xs font-semibold text-white transition hover:bg-zinc-800"
                >
                  <ExternalLink className="h-3.5 w-3.5" />
                  PC Preview
                </button>
              </div>
              <p className="aegis-text-muted text-[10px]">
                QR link includes a temporary session token. Opening without a token requires the 6-digit PIN.
              </p>
            </div>
          )}
        </section>
      </div>
        </>
      )}
    </div>
  );
}
