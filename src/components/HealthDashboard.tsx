import { Activity, Cpu, HardDrive } from "lucide-react";
import type { AgentState } from "../types/agent";

interface HealthDashboardProps {
  agentState: AgentState;
}

export function HealthDashboard({ agentState }: HealthDashboardProps) {
  return (
    <section className="space-y-4">
      <div className="flex items-center justify-between rounded-xl border border-slate-800 bg-slate-900/70 p-5">
        <div className="flex items-center gap-3">
          <Activity className="h-5 w-5 text-emerald-400" />
          <div>
            <h2 className="text-base font-semibold text-slate-100">Health Dashboard</h2>
            <p className="text-xs text-slate-400">
              Placeholder view — Native daemon telemetry &amp; Windows Event Log stream
            </p>
          </div>
        </div>
        <span className="rounded-full border border-emerald-500/30 bg-emerald-500/10 px-3 py-1 text-xs font-medium text-emerald-300">
          State: {agentState}
        </span>
      </div>

      <div className="grid gap-4 sm:grid-cols-2">
        <div className="rounded-xl border border-slate-800 bg-slate-900/50 p-4">
          <div className="flex items-center gap-2 text-sm font-medium text-slate-300">
            <Cpu className="h-4 w-4 text-sky-400" />
            <span>CPU &amp; Memory Telemetry</span>
          </div>
          <p className="mt-2 text-xs text-slate-500">Awaiting Rust sysinfo daemon integration.</p>
        </div>

        <div className="rounded-xl border border-slate-800 bg-slate-900/50 p-4">
          <div className="flex items-center gap-2 text-sm font-medium text-slate-300">
            <HardDrive className="h-4 w-4 text-amber-400" />
            <span>Storage &amp; Win32 Event Log</span>
          </div>
          <p className="mt-2 text-xs text-slate-500">Awaiting Windows EventLog reader integration.</p>
        </div>
      </div>
    </section>
  );
}
