import { useEffect, useState } from "react";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { openUrl } from "@tauri-apps/plugin-opener";
import { CheckCircle2, Download, ShieldCheck, X } from "lucide-react";
import { useI18n } from "../i18n/I18nContext";
import { aegisBridge } from "../services/aegisBridge";
import type { AppUpdateCheckResult, AppUpdateProgress } from "../types/agent";

interface UpdateModalProps {
  open: boolean;
  update: AppUpdateCheckResult | null;
  preferAdminRestart?: boolean;
  onClose: () => void;
  onSkipVersion: (version: string) => void;
}

export function UpdateModal({
  open,
  update,
  preferAdminRestart = true,
  onClose,
  onSkipVersion,
}: UpdateModalProps) {
  const { t } = useI18n();
  const [installing, setInstalling] = useState(false);
  const [progress, setProgress] = useState<AppUpdateProgress | null>(null);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);

  useEffect(() => {
    if (!open) {
      setInstalling(false);
      setProgress(null);
      setErrorMsg(null);
    }
  }, [open]);

  useEffect(() => {
    if (!open || typeof window === "undefined" || !("__TAURI_INTERNALS__" in window)) return;
    let unlisten: UnlistenFn | null = null;
    void listen<AppUpdateProgress>("aegis://update-progress", (ev) => {
      if (ev.payload) {
        setProgress(ev.payload);
      }
    }).then((fn) => {
      unlisten = fn;
    });
    return () => {
      if (unlisten) unlisten();
    };
  }, [open]);

  if (!open || !update || !update.latestVersion) return null;

  const isRestarting = progress?.phase === "restarting";
  const isBusy = installing && !isRestarting;

  const handleDownloadInstall = () => {
    if (!update.canAutoInstall) {
      const target = update.downloadUrl || update.releaseUrl;
      if (target) {
        if (typeof window !== "undefined" && "__TAURI_INTERNALS__" in window) {
          void openUrl(target);
        } else {
          window.open(target, "_blank", "noopener,noreferrer");
        }
      }
      onClose();
      return;
    }

    setErrorMsg(null);
    setInstalling(true);
    setProgress({
      downloadedBytes: 0,
      totalBytes: null,
      percent: 4,
      phase: "downloading",
    });

    void aegisBridge.downloadAndInstallUpdate().catch((err) => {
      setErrorMsg(err instanceof Error ? err.message : String(err));
      setInstalling(false);
      setProgress(null);
    });
  };

  const handleRestartNow = () => {
    if (preferAdminRestart) {
      void aegisBridge.restartAsAdmin().catch(() => {
        void aegisBridge.restartApp();
      });
    } else {
      void aegisBridge.restartApp();
    }
  };

  const phaseText =
    progress?.phase === "verifying"
      ? t.settings.verifyingUpdate
      : progress?.phase === "installing"
        ? t.settings.installingUpdate
        : progress?.phase === "restarting"
          ? t.updateModal.restartingAdmin
          : t.settings.downloadingUpdate;

  const sizeLabel =
    progress?.phase === "downloading" && progress.totalBytes
      ? `${(progress.downloadedBytes / 1_048_576).toFixed(1)} MB / ${(progress.totalBytes / 1_048_576).toFixed(1)} MB • ${progress.percent}%`
      : `${progress?.percent ?? 0}%`;

  const noteLines = (update.notes || update.summary || "")
    .split(/\r?\n/)
    .map((l) => l.trim())
    .filter(Boolean);

  return (
    <div
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/40 p-4 backdrop-blur-md"
      onClick={() => {
        if (!isBusy) onClose();
      }}
    >
      <div
        className="aegis-sticky-glass relative flex w-full max-w-lg flex-col gap-4 overflow-hidden rounded-[28px] p-6 shadow-2xl"
        onClick={(e) => e.stopPropagation()}
      >
        {/* Header */}
        <div className="flex items-start justify-between gap-3">
          <div className="flex items-center gap-3">
            <div
              className={`flex h-11 w-11 shrink-0 items-center justify-center rounded-2xl ${
                isRestarting
                  ? "bg-emerald-500/20 text-emerald-400"
                  : "bg-[#141416] text-white"
              }`}
            >
              {isRestarting ? (
                <CheckCircle2 className="h-5.5 w-5.5" />
              ) : (
                <ShieldCheck className="h-5.5 w-5.5" />
              )}
            </div>
            <div>
              <div className="flex flex-wrap items-center gap-2">
                <h2 className="aegis-text-primary text-base font-bold tracking-tight">
                  {isRestarting
                    ? t.updateModal.readyTitle
                    : installing
                      ? t.updateModal.progressTitle
                      : `${t.updateModal.titlePrefix} v${update.latestVersion}`}
                </h2>
                <span
                  className={`rounded-full px-2 py-0.5 text-[10px] font-semibold ${
                    update.canAutoInstall
                      ? "bg-emerald-500/15 text-emerald-500"
                      : "bg-amber-500/15 text-amber-500"
                  }`}
                >
                  {update.canAutoInstall
                    ? t.updateModal.signedBadge
                    : t.updateModal.manualBadge}
                </span>
              </div>
              <p className="aegis-text-muted mt-0.5 text-xs tabular-nums">
                {t.updateModal.subtitlePrefix}{" "}
                <strong className="aegis-text-secondary">v{update.currentVersion}</strong>{" "}
                {t.updateModal.subtitleSuffix}
              </p>
            </div>
          </div>

          {!isBusy && (
            <button
              type="button"
              onClick={onClose}
              aria-label={t.common.close}
              className="aegis-subtle-surface aegis-text-secondary inline-flex h-8 w-8 shrink-0 items-center justify-center rounded-full transition hover:opacity-80"
            >
              <X className="h-4 w-4" />
            </button>
          )}
        </div>

        {/* Body — Release Notes replaced smoothly by Progress Bar while installing */}
        {!installing ? (
          <div className="aegis-subtle-surface aegis-scroll max-h-56 overflow-y-auto rounded-[20px] p-4">
            <div className="space-y-1.5 text-xs leading-relaxed">
              {noteLines.map((line, idx) => {
                if (line.startsWith("#")) {
                  return (
                    <p
                      key={idx}
                      className="aegis-text-primary pt-1 text-[13px] font-bold first:pt-0"
                    >
                      {line.replace(/^#+\s*/, "")}
                    </p>
                  );
                }
                if (line.startsWith("-") || line.startsWith("*")) {
                  return (
                    <p key={idx} className="aegis-text-secondary pl-2">
                      • {line.replace(/^[-*]\s*/, "").replace(/\*\*/g, "")}
                    </p>
                  );
                }
                return (
                  <p key={idx} className="aegis-text-secondary">
                    {line.replace(/\*\*/g, "")}
                  </p>
                );
              })}
            </div>
          </div>
        ) : (
          <div className="aegis-subtle-surface space-y-3 rounded-[20px] p-5">
            <div className="flex items-center justify-between gap-2 text-xs">
              <span className="aegis-text-primary font-semibold">{phaseText}</span>
              <span className="aegis-text-secondary font-mono text-[11px] tabular-nums">
                {sizeLabel}
              </span>
            </div>

            <div className="h-2.5 w-full overflow-hidden rounded-full bg-zinc-500/20">
              <div
                className={`h-full rounded-full transition-all duration-300 ${
                  isRestarting ? "bg-emerald-500" : "bg-sky-500"
                }`}
                style={{
                  width: `${Math.min(100, Math.max(4, progress?.percent ?? 4))}%`,
                }}
              />
            </div>

            <p className="aegis-text-muted text-[11px]">{t.updateModal.preservedNote}</p>
          </div>
        )}

        {errorMsg && (
          <p className="rounded-xl border border-rose-500/35 bg-rose-500/12 px-3.5 py-2 text-xs text-rose-500">
            {t.settings.updateFailedPrefix} {errorMsg}
          </p>
        )}

        {/* Footer Actions */}
        <div className="flex flex-wrap items-center justify-between gap-2 pt-1">
          {!installing ? (
            <>
              <button
                type="button"
                onClick={() => onSkipVersion(update.latestVersion!)}
                className="aegis-text-muted rounded-full px-3.5 py-2 text-xs font-semibold transition hover:bg-zinc-500/12"
              >
                {t.updateModal.skipVersion}
              </button>
              <div className="flex items-center gap-2">
                <button
                  type="button"
                  onClick={onClose}
                  className="aegis-subtle-surface aegis-text-primary rounded-full px-4 py-2 text-xs font-semibold transition hover:opacity-85"
                >
                  {t.updateModal.remindLater}
                </button>
                <button
                  type="button"
                  onClick={handleDownloadInstall}
                  className="inline-flex items-center gap-1.5 rounded-full bg-[#141416] px-5 py-2 text-xs font-semibold text-white transition hover:bg-zinc-800"
                >
                  <Download className="h-3.5 w-3.5" />
                  {update.canAutoInstall
                    ? t.updateModal.installNow
                    : t.updateModal.downloadManual}
                </button>
              </div>
            </>
          ) : isRestarting ? (
            <div className="flex w-full justify-end">
              <button
                type="button"
                onClick={handleRestartNow}
                className="rounded-full bg-emerald-600 px-5 py-2 text-xs font-semibold text-white transition hover:bg-emerald-700"
              >
                {t.updateModal.restartNow}
              </button>
            </div>
          ) : (
            <div className="flex w-full justify-end">
              <span className="aegis-text-muted text-[11px] font-medium">
                {t.settings.verifyingUpdate}
              </span>
            </div>
          )}
        </div>
      </div>
    </div>
  );
}
