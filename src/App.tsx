import { useState } from "react";
import { ShieldCheck } from "lucide-react";
import { ActionPlanConsole } from "./components/ActionPlanConsole";
import { ExecutionTrace } from "./components/ExecutionTrace";
import { HealthDashboard } from "./components/HealthDashboard";
import { RollbackHistory } from "./components/RollbackHistory";
import type { AgentState } from "./types/agent";
import "./App.css";

type ActiveView = "health" | "plan" | "trace" | "rollback";

const NAV_ITEMS: { id: ActiveView; label: string }[] = [
  { id: "health", label: "Health Dashboard" },
  { id: "plan", label: "Action Plan" },
  { id: "trace", label: "Execution Trace" },
  { id: "rollback", label: "Rollback History" },
];

function App() {
  const [activeView, setActiveView] = useState<ActiveView>("health");
  const agentState: AgentState = "IDLE";

  return (
    <div className="min-h-screen bg-slate-950 text-slate-100">
      <header className="border-b border-slate-800 bg-slate-900/80 px-6 py-4">
        <div className="mx-auto flex max-w-5xl flex-wrap items-center justify-between gap-4">
          <div className="flex items-center gap-3">
            <div className="flex h-9 w-9 items-center justify-center rounded-lg bg-sky-500/15 text-sky-400">
              <ShieldCheck className="h-5 w-5" />
            </div>
            <div>
              <h1 className="text-base font-semibold tracking-tight text-white">AegisPC</h1>
              <p className="text-xs text-slate-400">
                Autonomous Windows Self-Healing &amp; Performance Agent
              </p>
            </div>
          </div>

          <nav className="flex flex-wrap gap-2" aria-label="Main views">
            {NAV_ITEMS.map((item) => {
              const isActive = activeView === item.id;
              return (
                <button
                  key={item.id}
                  type="button"
                  onClick={() => setActiveView(item.id)}
                  className={`rounded-lg px-3 py-1.5 text-xs font-medium transition ${
                    isActive
                      ? "bg-sky-500 text-slate-950"
                      : "border border-slate-700 bg-slate-800/70 text-slate-300 hover:bg-slate-800"
                  }`}
                >
                  {item.label}
                </button>
              );
            })}
          </nav>
        </div>
      </header>

      <main className="mx-auto max-w-5xl p-6">
        {activeView === "health" && <HealthDashboard agentState={agentState} />}
        {activeView === "plan" && <ActionPlanConsole />}
        {activeView === "trace" && <ExecutionTrace />}
        {activeView === "rollback" && <RollbackHistory />}
      </main>
    </div>
  );
}

export default App;
