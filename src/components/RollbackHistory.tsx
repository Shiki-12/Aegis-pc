import { History } from "lucide-react";

export function RollbackHistory() {
  return (
    <section className="space-y-4">
      <div className="rounded-xl border border-slate-800 bg-slate-900/70 p-5">
        <div className="flex items-center gap-3">
          <History className="h-5 w-5 text-amber-400" />
          <div>
            <h2 className="text-base font-semibold text-slate-100">Rollback History</h2>
            <p className="text-xs text-slate-400">
              Placeholder view — Pre-mutation SQLite snapshots &amp; state restoration log
            </p>
          </div>
        </div>
      </div>

      <div className="rounded-xl border border-slate-800 bg-slate-900/40 p-6 text-center text-sm text-slate-400">
        No snapshots recorded yet. Storage target: <code className="text-slate-300">%APPDATA%\AegisPC\aegis.db</code>
      </div>
    </section>
  );
}
