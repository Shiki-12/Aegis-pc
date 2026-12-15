import type { AgentState, RiskLevel } from "../../types/agent";

export function AgentStatePill({ state }: { state: AgentState }) {
  const isGate = state === "AWAITING_HUMAN_APPROVAL";
  const isAlert = state === "TRIGGERED" || state === "ROLLED_BACK";

  const pillClass = isGate
    ? "border-amber-500/35 bg-amber-500/15 text-amber-600"
    : isAlert
      ? "border-rose-500/30 bg-rose-500/15 text-rose-500"
      : "aegis-subtle-surface aegis-text-primary";

  const dotClass = isGate
    ? "bg-amber-500 animate-pulse"
    : isAlert
      ? "bg-rose-500 animate-ping"
      : "bg-current animate-pulse";

  return (
    <span
      className={`inline-flex items-center gap-2 rounded-full border px-3 py-1 text-[11px] font-semibold tracking-wide transition-all duration-200 ${pillClass}`}
    >
      <span className={`h-1.5 w-1.5 rounded-full ${dotClass}`} />
      {state}
    </span>
  );
}

export function RiskBadge({ risk }: { risk: RiskLevel }) {
  const map: Record<RiskLevel, string> = {
    LOW: "border-emerald-500/30 bg-emerald-500/12 text-emerald-600",
    MEDIUM: "border-amber-500/35 bg-amber-500/15 text-amber-600",
    HIGH: "border-rose-500/30 bg-rose-500/12 text-rose-500",
  };
  return (
    <span
      className={`inline-flex items-center rounded-full border px-2.5 py-0.5 text-[10px] font-bold tracking-wider uppercase ${map[risk]}`}
    >
      {risk} RISK
    </span>
  );
}
