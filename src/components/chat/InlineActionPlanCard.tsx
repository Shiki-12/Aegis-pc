import { useState } from "react";
import {
  Check,
  CheckCircle2,
  ChevronDown,
  ChevronUp,
  Copy,
  Loader2,
  Lock,
  RotateCcw,
  Terminal,
  XCircle,
} from "lucide-react";
import { useI18n } from "../../i18n/I18nContext";
import type { ChatActionPlanCard } from "../../types/agent";
import { RiskBadge } from "../ui/StateBadge";

interface InlineActionPlanCardProps {
  card: ChatActionPlanCard;
  busy: boolean;
  onApprove: (selectedItemIds: string[]) => void;
  onReject: () => void;
  onOpenRollback: () => void;
}

export function InlineActionPlanCard({
  card,
  busy,
  onApprove,
  onReject,
  onOpenRollback,
}: InlineActionPlanCardProps) {
  const { t } = useI18n();
  const [selectedIds, setSelectedIds] = useState<string[]>(() =>
    card.plan.items.filter((i) => i.selected).map((i) => i.id),
  );
  const [showTech, setShowTech] = useState<Record<string, boolean>>({});
  const [copiedId, setCopiedId] = useState<string | null>(null);

  const handleCopyScript = (itemId: string, script: string) => {
    void navigator.clipboard?.writeText(script).then(() => {
      setCopiedId(itemId);
      window.setTimeout(() => setCopiedId((prev) => (prev === itemId ? null : prev)), 1600);
    });
  };

  const toggleItem = (id: string) => {
    setSelectedIds((prev) =>
      prev.includes(id) ? prev.filter((x) => x !== id) : [...prev, id],
    );
  };

  const isLocked = card.status === "AWAITING_HUMAN_APPROVAL";
  const isCompleted = card.status === "COMPLETED";
  const isRejected = card.status === "REJECTED";

  return (
    <div className="aegis-card mt-3 overflow-hidden rounded-[20px] p-4">
      <div className="flex flex-wrap items-start justify-between gap-2">
        <div className="min-w-0">
          <div className="flex items-center gap-2">
            {isCompleted ? (
              <CheckCircle2 className="h-4 w-4 shrink-0 text-emerald-500" />
            ) : isRejected ? (
              <XCircle className="h-4 w-4 shrink-0 text-rose-500" />
            ) : (
              <Lock className="h-4 w-4 shrink-0 text-amber-500" />
            )}
            <h4 className="aegis-text-primary truncate text-xs font-bold">
              {card.plan.triggerTitle}
            </h4>
          </div>
          {card.plan.plainSummary && (
            <p className="aegis-text-secondary mt-1 text-[11.5px] leading-relaxed">
              {card.plan.plainSummary}
            </p>
          )}
        </div>
        <span
          className={`shrink-0 rounded-full px-2.5 py-0.5 text-[10px] font-bold ${
            isCompleted
              ? "bg-emerald-500/15 text-emerald-500"
              : isRejected
                ? "bg-rose-500/15 text-rose-500"
                : "bg-amber-500/15 text-amber-500"
          }`}
        >
          {isCompleted
            ? t.chat.planCompleted
            : isRejected
              ? t.chat.planRejected
              : t.chat.planAwaiting}
        </span>
      </div>

      {card.plan.rootCause && (
        <p className="aegis-text-muted mt-2 text-[11px]">
          <strong className="aegis-text-secondary">{t.chat.rootCauseLabel}:</strong>{" "}
          {card.plan.rootCause}
        </p>
      )}

      {/* Before vs After Summary when Completed */}
      {isCompleted && card.plan.beforeAfter && (
        <div className="mt-3 grid grid-cols-3 gap-2">
          <div className="rounded-xl border border-emerald-500/25 bg-emerald-500/10 p-2.5">
            <p className="aegis-text-muted text-[9.5px] font-semibold uppercase">
              {t.chat.beforeAfterRam}
            </p>
            <p className="aegis-text-primary text-xs font-bold tabular-nums">
              {card.plan.beforeAfter.ramBeforePercent}% → {card.plan.beforeAfter.ramAfterPercent}%
            </p>
          </div>
          <div className="rounded-xl border border-emerald-500/25 bg-emerald-500/10 p-2.5">
            <p className="aegis-text-muted text-[9.5px] font-semibold uppercase">
              {t.chat.beforeAfterDisk}
            </p>
            <p className="aegis-text-primary text-xs font-bold tabular-nums">
              {card.plan.beforeAfter.diskBeforeFreeGb} → {card.plan.beforeAfter.diskAfterFreeGb} GB
            </p>
          </div>
          <div className="rounded-xl border border-emerald-500/25 bg-emerald-500/10 p-2.5">
            <p className="aegis-text-muted text-[9.5px] font-semibold uppercase">
              {t.chat.beforeAfterScore}
            </p>
            <p className="aegis-text-primary text-xs font-bold tabular-nums">
              {card.plan.beforeAfter.healthBefore} → {card.plan.beforeAfter.healthAfter}
            </p>
          </div>
        </div>
      )}

      {/* Action Steps */}
      <div className="mt-3 space-y-2">
        {card.plan.items.map((item) => {
          const checked = isLocked ? selectedIds.includes(item.id) : item.selected;
          const techOpen = Boolean(showTech[item.id]);
          const isPwshCmd = item.toolName === "run_pwsh_command";
          const pwshScript =
            isPwshCmd && typeof (item.toolArgs as { script?: unknown })?.script === "string"
              ? (item.toolArgs as { script: string }).script
              : "";
          return (
            <div key={item.id} className="aegis-subtle-surface rounded-xl p-3">
              <div className="flex items-start gap-2.5">
                <button
                  type="button"
                  disabled={!isLocked || busy}
                  onClick={() => toggleItem(item.id)}
                  aria-label={item.title}
                  className={`mt-0.5 flex h-4.5 w-4.5 shrink-0 items-center justify-center rounded border transition ${
                    checked
                      ? "border-[#141416] bg-[#141416] text-white"
                      : "border-zinc-400/70 bg-transparent text-transparent"
                  } disabled:cursor-not-allowed`}
                >
                  <Check className="h-3 w-3" />
                </button>
                <div className="min-w-0 flex-1">
                  <div className="flex flex-wrap items-center justify-between gap-1.5">
                    <div className="flex flex-wrap items-center gap-1.5">
                      <span className="aegis-text-primary text-xs font-semibold">{item.title}</span>
                      {isPwshCmd && (
                        <span className="inline-flex items-center gap-1 rounded-full border border-sky-500/30 bg-sky-500/15 px-2 py-0.5 text-[9.5px] font-bold text-sky-400">
                          <Terminal className="h-2.5 w-2.5" />
                          {t.chat.pwshCmdBadge}
                        </span>
                      )}
                    </div>
                    <div className="flex items-center gap-1.5">
                      <RiskBadge risk={item.riskLevel as "LOW" | "MEDIUM" | "HIGH"} />
                      <span className="aegis-text-muted text-[10px]">{item.reversibilityLabel}</span>
                    </div>
                  </div>
                  <p className="aegis-text-secondary mt-1 text-[11px]">{item.whyRecommended}</p>

                  {/* Exact PowerShell script ALWAYS visible before user approves */}
                  {isPwshCmd && pwshScript && (
                    <div className="mt-2 overflow-hidden rounded-lg border border-white/10 bg-[#111318]">
                      <div className="flex items-center justify-between border-b border-white/10 px-2.5 py-1">
                        <span className="text-[9.5px] font-semibold text-zinc-400">
                          {t.chat.pwshScriptPreview}
                        </span>
                        <button
                          type="button"
                          onClick={() => handleCopyScript(item.id, pwshScript)}
                          className="inline-flex items-center gap-1 rounded-md bg-white/10 px-2 py-0.5 text-[9.5px] font-semibold text-zinc-200 transition hover:bg-white/20"
                        >
                          {copiedId === item.id ? (
                            <Check className="h-2.5 w-2.5 text-emerald-400" />
                          ) : (
                            <Copy className="h-2.5 w-2.5" />
                          )}
                          {copiedId === item.id ? t.chat.pwshCopied : t.chat.pwshCopy}
                        </button>
                      </div>
                      <pre className="max-h-40 overflow-auto p-2.5 font-mono text-[10.5px] leading-relaxed text-emerald-300">
                        {pwshScript}
                      </pre>
                    </div>
                  )}

                  <div className="mt-1.5 flex items-center justify-between gap-2">
                    <span className="aegis-text-muted text-[10.5px] font-medium">
                      {item.estimatedImpact}
                    </span>
                    {!isPwshCmd && (
                      <button
                        type="button"
                        onClick={() => setShowTech((p) => ({ ...p, [item.id]: !p[item.id] }))}
                        className="aegis-text-secondary inline-flex items-center gap-1 text-[10.5px] font-semibold hover:opacity-80"
                      >
                        <Terminal className="h-3 w-3" />
                        {t.chat.techDetails}
                        {techOpen ? <ChevronUp className="h-3 w-3" /> : <ChevronDown className="h-3 w-3" />}
                      </button>
                    )}
                  </div>
                  {!isPwshCmd && techOpen && (
                    <pre className="mt-2 overflow-x-auto rounded-lg bg-[#141416] p-2 font-mono text-[10px] text-emerald-300">
                      {item.toolName} {JSON.stringify(item.toolArgs)}
                    </pre>
                  )}
                </div>
              </div>
            </div>
          );
        })}
      </div>

      {/* Footer Actions */}
      <div className="mt-3 flex flex-wrap items-center justify-between gap-2 border-t border-zinc-500/15 pt-3">
        <span className="aegis-text-muted text-[10.5px] font-medium">
          {card.plan.totalEstimatedSavings}
        </span>

        {isLocked && (
          <div className="flex items-center gap-2">
            <button
              type="button"
              disabled={busy}
              onClick={onReject}
              className="aegis-subtle-surface aegis-text-primary rounded-full px-3.5 py-1.5 text-xs font-semibold transition hover:opacity-80 disabled:opacity-40"
            >
              {t.chat.rejectBtn}
            </button>
            <button
              type="button"
              disabled={busy || selectedIds.length === 0}
              onClick={() => onApprove(selectedIds)}
              className="inline-flex items-center gap-1.5 rounded-full bg-[#141416] px-4 py-1.5 text-xs font-semibold text-white transition hover:bg-zinc-800 disabled:opacity-40"
            >
              {busy ? (
                <Loader2 className="h-3.5 w-3.5 animate-spin" />
              ) : (
                <CheckCircle2 className="h-3.5 w-3.5" />
              )}
              {t.chat.approveBtn} ({selectedIds.length})
            </button>
          </div>
        )}

        {isCompleted && (
          <button
            type="button"
            onClick={onOpenRollback}
            className="aegis-subtle-surface aegis-text-primary inline-flex items-center gap-1.5 rounded-full px-3.5 py-1.5 text-xs font-semibold transition hover:opacity-85"
          >
            <RotateCcw className="h-3.5 w-3.5" />
            {t.plan.viewRollback}
          </button>
        )}
      </div>
    </div>
  );
}
