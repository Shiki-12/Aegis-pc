import { Laptop, Smartphone, Trash2 } from "lucide-react";
import { useI18n } from "../i18n/I18nContext";
import type { CloudRelayDevice } from "../services/aegisBridge";

interface DeviceLimitModalProps {
  devices: CloudRelayDevice[];
  busy: boolean;
  onRemove: (deviceId: string) => void;
  onClose: () => void;
}

export function DeviceLimitModal({ devices, busy, onRemove, onClose }: DeviceLimitModalProps) {
  const { t } = useI18n();
  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/40 p-4 backdrop-blur-sm">
      <div className="aegis-sticky-glass w-full max-w-lg space-y-4 rounded-[26px] p-5">
        <div>
          <h3 className="aegis-text-primary text-base font-semibold">{t.account.deviceLimitTitle}</h3>
          <p className="aegis-text-muted mt-1 text-xs leading-relaxed">{t.account.deviceLimitBody}</p>
        </div>
        <div className="space-y-2">
          {devices.map((dev) => (
            <div
              key={dev.deviceId}
              className="aegis-subtle-surface flex items-center justify-between gap-3 rounded-2xl px-3.5 py-2.5"
            >
              <div className="flex min-w-0 items-center gap-2">
                {dev.deviceType === "mobile_android" ? (
                  <Smartphone className="h-4 w-4" />
                ) : (
                  <Laptop className="h-4 w-4" />
                )}
                <div className="min-w-0">
                  <p className="aegis-text-primary truncate text-xs font-semibold">{dev.deviceName}</p>
                  <p className="aegis-text-muted truncate text-[10.5px]">
                    {dev.isOnline || t.common.offline} · {dev.lastSeenAt || "—"}
                  </p>
                </div>
              </div>
              <button
                type="button"
                disabled={busy}
                onClick={() => onRemove(dev.deviceId)}
                className="inline-flex items-center gap-1 rounded-full px-2 py-1 text-[11px] text-rose-500 hover:bg-rose-500/12"
              >
                <Trash2 className="h-3.5 w-3.5" />
                {t.account.removeDevice}
              </button>
            </div>
          ))}
        </div>
        <button
          type="button"
          onClick={onClose}
          className="rounded-full border border-zinc-500/20 px-4 py-2 text-xs font-semibold"
        >
          {t.common.close}
        </button>
      </div>
    </div>
  );
}
