import { ArrowRight, Lock, RotateCcw, Sparkles } from "lucide-react";
import { useI18n } from "../i18n/I18nContext";
import type { AgentState, TraceEvent } from "../types/agent";

interface AgentActivityPillProps {
  agentState: AgentState;
  latestTrace?: TraceEvent;
  onOpenActionPlan: () => void;
}

export function AgentActivityPill({
  agentState,
  latestTrace,
  onOpenActionPlan,
}: AgentActivityPillProps) {
  const { t } = useI18n();
  if (agentState === "MONITORING" || agentState === "COMPLETED") {
    return null;
  }

  const isGate = agentState === "AWAITING_HUMAN_APPROVAL";
  const isRollback = agentState === "ROLLED_BACK";

  return (
    <div className="pointer-events-none fixed inset-x-0 bottom-5 z-40 flex justify-center px-4">
      <div className="aegis-sticky-glass pointer-events-auto flex max-w-2xl flex-wrap items-center gap-3 rounded-full px-4 py-2">
        <span
          className={`flex h-6 w-6 items-center justify-center rounded-full ${
            isGate
              ? "bg-amber-500/20 text-amber-600"
              : isRollback
                ? "bg-amber-500/20 text-amber-600"
                : "bg-[#141416] text-white"
          }`}
        >
          {isGate ? (
            <Lock className="h-3.5 w-3.5" />
          ) : isRollback ? (
            <RotateCcw className="h-3.5 w-3.5" />
          ) : (
            <Sparkles className="h-3.5 w-3.5 animate-pulse" />
          )}
        </span>

        <div className="min-w-0 text-xs">
          <span className="aegis-text-primary font-semibold">{agentState}</span>
          {latestTrace?.toolName && (
            <span className="aegis-text-muted ml-2 font-mono text-[11px]">
              · {latestTrace.toolName}()
            </span>
          )}
        </div>

        {isGate && (
          <button
            type="button"
            onClick={onOpenActionPlan}
            className="inline-flex items-center gap-1 rounded-full bg-[#141416] px-3 py-1 text-[11px] font-semibold text-white transition hover:bg-zinc-800"
          >
            {t.pill.reviewPlan}
            <ArrowRight className="h-3 w-3" />
          </button>
        )}
      </div>
    </div>
  );
}
