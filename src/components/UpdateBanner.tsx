import { ArrowUpCircle, Download, X } from "lucide-react";
import { useI18n } from "../i18n/I18nContext";
import type { AppUpdateCheckResult } from "../types/agent";

interface UpdateBannerProps {
  update: AppUpdateCheckResult | null;
  onUpdateNow: () => void;
  onDismiss: () => void;
}

export function UpdateBanner({ update, onUpdateNow, onDismiss }: UpdateBannerProps) {
  const { t } = useI18n();
  if (!update || !update.updateAvailable || !update.latestVersion) return null;

  return (
    <div className="mx-5 mt-3 flex flex-wrap items-center justify-between gap-3 rounded-2xl border border-emerald-500/35 bg-emerald-500/12 px-4 py-2 text-xs">
      <div className="flex min-w-0 items-center gap-2.5">
        <ArrowUpCircle className="h-4 w-4 shrink-0 text-emerald-500" />
        <p className="aegis-text-primary truncate font-medium">
          {t.settings.updateBannerTitle}{" "}
          <strong className="tabular-nums">v{update.latestVersion}</strong>
          <span className="aegis-text-muted ml-2 hidden sm:inline">{update.summary}</span>
        </p>
      </div>

      <div className="flex shrink-0 items-center gap-2">
        <button
          type="button"
          onClick={onUpdateNow}
          className="inline-flex items-center gap-1.5 rounded-full bg-[#141416] px-3.5 py-1 text-[11px] font-semibold text-white transition hover:bg-zinc-800"
        >
          <Download className="h-3 w-3" />
          {t.settings.updateNowBtn}
        </button>
        <button
          type="button"
          onClick={onDismiss}
          aria-label={t.settings.updateBannerDismiss}
          title={t.settings.updateBannerDismiss}
          className="aegis-text-muted rounded-full p-1 transition hover:bg-emerald-500/20"
        >
          <X className="h-3.5 w-3.5" />
        </button>
      </div>
    </div>
  );
}
