import { Terminal } from "lucide-react";

export function ExecutionTrace() {
  return (
    <section className="space-y-4">
      <div className="rounded-xl border border-slate-800 bg-slate-900/70 p-5">
        <div className="flex items-center gap-3">
          <Terminal className="h-5 w-5 text-violet-400" />
          <div>
            <h2 className="text-base font-semibold text-slate-100">Execution Trace</h2>
            <p className="text-xs text-slate-400">
              Placeholder view — Append-only audit trail for Tier-1, Tier-2, and Simulation calls
            </p>
          </div>
        </div>
      </div>

      <div className="rounded-xl border border-slate-800 bg-slate-950/60 p-4 font-mono text-xs text-slate-400">
        [BOOT] Execution trace module initialized (placeholder).
      </div>
    </section>
  );
}
