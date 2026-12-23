import { useEffect, useState } from "react";
import { ArrowRight, Lock, RefreshCw, X } from "lucide-react";
import { useI18n } from "../i18n/I18nContext";
import { aegisBridge } from "../services/aegisBridge";
import type { ProcessEntry } from "../types/agent";

interface ProcessInspectorPopoverProps {
  open: boolean;
  focusMetric: "cpu" | "ram";
  onClose: () => void;
  onOpenDetailsProcesses?: () => void;
}

export function ProcessInspectorPopover({
  open,
  focusMetric,
  onClose,
  onOpenDetailsProcesses,
}: ProcessInspectorPopoverProps) {
  const { lang, t } = useI18n();
  const [processes, setProcesses] = useState<ProcessEntry[]>([]);
  const [loading, setLoading] = useState(false);

  const loadProcesses = async () => {
    setLoading(true);
    const list = await aegisBridge.getTopProcesses(6);
    setProcesses(list);
    setLoading(false);
  };

  useEffect(() => {
    if (!open) return;
    void loadProcesses();
  }, [open]);

  if (!open) return null;

  const sorted = [...processes].sort((a, b) =>
    focusMetric === "cpu" ? b.cpuPercent - a.cpuPercent : b.memoryMb - a.memoryMb,
  );

  return (
    <div
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/25 p-4 backdrop-blur-sm"
      onClick={onClose}
    >
      <div
        className="aegis-sticky-glass w-full max-w-lg rounded-[24px] p-5"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="flex items-start justify-between gap-3">
          <div>
            <p className="aegis-text-muted text-[11px] font-semibold tracking-wider uppercase">
              Process Inspector ({focusMetric === "cpu" ? "Sort by CPU" : "Sort by RAM"})
            </p>
            <h3 className="aegis-text-primary mt-0.5 text-base font-bold">
              {lang === "en" ? "Top Active Windows Processes" : "Process Aktif Teratas Windows"}
            </h3>
          </div>
          <div className="flex items-center gap-1.5">
            <button
              type="button"
              onClick={() => void loadProcesses()}
              disabled={loading}
              title={t.common.refresh}
              className="aegis-subtle-surface aegis-text-secondary inline-flex h-8 w-8 items-center justify-center rounded-full transition hover:opacity-80 disabled:opacity-50"
            >
              <RefreshCw className={`h-3.5 w-3.5 ${loading ? "animate-spin" : ""}`} />
            </button>
            <button
              type="button"
              onClick={onClose}
              aria-label={t.common.close}
              className="aegis-subtle-surface aegis-text-secondary inline-flex h-8 w-8 items-center justify-center rounded-full transition hover:opacity-80"
            >
              <X className="h-4 w-4" />
            </button>
          </div>
        </div>

        <div className="mt-4 space-y-2">
          {sorted.map((proc) => (
            <div
              key={`${proc.pid}-${proc.name}`}
              className="aegis-subtle-surface flex items-center justify-between gap-3 rounded-2xl px-3.5 py-2.5 text-xs"
            >
              <div className="flex min-w-0 items-center gap-2.5">
                <div className="min-w-0">
                  <div className="flex items-center gap-2">
                    <span className="aegis-text-primary truncate font-semibold">{proc.name}</span>
                    {proc.isProtected && (
                      <span
                        title="Protected Windows System Process (Denylist)"
                        className="inline-flex items-center gap-1 rounded-full border border-zinc-500/25 bg-zinc-500/10 px-2 py-0.5 text-[10px] font-medium text-zinc-500"
                      >
                        <Lock className="h-2.5 w-2.5" />
                        Protected
                      </span>
                    )}
                  </div>
                  <p className="aegis-text-muted font-mono text-[10px] tabular-nums">
                    PID {proc.pid}
                  </p>
                </div>
              </div>

              <div className="flex shrink-0 items-center gap-4 text-right tabular-nums">
                <div>
                  <p className="aegis-text-muted text-[10px]">CPU</p>
                  <p className="aegis-text-primary font-semibold">
                    {proc.cpuPercent.toFixed(1)}%
                  </p>
                </div>
                <div className="w-16">
                  <p className="aegis-text-muted text-[10px]">RAM</p>
                  <p className="aegis-text-primary font-bold">{proc.memoryMb.toFixed(0)} MB</p>
                </div>
              </div>
            </div>
          ))}
        </div>

        {onOpenDetailsProcesses && (
          <div className="mt-4 flex justify-end">
            <button
              type="button"
              onClick={() => {
                onClose();
                onOpenDetailsProcesses();
              }}
              className="inline-flex items-center gap-1.5 rounded-full bg-[#141416] px-3.5 py-1.5 text-xs font-semibold text-white transition hover:bg-zinc-800"
            >
              {t.pill.openDetails}
              <ArrowRight className="h-3.5 w-3.5" />
            </button>
          </div>
        )}
      </div>
    </div>
  );
}
