import { ShieldAlert, X } from "lucide-react";
import { useI18n } from "../../i18n/I18nContext";
import type { FleetAdminNotice } from "../../types/agent";

interface AdminActionNoticeToastProps {
  notice: FleetAdminNotice | null;
  onDismiss: () => void;
  onOpenFleet: () => void;
}

export function AdminActionNoticeToast({
  notice,
  onDismiss,
  onOpenFleet,
}: AdminActionNoticeToastProps) {
  const { t } = useI18n();
  if (!notice) return null;

  return (
    <div className="pointer-events-none fixed right-5 bottom-5 z-50 w-full max-w-sm">
      <div className="aegis-sticky-glass pointer-events-auto flex flex-col gap-2 rounded-[22px] border border-amber-500/40 p-4 shadow-xl">
        <div className="flex items-start justify-between gap-2">
          <div className="flex items-center gap-2">
            <span className="flex h-7 w-7 shrink-0 items-center justify-center rounded-xl bg-amber-500/20 text-amber-500">
              <ShieldAlert className="h-4 w-4" />
            </span>
            <div>
              <p className="aegis-text-muted text-[10px] font-semibold uppercase">
                {t.fleet.fromAdmin} • {notice.timestamp}
              </p>
              <p className="aegis-text-primary text-xs font-bold">{notice.title}</p>
            </div>
          </div>
          <button
            type="button"
            onClick={onDismiss}
            aria-label={t.fleet.dismiss}
            className="aegis-text-muted rounded-full p-1 hover:bg-zinc-500/15"
          >
            <X className="h-3.5 w-3.5" />
          </button>
        </div>
        <p className="aegis-text-secondary text-xs leading-relaxed">{notice.message}</p>
        <div className="flex justify-end gap-2 pt-1">
          <button
            type="button"
            onClick={() => {
              onDismiss();
              onOpenFleet();
            }}
            className="rounded-full bg-[#141416] px-3 py-1 text-[11px] font-semibold text-white"
          >
            {t.fleet.viewHistory}
          </button>
        </div>
      </div>
    </div>
  );
}
