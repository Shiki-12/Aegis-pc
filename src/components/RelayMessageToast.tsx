import { BellRing, Smartphone, X } from "lucide-react";
import { useI18n } from "../i18n/I18nContext";
import type { RelayDeviceMessage } from "../services/aegisBridge";

interface RelayMessageToastProps {
  message: RelayDeviceMessage | null;
  onDismiss: () => void;
  onOpenRemote: () => void;
}

export function RelayMessageToast({
  message,
  onDismiss,
  onOpenRemote,
}: RelayMessageToastProps) {
  const { t } = useI18n();
  if (!message) return null;

  const timeLabel = new Date(message.timestampMs).toLocaleTimeString([], {
    hour: "2-digit",
    minute: "2-digit",
  });

  return (
    <div className="pointer-events-none fixed right-5 bottom-5 z-50 w-full max-w-sm">
      <div
        className={`aegis-sticky-glass pointer-events-auto flex flex-col gap-2 rounded-[22px] border p-4 shadow-xl ${
          message.urgent ? "border-rose-500/45" : "border-emerald-500/35"
        }`}
      >
        <div className="flex items-start justify-between gap-2">
          <div className="flex min-w-0 items-center gap-2.5">
            <span
              className={`flex h-8 w-8 shrink-0 items-center justify-center rounded-xl ${
                message.urgent
                  ? "bg-rose-500/20 text-rose-500"
                  : "bg-emerald-500/18 text-emerald-500"
              }`}
            >
              {message.urgent ? (
                <BellRing className="h-4 w-4" />
              ) : (
                <Smartphone className="h-4 w-4" />
              )}
            </span>
            <div className="min-w-0">
              <p className="aegis-text-muted truncate text-[10px] font-semibold uppercase tracking-wide">
                {message.senderName || t.remote.messagesToastFromPhone} · {timeLabel}
              </p>
              <p className="aegis-text-primary truncate text-xs font-bold">{message.title}</p>
            </div>
          </div>
          <button
            type="button"
            onClick={onDismiss}
            aria-label={t.remote.messagesToastDismiss}
            className="aegis-text-muted rounded-full p-1 hover:bg-zinc-500/15"
          >
            <X className="h-3.5 w-3.5" />
          </button>
        </div>
        <p className="aegis-text-secondary whitespace-pre-wrap break-words text-xs leading-relaxed">
          {message.body}
        </p>
        <div className="flex items-center justify-between gap-2 pt-1">
          {message.urgent ? (
            <span className="rounded-full bg-rose-500/15 px-2.5 py-0.5 text-[10px] font-semibold text-rose-500">
              {t.remote.messagesUrgent}
            </span>
          ) : (
            <span />
          )}
          <button
            type="button"
            onClick={() => {
              onDismiss();
              onOpenRemote();
            }}
            className="rounded-full bg-[#141416] px-3 py-1 text-[11px] font-semibold text-white hover:bg-zinc-800"
          >
            {t.remote.messagesToastOpen}
          </button>
        </div>
      </div>
    </div>
  );
}
