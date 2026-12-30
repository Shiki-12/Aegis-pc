import { useCallback, useEffect, useState } from "react";
import {
  Activity,
  Cpu,
  ListTree,
  Monitor,
  Network,
  Pause,
  Play,
  Power,
  RefreshCw,
  Thermometer,
  X,
} from "lucide-react";
import { formatMessage } from "../i18n/format";
import { useI18n } from "../i18n/I18nContext";
import { aegisBridge } from "../services/aegisBridge";
import { agentBridge } from "../services/agentBridge";
import { supportsUacElevation } from "../services/platform";
import type {
  DetailsSubTab,
  DiagnosticTriggerContext,
  GroupedProcessesSnapshot,
  HardwareProfile,
  NetworkSnapshot,
  PerformanceSnapshot,
  PlatformInfo,
  ProcessesSnapshot,
  StartupServicesSnapshot,
  ThermalSnapshot,
} from "../types/agent";
import { AboutComputerSubTab } from "./details/AboutComputerSubTab";
import { NetworkSubTab } from "./details/NetworkSubTab";
import { PerformanceSubTab } from "./details/PerformanceSubTab";
import { ProcessesSubTab } from "./details/ProcessesSubTab";
import { StartupServicesSubTab } from "./details/StartupServicesSubTab";
import { ThermalSubTab } from "./details/ThermalSubTab";

interface DetailsViewProps {
  platform: PlatformInfo;
  initialSubTab?: DetailsSubTab;
  onSubTabChange?: (tab: DetailsSubTab) => void;
  onAnalyzeWithAI: (ctx: DiagnosticTriggerContext) => void;
  onAskAiAboutPc?: (prompt: string) => void;
}

