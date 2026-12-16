import { useEffect, useState } from "react";
import { X } from "lucide-react";
import { ActionPlanConsole } from "./components/ActionPlanConsole";
import { AgentActivityPill } from "./components/AgentActivityPill";
import { CommandPalette } from "./components/CommandPalette";
import { DetailsView } from "./components/DetailsView";
import { ExecutionTrace } from "./components/ExecutionTrace";
import { HealthDashboard } from "./components/HealthDashboard";
import { RollbackHistory } from "./components/RollbackHistory";
import { SettingsView } from "./components/SettingsView";
import { Sidebar } from "./components/Sidebar";
import { TitleBar } from "./components/TitleBar";
import { aegisBridge } from "./services/aegisBridge";
import type {
  ActiveView,
  AegisStoreSnapshot,
  DiagnosticTriggerContext,
  SimulationScenarioId,
} from "./types/agent";
import "./App.css";

function App() {
  const [snapshot, setSnapshot] = useState<AegisStoreSnapshot>(() => aegisBridge.getSnapshot());
  const [activeView, setActiveView] = useState<ActiveView>("health");
  const [traceDrawerOpen, setTraceDrawerOpen] = useState<boolean>(false);
  const [commandPaletteOpen, setCommandPaletteOpen] = useState<boolean>(false);

  useEffect(() => {
    const unsubscribe = aegisBridge.subscribe(setSnapshot);
    let unlistenRuntime: (() => void) | null = null;

    void aegisBridge
      .initRuntimeListeners(() => {
        setActiveView("plan");
        setTraceDrawerOpen(true);
        void aegisBridge.runDeepAudit();
      })
      .then((fn) => {
        unlistenRuntime = fn;
      });

    const handleGlobalKeyDown = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "k") {
        e.preventDefault();
        setCommandPaletteOpen((open) => !open);
      }
    };
    window.addEventListener("keydown", handleGlobalKeyDown);

    return () => {
      unsubscribe();
      window.removeEventListener("keydown", handleGlobalKeyDown);
      if (unlistenRuntime) unlistenRuntime();
    };
  }, []);

  const handleTriggerScenario = (scenarioId: SimulationScenarioId) => {
    setTraceDrawerOpen(true);
    setActiveView("plan");
    void aegisBridge.triggerScenario(scenarioId);
  };

  const handleRunDeepAudit = () => {
    setTraceDrawerOpen(true);
    setActiveView("plan");
    void aegisBridge.runDeepAudit();
  };

  const handleToggleGlassTheme = () => {
    const nextTheme = snapshot.appearance.glassTheme === "light" ? "dark" : "light";
    void aegisBridge.setAppearance({ glassTheme: nextTheme });
  };

  const handleAnalyzeFromDetails = (ctx: DiagnosticTriggerContext) => {
    setTraceDrawerOpen(true);
    setActiveView("plan");
    void aegisBridge.analyzeSystemDiagnostic(ctx);
  };

  const isWin10MicaAmbient =
    snapshot.appearance.material === "mica" && !snapshot.appearance.supportsNativeMica;

  return (
    <div
      className={`aegis-shell flex h-screen w-screen flex-col overflow-hidden rounded-[24px] transition-colors duration-200 ${
        isWin10MicaAmbient ? "aegis-shell-mica-win10" : ""
      }`}
    >
      <TitleBar
        agentState={snapshot.agentState}
        glassTheme={snapshot.appearance.glassTheme}
        simulationMode={snapshot.simulationMode}
        offlineMode={snapshot.offlineMode}
        traceOpen={traceDrawerOpen}
        traceCount={snapshot.traceEvents.length}
        onOpenCommandPalette={() => setCommandPaletteOpen(true)}
        onToggleTheme={handleToggleGlassTheme}
        onToggleTraceDrawer={() => setTraceDrawerOpen((open) => !open)}
      />

      {snapshot.statusBanner && (
        <div className="mx-5 mt-3 flex items-center justify-between gap-3 rounded-2xl border border-amber-500/35 bg-amber-500/15 px-4 py-2 text-xs font-medium text-amber-700">
          <span>{snapshot.statusBanner}</span>
          <button
            type="button"
            onClick={() => aegisBridge.clearBanner()}
            className="rounded-full p-1 hover:bg-amber-500/20"
          >
            <X className="h-3.5 w-3.5" />
          </button>
        </div>
      )}

      <div className="flex min-h-0 flex-1 gap-4 p-4">
        <Sidebar
          activeView={activeView}
          agentState={snapshot.agentState}
          onSelectView={setActiveView}
        />

        <main className="aegis-scroll min-w-0 flex-1 overflow-y-auto px-1 pt-1 md:px-2">
          {activeView === "health" && (
            <HealthDashboard
              agentState={snapshot.agentState}
              telemetry={snapshot.telemetry}
              hygiene={snapshot.hygiene}
              rollbackHistory={snapshot.rollbackHistory}
              onRunDeepAudit={handleRunDeepAudit}
              onRunQuickScan={() => void aegisBridge.runQuickScan()}
              onTriggerScenario={handleTriggerScenario}
              onOpenRollback={() => setActiveView("rollback")}
              onOpenActionPlan={() => setActiveView("plan")}
              onOpenDetails={() => setActiveView("details")}
            />
          )}

          {activeView === "details" && (
            <DetailsView onAnalyzeWithAI={handleAnalyzeFromDetails} />
          )}

          {activeView === "plan" && (
            <ActionPlanConsole
              agentState={snapshot.agentState}
              activePlan={snapshot.activePlan}
              onToggleItem={(itemId) => aegisBridge.togglePlanItem(itemId)}
              onApproveAndExecute={() => void aegisBridge.approveAndExecute()}
              onRejectPlan={() => aegisBridge.rejectPlan()}
              onRunDeepAudit={handleRunDeepAudit}
              onOpenRollback={() => setActiveView("rollback")}
              onReturnToMonitoring={() => {
                aegisBridge.returnToMonitoring();
                setActiveView("health");
              }}
            />
          )}

          {activeView === "trace" && (
            <ExecutionTrace
              events={snapshot.traceEvents}
              agentState={snapshot.agentState}
              variant="page"
            />
          )}

          {activeView === "rollback" && (
            <RollbackHistory
              sessions={snapshot.rollbackHistory}
              onRollback={(sessionId) => aegisBridge.rollbackSession(sessionId)}
            />
          )}

          {activeView === "settings" && (
            <SettingsView
              appearance={snapshot.appearance}
              daemonSettings={snapshot.daemonSettings}
              privilege={snapshot.privilege}
              simulationMode={snapshot.simulationMode}
              offlineMode={snapshot.offlineMode}
              onChangeAppearance={(next) => void aegisBridge.setAppearance(next)}
              onChangeDaemonSettings={(next) => void aegisBridge.updateDaemonSettings(next)}
              onRestartAsAdmin={() => void aegisBridge.restartAsAdmin()}
              onToggleSimulation={(enabled) => aegisBridge.setSimulationMode(enabled)}
              onTriggerScenario={handleTriggerScenario}
              onToggleOffline={(offline) => aegisBridge.setOfflineMode(offline)}
            />
          )}
        </main>

        {traceDrawerOpen && activeView !== "trace" && (
          <ExecutionTrace
            events={snapshot.traceEvents}
            agentState={snapshot.agentState}
            variant="drawer"
            onClose={() => setTraceDrawerOpen(false)}
          />
        )}
      </div>

      <AgentActivityPill
        agentState={snapshot.agentState}
        latestTrace={snapshot.traceEvents[0]}
        onOpenActionPlan={() => setActiveView("plan")}
      />

      <CommandPalette
        open={commandPaletteOpen}
        glassTheme={snapshot.appearance.glassTheme}
        onClose={() => setCommandPaletteOpen(false)}
        onNavigate={setActiveView}
        onRunDeepAudit={handleRunDeepAudit}
        onTriggerScenario={handleTriggerScenario}
        onToggleTheme={handleToggleGlassTheme}
        onChangeMaterial={(material) => void aegisBridge.setAppearance({ material })}
      />
    </div>
  );
}

export default App;
