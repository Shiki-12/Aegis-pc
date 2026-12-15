import { Clock, Lock, RotateCcw, Terminal, X } from "lucide-react";
import type { AgentState, TraceEvent } from "../types/agent";
import { AgentStatePill } from "./ui/StateBadge";

interface ExecutionTraceProps {
  events: TraceEvent[];
  agentState: AgentState;
  variant?: "page" | "drawer";
  onClose?: () => void;
}

export function ExecutionTrace({
  events,
  agentState,
  variant = "page",
  onClose,
}: ExecutionTraceProps) {
  const isDrawer = variant === "drawer";

  return (
    <section
      className={`flex flex-col rounded-[24px] ${
        isDrawer
          ? "aegis-sticky-glass h-full w-80 shrink-0 p-4 xl:w-96"
          : "aegis-card p-5"
      }`}
    >
      <div className="mb-3 flex items-center justify-between gap-2 border-b border-zinc-500/14 pb-3">
        <div className="flex items-center gap-2.5">
          <div className="flex h-8 w-8 shrink-0 items-center justify-center rounded-xl bg-[#141416] text-white">
            <Terminal className="h-4 w-4" />
          </div>
          <div className="min-w-0">
            <h2 className="aegis-text-primary truncate text-sm font-bold">
              Live Execution Trace
            </h2>
            <p className="aegis-text-muted truncate text-[11px]">
              Kronologi tool calls &amp; transisi state agen
            </p>
          </div>
        </div>

        <div className="flex items-center gap-2">
          {!isDrawer && agentState !== "MONITORING" && <AgentStatePill state={agentState} />}
          {isDrawer && onClose && (
            <button
              type="button"
              onClick={onClose}
              aria-label="Close execution trace drawer"
              className="aegis-subtle-surface aegis-text-secondary rounded-full p-1.5"
            >
              <X className="h-4 w-4" />
            </button>
          )}
        </div>
      </div>

      {events.length === 0 ? (
        <div className="flex min-h-[260px] flex-col items-center justify-center text-center">
          <Terminal className="aegis-text-muted h-7 w-7 opacity-60" />
          <p className="aegis-text-primary mt-3 text-sm font-semibold">Belum Ada Jejak Eksekusi</p>
          <p className="aegis-text-muted mt-1 max-w-xs text-xs">
            Jalankan Deep Audit atau uji gejala cepat untuk memantau pemanggilan tool secara live.
          </p>
        </div>
      ) : (
        <div
          className={`aegis-scroll flex flex-col gap-2.5 overflow-y-auto pr-1 ${
            isDrawer ? "flex-1" : "max-h-[580px]"
          }`}
        >
          {events.map((ev) => {
            const isGate = ev.status === "GATE";
            const isRollback = ev.status === "ROLLED_BACK";

            return (
              <article
                key={ev.id}
                className={`rounded-2xl border p-3.5 transition-all duration-200 ${
                  isGate
                    ? "border-amber-500/40 bg-[#141416] text-zinc-50 shadow-sm"
                    : isRollback
                      ? "border-amber-500/35 bg-amber-500/12"
                      : "aegis-subtle-surface"
                }`}
              >
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <div className="flex items-center gap-2">
                    <span
                      className={`inline-flex items-center gap-1 font-mono text-[10px] tabular-nums ${
                        isGate ? "text-zinc-400" : "aegis-text-muted"
                      }`}
                    >
                      <Clock className="h-3 w-3" />
                      {ev.timestamp}
                    </span>
                    <span
                      className={`rounded-full px-2 py-0.5 text-[10px] font-bold ${
                        isGate
                          ? "bg-amber-400 text-zinc-950"
                          : isRollback
                            ? "bg-amber-500/25 text-amber-700"
                            : "aegis-subtle-surface aegis-text-secondary"
                      }`}
                    >
                      {ev.phase}
                    </span>
                  </div>

                  <div className="flex items-center gap-1.5">
                    {ev.toolTier && (
                      <span
                        className={`rounded-full px-2 py-0.5 text-[9px] font-bold ${
                          ev.toolTier === "TIER_2"
                            ? "bg-[#141416] text-white"
                            : "aegis-subtle-surface aegis-text-secondary"
                        }`}
                      >
                        {ev.toolTier}
                      </span>
                    )}
                    {typeof ev.durationMs === "number" && (
                      <span
                        className={`font-mono text-[10px] font-semibold tabular-nums ${
                          isGate ? "text-zinc-300" : "aegis-text-muted"
                        }`}
                      >
                        {ev.durationMs} ms
                      </span>
                    )}
                  </div>
                </div>

                <p
                  className={`mt-2 flex items-start gap-1.5 text-xs leading-relaxed ${
                    isGate ? "font-semibold text-amber-200" : "aegis-text-primary"
                  }`}
                >
                  {isGate && <Lock className="mt-0.5 h-3.5 w-3.5 shrink-0 text-amber-300" />}
                  {isRollback && (
                    <RotateCcw className="mt-0.5 h-3.5 w-3.5 shrink-0 text-amber-600" />
                  )}
                  <span>{ev.thought}</span>
                </p>

                {ev.toolName && (
                  <div
                    className={`mt-2 rounded-xl px-3 py-2 font-mono text-[11px] ${
                      isGate
                        ? "bg-white/10 text-zinc-200"
                        : "aegis-subtle-surface aegis-text-secondary"
                    }`}
                  >
                    <div className="break-all">
                      <span className={isGate ? "font-bold text-white" : "aegis-text-primary font-bold"}>
                        {ev.toolName}
                      </span>
                      {ev.toolArgsSummary && (
                        <span className="opacity-75">({ev.toolArgsSummary})</span>
                      )}
                    </div>
                    {ev.toolOutputSummary && (
                      <p className="mt-1 text-[10px] opacity-85">→ {ev.toolOutputSummary}</p>
                    )}
                  </div>
                )}
              </article>
            );
          })}
        </div>
      )}
    </section>
  );
}