export function DetailsView({
  platform,
  initialSubTab = "performance",
  onSubTabChange,
  onAnalyzeWithAI,
  onAskAiAboutPc,
}: DetailsViewProps) {
  const { t } = useI18n();
  const canElevate = supportsUacElevation(platform);
  const restartAsAdmin = canElevate ? () => void aegisBridge.restartAsAdmin() : undefined;
  const [subTab, setSubTab] = useState<DetailsSubTab>(initialSubTab);
  const [livePaused, setLivePaused] = useState(false);
  const [loading, setLoading] = useState(false);
  const [feedback, setFeedback] = useState<{ kind: "ok" | "err"; message: string } | null>(null);

  const [performance, setPerformance] = useState<PerformanceSnapshot | null>(null);
  const [processes, setProcesses] = useState<ProcessesSnapshot | null>(null);
  const [groupedProcesses, setGroupedProcesses] = useState<GroupedProcessesSnapshot | null>(null);
  const [network, setNetwork] = useState<NetworkSnapshot | null>(null);
  const [thermal, setThermal] = useState<ThermalSnapshot | null>(null);
  const [startupServices, setStartupServices] = useState<StartupServicesSnapshot | null>(null);
  const [hardwareProfile, setHardwareProfile] = useState<HardwareProfile | null>(null);

  const subTabs: Array<{ id: DetailsSubTab; label: string; icon: typeof Cpu }> = [
    { id: "performance", label: t.details.tabPerformance, icon: Cpu },
    { id: "processes", label: t.details.tabProcesses, icon: ListTree },
    { id: "network", label: t.details.tabNetwork, icon: Network },
    { id: "startup", label: t.details.tabStartup, icon: Power },
    { id: "thermal", label: t.details.tabThermal, icon: Thermometer },
    { id: "about", label: t.details.tabAbout, icon: Monitor },
  ];

  useEffect(() => {
    setSubTab(initialSubTab);
  }, [initialSubTab]);

  const fetchActiveSubTab = useCallback(
    async (force = false) => {
      setLoading(true);
      try {
        if (subTab === "performance") {
          setPerformance(await aegisBridge.getDetailsPerformance());
        } else if (subTab === "processes") {
          const [grouped, flat] = await Promise.all([
            aegisBridge.getGroupedHeavyProcesses(),
            aegisBridge.getDetailsProcesses(),
          ]);
          setGroupedProcesses(grouped);
          setProcesses(flat);
        } else if (subTab === "network") {
          setNetwork(await aegisBridge.getDetailsNetwork());
        } else if (subTab === "thermal") {
          setThermal(await aegisBridge.getDetailsThermal(force));
        } else if (subTab === "startup") {
          setStartupServices(await aegisBridge.getDetailsStartupServices(force));
        } else if (subTab === "about") {
          const prof = force
            ? await agentBridge.refreshHardwareProfile()
            : await agentBridge.getHardwareProfile();
          setHardwareProfile(prof);
        }
      } catch (err) {
        setFeedback({
          kind: "err",
          message: err instanceof Error ? err.message : String(err),
        });
      } finally {
        setLoading(false);
      }
    },
    [subTab],
  );

  // Zero-idle-overhead lifecycle polling with in-flight guard and hidden-window pause.
  useEffect(() => {
    let cancelled = false;
    let inFlight = false;
    const load = async () => {
      if (cancelled || inFlight || document.visibilityState === "hidden") return;
      inFlight = true;
      try {
        await fetchActiveSubTab(false);
      } finally {
        inFlight = false;
      }
    };
    void load();

    if (livePaused || subTab === "startup" || subTab === "about") {
      return () => {
        cancelled = true;
      };
    }

    const intervalMs = subTab === "thermal" ? 5000 : 3000;
    const timer = window.setInterval(() => {
      void load();
    }, intervalMs);

    return () => {
      cancelled = true;
      window.clearInterval(timer);
    };
  }, [fetchActiveSubTab, livePaused, subTab]);

  const handleOpenLocation = async (pid: number) => {
    try {
      const path = await aegisBridge.openProcessLocation(pid);
      setFeedback({ kind: "ok", message: formatMessage(t.details.openedLocation, { path }) });
    } catch (err) {
      setFeedback({ kind: "err", message: String(err) });
    }
  };

  const handleTerminateProcess = async (pid: number, name: string) => {
    try {
      const msg = await aegisBridge.terminateProcessSafe(pid, name);
      setFeedback({ kind: "ok", message: msg });
      const [grouped, flat] = await Promise.all([
        aegisBridge.getGroupedHeavyProcesses(),
        aegisBridge.getDetailsProcesses(),
      ]);
      setGroupedProcesses(grouped);
      setProcesses(flat);
    } catch (err) {
      setFeedback({ kind: "err", message: String(err) });
    }
  };

  const handleTerminateGroup = async (processName: string, pids: number[]) => {
    try {
      const msg = await aegisBridge.terminateAppGroup(processName, pids);
      setFeedback({ kind: "ok", message: msg });
      const [grouped, flat] = await Promise.all([
        aegisBridge.getGroupedHeavyProcesses(),
        aegisBridge.getDetailsProcesses(),
      ]);
      setGroupedProcesses(grouped);
      setProcesses(flat);
    } catch (err) {
      setFeedback({ kind: "err", message: String(err) });
    }
  };

  const handleRestartProcess = async (pid: number, name: string) => {
    try {
      const msg = await aegisBridge.restartProcessSafe(pid, name);
      setFeedback({ kind: "ok", message: msg });
      window.setTimeout(() => {
        void Promise.all([
          aegisBridge.getGroupedHeavyProcesses(),
          aegisBridge.getDetailsProcesses(),
        ])
          .then(([grouped, flat]) => {
            setGroupedProcesses(grouped);
            setProcesses(flat);
          })
          .catch(() => {});
      }, 650);
    } catch (err) {
      setFeedback({ kind: "err", message: String(err) });
    }
  };

  const handleToggleStartup = async (id: string, enabled: boolean) => {
    try {
      const msg = await aegisBridge.toggleStartupApp(id, enabled);
      setFeedback({ kind: "ok", message: msg });
      setStartupServices(await aegisBridge.getDetailsStartupServices(true));
    } catch (err) {
      setFeedback({ kind: "err", message: String(err) });
    }
  };

  const handleControlService = async (
    serviceName: string,
    action: "start" | "stop" | "restart",
  ) => {
    try {
      const msg = await aegisBridge.controlWindowsService(serviceName, action);
      setFeedback({ kind: "ok", message: msg });
      setStartupServices(await aegisBridge.getDetailsStartupServices(true));
    } catch (err) {
      setFeedback({ kind: "err", message: String(err) });
    }
  };

  return (
    <div className="flex flex-col gap-4 pb-6">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div>
          <h2 className="aegis-glass-heading flex items-center gap-2 text-lg font-semibold tracking-tight">
            <Activity className="h-4.5 w-4.5" />
            {t.titleBar.details}
          </h2>
          <p className="aegis-glass-label text-xs">{t.details.subtitle}</p>
        </div>

        <div className="flex items-center gap-2">
          {subTab !== "startup" && subTab !== "about" && (
            <button
              type="button"
              onClick={() => setLivePaused((p) => !p)}
              className="aegis-subtle-surface aegis-text-primary inline-flex items-center gap-1.5 rounded-full px-3 py-1.5 text-xs font-semibold transition hover:opacity-85"
            >
              {livePaused ? <Play className="h-3.5 w-3.5" /> : <Pause className="h-3.5 w-3.5" />}
              {livePaused ? t.details.resumeLive : t.details.pauseLive}
            </button>
          )}
          <button
            type="button"
            disabled={loading}
            onClick={() => void fetchActiveSubTab(true)}
            className="inline-flex items-center gap-1.5 rounded-full bg-[#141416] px-3.5 py-1.5 text-xs font-semibold text-white transition hover:bg-zinc-800 disabled:opacity-50"
          >
            <RefreshCw className={`h-3.5 w-3.5 ${loading ? "animate-spin" : ""}`} />
            {t.common.refresh}
          </button>
        </div>
      </div>

      {/* Sub-Tabs Navigation */}
      <nav
        className="aegis-card flex flex-wrap gap-1.5 rounded-[20px] p-1.5"
        aria-label={t.details.subTabsAria}
      >
        {subTabs.map((tab) => {
          const Icon = tab.icon;
          const active = subTab === tab.id;
          return (
            <button
              key={tab.id}
              type="button"
              onClick={() => {
                setSubTab(tab.id);
                onSubTabChange?.(tab.id);
              }}
              className={`inline-flex items-center gap-2 rounded-2xl px-3.5 py-2 text-xs font-semibold transition ${
                active
                  ? "bg-[#141416] text-white shadow-xs"
                  : "aegis-text-secondary hover:bg-zinc-500/10"
              }`}
            >
              <Icon className="h-3.5 w-3.5" />
              {tab.label}
            </button>
          );
        })}
      </nav>

      {feedback && (
        <div
          className={`flex items-center justify-between gap-3 rounded-2xl border px-4 py-2.5 text-xs font-medium ${
            feedback.kind === "err"
              ? "border-rose-500/35 bg-rose-500/12 text-rose-600"
              : "border-emerald-500/30 bg-emerald-500/12 text-emerald-700"
          }`}
        >
          <span>{feedback.message}</span>
          <button
            type="button"
            onClick={() => setFeedback(null)}
            className="rounded-full p-1 hover:bg-black/5"
          >
            <X className="h-3.5 w-3.5" />
          </button>
        </div>
      )}

      {subTab === "performance" && (
        <PerformanceSubTab
          data={performance}
          platform={platform}
          onAnalyzeWithAI={onAnalyzeWithAI}
        />
      )}
      {subTab === "processes" && (
        <ProcessesSubTab
          data={processes}
          platform={platform}
          groupedData={groupedProcesses}
          onOpenLocation={(pid) => void handleOpenLocation(pid)}
          onTerminateProcess={(pid, name) => void handleTerminateProcess(pid, name)}
          onTerminateGroup={(procName, pids) => void handleTerminateGroup(procName, pids)}
          onRestartProcess={(pid, name) => void handleRestartProcess(pid, name)}
        />
      )}
      {subTab === "network" && (
        <NetworkSubTab
          data={network}
          platform={platform}
          onRestartAsAdmin={restartAsAdmin}
          onAnalyzeWithAI={onAnalyzeWithAI}
        />
      )}
      {subTab === "startup" && (
        <StartupServicesSubTab
          data={startupServices}
          platform={platform}
          onToggleStartup={(id, enabled) => void handleToggleStartup(id, enabled)}
          onControlService={(svc, act) => void handleControlService(svc, act)}
          onRestartAsAdmin={restartAsAdmin}
          onAnalyzeWithAI={onAnalyzeWithAI}
        />
      )}
      {subTab === "thermal" && (
        <ThermalSubTab
          data={thermal}
          platform={platform}
          onRestartAsAdmin={restartAsAdmin}
          onAnalyzeWithAI={onAnalyzeWithAI}
        />
      )}
      {subTab === "about" && (
        <AboutComputerSubTab
          profile={hardwareProfile}
          platform={platform}
          refreshing={loading}
          onRefresh={() => void fetchActiveSubTab(true)}
          onRestartAsAdmin={restartAsAdmin}
          onAskAiAboutPc={(prompt) => onAskAiAboutPc?.(prompt)}
        />
      )}
    </div>
  );
}
