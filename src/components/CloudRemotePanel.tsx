import { useEffect, useMemo, useState } from "react";
import QRCode from "qrcode";
import { Copy, Laptop, ShieldCheck, Smartphone, Unplug } from "lucide-react";
import { useI18n } from "../i18n/I18nContext";
import { aegisBridge, type CloudRelayStatus, type PairingCodeView } from "../services/aegisBridge";

interface CloudRemotePanelProps {
  signedIn: boolean;
  onOpenAccount: () => void;
}

export function CloudRemotePanel({ signedIn, onOpenAccount }: CloudRemotePanelProps) {
  const { t } = useI18n();
  const [status, setStatus] = useState<CloudRelayStatus | null>(null);
  const [busy, setBusy] = useState(false);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  const [pair, setPair] = useState<PairingCodeView | null>(null);
  const [qrDataUrl, setQrDataUrl] = useState("");
  const [copied, setCopied] = useState(false);
  const [now, setNow] = useState(Date.now());
  const [deviceCount, setDeviceCount] = useState(0);

  const refresh = async () => {
    try {
      const next = await aegisBridge.cloudGetRelayStatus();
      setStatus(next);
      if (signedIn) {
        const devices = await aegisBridge.cloudListDevices();
        setDeviceCount(devices.length);
      }
    } catch (err) {
      setErrorMsg(err instanceof Error ? err.message : String(err));
    }
  };

  useEffect(() => {
    void refresh();
    let unlisten: (() => void) | undefined;
    void aegisBridge.listenRelayState((next) => setStatus(next)).then((fn) => {
      unlisten = fn;
    });
    const timer = window.setInterval(() => setNow(Date.now()), 1000);
    return () => {
      unlisten?.();
      window.clearInterval(timer);
    };
  }, [signedIn]);

  useEffect(() => {
    if (!pair?.qrPayload) {
      setQrDataUrl("");
      return;
    }
    let cancelled = false;
    void QRCode.toDataURL(pair.qrPayload, {
      margin: 1,
      width: 220,
      color: { dark: "#141416", light: "#FFFFFF" },
    }).then((url) => {
      if (!cancelled) setQrDataUrl(url);
    });
    return () => {
      cancelled = true;
    };
  }, [pair?.qrPayload]);

  const remaining = useMemo(() => {
    if (!pair?.expiresAt) return 0;
    return Math.max(0, Math.floor((new Date(pair.expiresAt).getTime() - now) / 1000));
  }, [now, pair?.expiresAt]);

  const liveLabel = (() => {
    if (!status?.connected) return t.remote.cloudOffline;
    if (status.viewerActive) {
      return t.remote.cloudOnlineViewers.replace("{count}", String(status.viewerCount));
    }
    return t.remote.cloudStandby;
  })();

  const setPrefs = async (cloudRemoteEnabled: boolean, allowRemoteControl: boolean) => {
    setBusy(true);
    setErrorMsg(null);
    try {
      const next = await aegisBridge.cloudSetRelayPrefs(cloudRemoteEnabled, allowRemoteControl);
      setStatus(next);
    } catch (err) {
      setErrorMsg(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  const generateCode = async () => {
    setBusy(true);
    setErrorMsg(null);
    try {
      const next = await aegisBridge.cloudInitPairing();
      setPair(next);
    } catch (err) {
      setErrorMsg(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  if (!signedIn) {
    return (
      <section className="aegis-card space-y-4 rounded-[24px] p-6">
        <div className="flex items-start gap-3">
          <ShieldCheck className="mt-0.5 h-5 w-5 text-emerald-500" />
          <div>
            <h3 className="aegis-text-primary text-sm font-semibold">{t.remote.cloudSignInTitle}</h3>
            <p className="aegis-text-muted mt-1 text-xs leading-relaxed">{t.remote.cloudSignInBody}</p>
          </div>
        </div>
        <button
          type="button"
          onClick={onOpenAccount}
          className="rounded-full bg-[#141416] px-4 py-2 text-xs font-semibold text-white hover:bg-zinc-800"
        >
          {t.account.signInBtn}
        </button>
      </section>
    );
  }

  return (
    <div className="flex flex-col gap-4">
      <section className="aegis-card flex flex-wrap items-center justify-between gap-3 rounded-[24px] p-5">
        <div>
          <p className="aegis-text-primary text-sm font-semibold">
            {t.remote.deviceSlots.replace("{count}", String(deviceCount))}
          </p>
          <button
            type="button"
            onClick={onOpenAccount}
            className="aegis-text-muted mt-1 text-[11px] underline-offset-2 hover:underline"
          >
            {t.remote.manageSlots}
          </button>
        </div>
        <span className="rounded-full border border-emerald-500/25 bg-emerald-500/12 px-3 py-1 text-[11px] font-semibold text-emerald-600">
          {liveLabel}
        </span>
      </section>

      <section className="grid gap-4 lg:grid-cols-2">
        <div className="aegis-card space-y-3 rounded-[24px] p-5">
          <div className="flex items-center justify-between gap-3">
            <div>
              <h3 className="aegis-text-primary text-sm font-semibold">{t.remote.cloudMonitoring}</h3>
              <p className="aegis-text-muted mt-1 text-[11px]">{t.remote.cloudMonitoringHint}</p>
            </div>
            <button
              type="button"
              role="switch"
              aria-checked={Boolean(status?.cloudRemoteEnabled)}
              disabled={busy}
              onClick={() =>
                void setPrefs(!status?.cloudRemoteEnabled, Boolean(status?.allowRemoteControl))
              }
              className={`relative h-7 w-12 rounded-full transition ${
                status?.cloudRemoteEnabled ? "bg-emerald-500" : "bg-zinc-400/40"
              }`}
            >
              <span
                className={`absolute top-0.5 h-6 w-6 rounded-full bg-white transition ${
                  status?.cloudRemoteEnabled ? "left-5" : "left-0.5"
                }`}
              />
            </button>
          </div>
        </div>

        <div className="aegis-card space-y-3 rounded-[24px] p-5">
          <div className="flex items-center justify-between gap-3">
            <div>
              <h3 className="aegis-text-primary text-sm font-semibold">{t.remote.allowRemoteControl}</h3>
              <p className="aegis-text-muted mt-1 text-[11px]">{t.remote.allowRemoteControlHint}</p>
            </div>
            <button
              type="button"
              role="switch"
              aria-checked={Boolean(status?.allowRemoteControl)}
              disabled={busy || !status?.cloudRemoteEnabled}
              onClick={() =>
                void setPrefs(Boolean(status?.cloudRemoteEnabled), !status?.allowRemoteControl)
              }
              className={`relative h-7 w-12 rounded-full transition ${
                status?.allowRemoteControl ? "bg-emerald-500" : "bg-zinc-400/40"
              }`}
            >
              <span
                className={`absolute top-0.5 h-6 w-6 rounded-full bg-white transition ${
                  status?.allowRemoteControl ? "left-5" : "left-0.5"
                }`}
              />
            </button>
          </div>
        </div>
      </section>

      <section className="aegis-card space-y-4 rounded-[24px] p-5">
        <div className="flex flex-wrap items-center justify-between gap-3">
          <div>
            <h3 className="aegis-text-primary text-sm font-semibold">{t.remote.pairAndroidTitle}</h3>
            <p className="aegis-text-muted mt-1 text-[11px]">{t.remote.pairAndroidHint}</p>
          </div>
          <button
            type="button"
            disabled={busy || !status?.cloudRemoteEnabled}
            onClick={() => void generateCode()}
            className="rounded-full bg-[#141416] px-4 py-2 text-xs font-semibold text-white hover:bg-zinc-800 disabled:opacity-50"
          >
            {t.remote.generatePairingCode}
          </button>
        </div>

        {pair && (
          <div className="grid gap-4 md:grid-cols-[220px_1fr]">
            {qrDataUrl ? (
              <img src={qrDataUrl} alt={t.remote.pairingQrAlt} className="rounded-2xl bg-white p-2" />
            ) : (
              <div className="aegis-subtle-surface h-[220px] rounded-2xl" />
            )}
            <div className="space-y-3">
              <p className="font-mono text-3xl font-semibold tracking-[0.2em]">{pair.code}</p>
              <p className="aegis-text-muted text-xs">
                {t.remote.pairingExpires.replace("{seconds}", String(remaining))}
              </p>
              <button
                type="button"
                onClick={() => {
                  void navigator.clipboard.writeText(pair.code);
                  setCopied(true);
                  window.setTimeout(() => setCopied(false), 1500);
                }}
                className="inline-flex items-center gap-2 rounded-full border border-zinc-500/20 px-3 py-1.5 text-xs"
              >
                <Copy className="h-3.5 w-3.5" />
                {copied ? t.remote.copied : t.remote.copy}
              </button>
            </div>
          </div>
        )}
      </section>

      <section className="aegis-card space-y-3 rounded-[24px] p-5">
        <h3 className="aegis-text-primary text-sm font-semibold">{t.remote.pairedPhones}</h3>
        {(status?.pairings.length ?? 0) === 0 ? (
          <p className="aegis-text-muted text-xs">{t.remote.noPairedPhones}</p>
        ) : (
          <div className="space-y-2">
            {status?.pairings.map((phone) => (
              <div
                key={phone.pairingId}
                className="aegis-subtle-surface flex items-center justify-between gap-3 rounded-2xl px-3.5 py-2.5"
              >
                <div className="flex min-w-0 items-center gap-2">
                  <Smartphone className="h-4 w-4" />
                  <div className="min-w-0">
                    <p className="aegis-text-primary truncate text-xs font-semibold">{phone.mobileName}</p>
                    <p className="aegis-text-muted truncate font-mono text-[10.5px]">{phone.mobileDeviceId}</p>
                  </div>
                </div>
                <button
                  type="button"
                  onClick={() => {
                    void aegisBridge.cloudRevokePairing(phone.pairingId).then(setStatus);
                  }}
                  className="inline-flex items-center gap-1 rounded-full px-2 py-1 text-[11px] text-rose-500 hover:bg-rose-500/12"
                >
                  <Unplug className="h-3.5 w-3.5" />
                  {t.remote.unpair}
                </button>
              </div>
            ))}
          </div>
        )}
      </section>

      {errorMsg && (
        <p className="rounded-2xl border border-rose-500/25 bg-rose-500/10 px-3 py-2 text-xs text-rose-500">
          {errorMsg}
        </p>
      )}
      <p className="aegis-text-muted flex items-center gap-1.5 text-[11px]">
        <Laptop className="h-3.5 w-3.5" />
        {t.remote.cloudE2eeNote}
      </p>
    </div>
  );
}
