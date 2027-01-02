import { useCallback, useEffect, useState } from "react";
import {
  AlertTriangle,
  ArrowDown,
  ArrowUp,
  ArrowUpRight,
  Cpu,
  FlaskConical,
  Gauge,
  HardDrive,
  Lock,
  Plus,
  Sparkles,
  Wrench,
  X,
  Zap,
} from "lucide-react";
import { usePerformanceQuality } from "../hooks/usePerformanceQuality";
import { useUiVisible } from "../hooks/useUiVisible";
import { useI18n } from "../i18n/I18nContext";
import { detailPollMs } from "../utils/performancePrefs";
import { aegisBridge } from "../services/aegisBridge";
import type {
  AgentState,
  AppNetworkLeaderboard,
  DetailsSubTab,
  GroupedProcessesSnapshot,
  HygieneBreakdown,
  RollbackSession,
  SimulationScenarioId,
  SystemTelemetry,
} from "../types/agent";
import { HygieneRingsChart } from "./charts/HygieneRingsChart";
import { MiniProgressRing } from "./charts/MiniProgressRing";
import { TelemetrySplineChart } from "./charts/TelemetrySplineChart";
import { ProcessInspectorPopover } from "./ProcessInspectorPopover";

interface HealthDashboardProps {
  agentState: AgentState;
  telemetry: SystemTelemetry;
  hygiene: HygieneBreakdown;
  rollbackHistory: RollbackSession[];
  onRunDeepAudit: () => void;
  onRunQuickScan: () => void;
  onTriggerScenario: (scenarioId: SimulationScenarioId) => void;
  onOpenRollback: () => void;
  onOpenActionPlan: () => void;
  onOpenDetails: (subTab?: DetailsSubTab) => void;
}

const SIMULATION_SCENARIOS: Array<{
  id: SimulationScenarioId;
  title: string;
  description: string;
}> = [
  {
    id: "app_crash_0xc0000005",
    title: "App Crash 0xc0000005",
    description: "Simulates Figma crash, 1.8 GB corrupted shader cache, and app update.",
  },
  {
    id: "ram_bottleneck_bloat",
    title: "RAM Bottleneck & Startup Bloat",
    description: "Simulates 89% memory load, heavy startup apps, and 3.4 GB temp files.",
  },
  {
    id: "outdated_driver_winget",
    title: "Outdated App & Network Anomaly",
    description: "Simulates repeated DNS timeouts and system runtime package repair.",
  },
];

export function HealthDashboard({
  agentState,
  telemetry,
  hygiene,
  rollbackHistory,
  onRunDeepAudit,
  onRunQuickScan,
  onTriggerScenario,
  onOpenRollback,
  onOpenActionPlan,
  onOpenDetails,
}: HealthDashboardProps) {
  const { t } = useI18n();
  const uiVisible = useUiVisible();
  const quality = usePerformanceQuality();
  const [simModalOpen, setSimModalOpen] = useState(false);

  const quickActions: Array<{
    title: string;
    subtitle: string;
    scenarioId: SimulationScenarioId;
    icon: typeof Gauge;
  }> = [
    {
      title: t.dashboard.symSlowTitle,
      subtitle: t.dashboard.symSlowSub,
      scenarioId: "ram_bottleneck_bloat",
      icon: Gauge,
    },
    {
      title: t.dashboard.symCrashTitle,
      subtitle: t.dashboard.symCrashSub,
      scenarioId: "app_crash_0xc0000005",
      icon: AlertTriangle,
    },
    {
      title: t.dashboard.symDriverTitle,
      subtitle: t.dashboard.symDriverSub,
      scenarioId: "outdated_driver_winget",
      icon: Wrench,
    },
  ];
  const [inspectorMetric, setInspectorMetric] = useState<"cpu" | "ram" | null>(null);
  const [hotspotTab, setHotspotTab] = useState<"heavy" | "network">("heavy");
  const [groupedApps, setGroupedApps] = useState<GroupedProcessesSnapshot | null>(null);
  const [netBoard, setNetBoard] = useState<AppNetworkLeaderboard | null>(null);
  const [trimBusy, setTrimBusy] = useState(false);
  const [trimToast, setTrimToast] = useState<string | null>(null);

  const loadHotspots = useCallback(async () => {
    try {
      if (hotspotTab === "heavy") {
        setGroupedApps(await aegisBridge.getGroupedHeavyProcesses());
      } else {
        setNetBoard(await aegisBridge.getAppNetworkLeaderboard());
      }
    } catch {
      // Fail gracefully without cluttering overview
    }
  }, [hotspotTab]);

  useEffect(() => {
    let cancelled = false;
    let inFlight = false;
    const run = async () => {
      if (cancelled || inFlight || !uiVisible || document.visibilityState === "hidden") return;
      inFlight = true;
      try {
        await loadHotspots();
      } finally {
        inFlight = false;
      }
    };
    void run();
    if (!uiVisible) {
      return () => {
        cancelled = true;
      };
    }
    const timer = window.setInterval(() => {
      void run();
    }, detailPollMs("processes", quality.telemetrySpeed));
    return () => {
      cancelled = true;
      window.clearInterval(timer);
    };
  }, [loadHotspots, quality.telemetrySpeed, uiVisible]);

  const handleFocusBoost = async () => {
    setTrimBusy(true);
    try {
      const res = await aegisBridge.runSafeRamTrim();
      const label =
        res.freedMb >= 10
          ? `+${Math.round(res.freedMb)} ${t.pill.freedSuffix} (${res.trimmedProcesses})`
          : `${t.pill.ramOptimal} (${res.trimmedProcesses})`;
      setTrimToast(label);
      setGroupedApps(await aegisBridge.getGroupedHeavyProcesses());
      window.setTimeout(() => setTrimToast(null), 3800);
    } catch (err) {
      setTrimToast(err instanceof Error ? err.message : t.pill.boostFailed);
      window.setTimeout(() => setTrimToast(null), 3800);
    } finally {
      setTrimBusy(false);
    }
  };

  const metricBarColor = (pct: number) =>
    pct >= 85 ? "bg-rose-400" : pct >= 68 ? "bg-amber-400" : "bg-emerald-400";

  const diskUsedPct = Math.max(0, Math.min(100, 100 - telemetry.diskFreePercent));
  const topFourHeavy = groupedApps?.apps.slice(0, 4) ?? [];
  const maxHeavyRam = Math.max(1, topFourHeavy[0]?.totalRamMb ?? 1);
  const topFourNet = netBoard?.apps.slice(0, 4) ?? [];
  const maxNetBps = Math.max(1, topFourNet[0]?.totalBps ?? 1);

  const isBusy =
    agentState === "TRIGGERED" ||
    agentState === "DIAGNOSING" ||
    agentState === "PLANNING" ||
    agentState === "SNAPSHOTTING" ||
    agentState === "EXECUTING" ||
    agentState === "VERIFYING";

  const healthMessage =
    telemetry.healthScore >= 85
      ? t.dashboard.statusStable
      : telemetry.healthScore >= 65
        ? t.dashboard.statusPressure
        : t.dashboard.statusAnomaly;

  const recentThree = rollbackHistory.slice(0, 3);
  const recentGridClass =
    recentThree.length <= 2
      ? "grid grid-cols-1 gap-3.5 md:grid-cols-2"
      : "grid grid-cols-1 gap-3.5 @3xl:grid-cols-2 @6xl:grid-cols-3";

  return (
    <div className="flex flex-col gap-5 pb-6">
      {agentState === "AWAITING_HUMAN_APPROVAL" && (
        <div className="flex flex-wrap items-center justify-between gap-3 rounded-[20px] border border-amber-500/35 bg-amber-500/14 px-4 py-2.5">
          <div className="flex items-center gap-2.5 text-xs font-medium text-amber-700">
            <Sparkles className="h-4 w-4 shrink-0" />
            <span>{t.plan.hitlGateSub}</span>
          </div>
          <button
            type="button"
            onClick={onOpenActionPlan}
            className="inline-flex items-center gap-1 rounded-full bg-[#141416] px-3 py-1 text-xs font-semibold text-white transition hover:bg-zinc-800"
          >
            {t.pill.reviewPlan}
            <ArrowUpRight className="h-3.5 w-3.5" />
          </button>
        </div>
      )}

      {/* Level 1 + Level 2 Bento Row */}
      <div className="grid grid-cols-1 items-stretch gap-4 @3xl:grid-cols-2 @6xl:grid-cols-12">
        {/* Level 1: Primary Focal Point Obsidian Card */}
        <section className="aegis-obsidian @container flex flex-col justify-between rounded-[24px] p-5 @3xl:col-span-2 @6xl:col-span-5">
          <div className="flex items-start justify-between gap-3">
            <div>
              <p className="text-[11px] font-medium tracking-wider text-zinc-400 uppercase">
                PC Health Score
              </p>
              <div className="mt-2 flex items-baseline gap-2">
                <span className="text-[56px] leading-none font-light tracking-tight text-white tabular-nums">
                  {telemetry.healthScore}
                </span>
                <span className="text-xs font-medium text-zinc-400">/ 100</span>
              </div>
            </div>

            <button
              type="button"
              disabled={isBusy}
              onClick={onRunDeepAudit}
              className="inline-flex shrink-0 items-center gap-1.5 rounded-full bg-white px-3.5 py-1.5 text-xs font-semibold text-[#141416] shadow-sm transition hover:bg-zinc-200 disabled:cursor-not-allowed disabled:opacity-50"
            >
              <Plus className="h-3.5 w-3.5" />
              Run Deep Audit
            </button>
          </div>

          <p className="my-4 text-xs leading-relaxed text-zinc-300">{healthMessage}</p>

          <div className="grid grid-cols-1 gap-2.5 @sm:grid-cols-3">
            <button
              type="button"
              onClick={() => setInspectorMetric("cpu")}
              title={t.dashboard.cpuClickHint}
              className="aegis-obsidian-pill group min-w-0 rounded-2xl px-3 py-2.5 text-left transition hover:-translate-y-0.5"
            >
              <div className="aegis-obsidian-pill-muted flex items-center gap-1 text-[10px] font-semibold">
                <Cpu className="h-3 w-3 shrink-0" />
                CPU
              </div>
              <p className="mt-1 text-base font-semibold tabular-nums xl:text-lg">
                {telemetry.cpuPercent}%
              </p>
              <span className="aegis-obsidian-pill-muted block truncate text-[11px]">
                {t.dashboard.viewProcesses}
              </span>
              <div className="aegis-obsidian-track mt-2 h-[3px] w-full overflow-hidden rounded-full">
                <div
                  className={`h-full rounded-full transition-all duration-300 ${metricBarColor(telemetry.cpuPercent)}`}
                  style={{ width: `${Math.max(4, Math.min(100, telemetry.cpuPercent))}%` }}
                />
              </div>
            </button>

            <button
              type="button"
              onClick={() => setInspectorMetric("ram")}
              title={t.dashboard.ramClickHint}
              className="aegis-obsidian-pill group min-w-0 rounded-2xl px-3 py-2.5 text-left transition hover:-translate-y-0.5"
            >
              <div className="aegis-obsidian-pill-muted flex items-center gap-1 text-[10px] font-semibold">
                <Gauge className="h-3 w-3 shrink-0" />
                RAM
              </div>
              <p className="mt-1 text-base font-semibold tabular-nums xl:text-lg">
                {telemetry.ramPercent}%
              </p>
              <span className="aegis-obsidian-pill-muted block truncate text-[11px] tabular-nums">
                {telemetry.ramUsedGb}/{telemetry.ramTotalGb}G
              </span>
              <div className="aegis-obsidian-track mt-2 h-[3px] w-full overflow-hidden rounded-full">
                <div
                  className={`h-full rounded-full transition-all duration-300 ${metricBarColor(telemetry.ramPercent)}`}
                  style={{ width: `${Math.max(4, Math.min(100, telemetry.ramPercent))}%` }}
                />
              </div>
            </button>

            <div className="aegis-obsidian-pill min-w-0 rounded-2xl px-3 py-2.5">
              <div className="aegis-obsidian-pill-muted flex items-center gap-1 text-[10px] font-semibold">
                <HardDrive className="h-3 w-3 shrink-0" />
                Disk C:
              </div>
              <p className="mt-1 text-base font-semibold tabular-nums xl:text-lg">
                {telemetry.diskFreeGb}G
              </p>
              <span className="aegis-obsidian-pill-muted block truncate text-[11px] tabular-nums">
                {telemetry.diskFreePercent}% {t.dashboard.freeLabel}
              </span>
              <div className="aegis-obsidian-track mt-2 h-[3px] w-full overflow-hidden rounded-full">
                <div
                  className={`h-full rounded-full transition-all duration-300 ${metricBarColor(diskUsedPct)}`}
                  style={{ width: `${Math.max(4, Math.min(100, diskUsedPct))}%` }}
                />
              </div>
            </div>
          </div>
        </section>

        {/* Level 2: Live Telemetry Adaptive Spline */}
        <section className="aegis-card flex flex-col justify-between rounded-[24px] p-5 @3xl:col-span-1 @6xl:col-span-4">
          <div className="mb-2 flex items-center justify-between gap-2">
            <h2 className="aegis-text-primary text-sm font-semibold">{t.dashboard.liveTelemetry}</h2>
            <span className="aegis-text-muted text-[11px] font-medium">
              {telemetry.isRealTelemetry ? t.dashboard.windowsLive : t.dashboard.simulationBadge}
            </span>
          </div>
          <TelemetrySplineChart points={telemetry.history.slice(-quality.maxChartPoints)} />
        </section>

        {/* Level 2: System Hygiene Radial Rings (@container anti-clipping) */}
        <section className="aegis-card @container flex flex-col justify-between rounded-[24px] p-5 @3xl:col-span-1 @6xl:col-span-3">
          <div className="mb-3 flex items-center justify-between gap-2">
            <h2 className="aegis-text-primary truncate text-sm font-semibold">{t.dashboard.systemHygiene}</h2>
            <button
              type="button"
              onClick={onRunQuickScan}
              className="shrink-0 rounded-full bg-[#141416] px-3 py-1 text-[11px] font-semibold text-white transition hover:bg-zinc-800"
            >
              Scan
            </button>
          </div>
          <HygieneRingsChart
            startupScore={hygiene.startupScore}
            cacheScore={hygiene.cacheScore}
            healthScore={hygiene.healthScore}
          />
        </section>
      </div>

      {/* Dual-Tab Hotspot Card */}
      <section className="aegis-card flex flex-col gap-3.5 rounded-[24px] p-5">
        <div className="flex flex-wrap items-center justify-between gap-3">
          <div className="aegis-subtle-surface inline-flex rounded-full p-1 text-xs font-semibold">
            <button
              type="button"
              onClick={() => setHotspotTab("heavy")}
              className={`rounded-full px-3.5 py-1 transition ${
                hotspotTab === "heavy"
                  ? "bg-[#141416] text-white shadow-xs"
                  : "aegis-text-secondary"
              }`}
            >
              {t.dashboard.tabHeavy}
            </button>
            <button
              type="button"
              onClick={() => setHotspotTab("network")}
              className={`rounded-full px-3.5 py-1 transition ${
                hotspotTab === "network"
                  ? "bg-[#141416] text-white shadow-xs"
                  : "aegis-text-secondary"
              }`}
            >
              {t.dashboard.tabNetwork}
            </button>
          </div>

          <div className="flex flex-wrap items-center gap-2">
            {trimToast && (
              <span className="rounded-full border border-emerald-500/30 bg-emerald-500/15 px-3 py-1 text-[11px] font-semibold text-emerald-600">
                {trimToast}
              </span>
            )}

            {hotspotTab === "heavy" && (
              <button
                type="button"
                disabled={trimBusy}
                onClick={() => void handleFocusBoost()}
                className="inline-flex items-center gap-1.5 rounded-full bg-[#141416] px-3.5 py-1.5 text-[11px] font-semibold text-white transition hover:bg-zinc-800 disabled:opacity-50"
              >
                <Zap className="h-3.5 w-3.5 text-amber-400" />
                {trimBusy ? t.pill.trimming : t.dashboard.focusBoost}
              </button>
            )}

            <button
              type="button"
              onClick={() =>
                onOpenDetails(hotspotTab === "heavy" ? "processes" : "network")
              }
              className="aegis-text-secondary inline-flex items-center gap-1 text-xs font-semibold hover:underline"
            >
              {t.dashboard.viewAll}
              <ArrowUpRight className="h-3.5 w-3.5" />
            </button>
          </div>
        </div>

        {hotspotTab === "heavy" ? (
          <div className="grid grid-cols-1 gap-2.5 @3xl:grid-cols-2">
            {topFourHeavy.length === 0 ? (
              <p className="aegis-text-muted col-span-full py-4 text-center text-xs">
                {t.dashboard.scanningHeaviest}
              </p>
            ) : (
              topFourHeavy.map((app) => {
                const widthPct = Math.max(6, Math.min(100, (app.totalRamMb / maxHeavyRam) * 100));
                const barCls =
                  app.severity === "HEAVY"
                    ? "bg-rose-500"
                    : app.severity === "MODERATE"
                      ? "bg-amber-500"
                      : "bg-zinc-500";
                return (
                  <div
                    key={app.appKey}
                    className="aegis-subtle-surface flex flex-col gap-1.5 rounded-2xl px-3.5 py-2.5"
                  >
                    <div className="flex items-center justify-between gap-2 text-xs">
                      <div className="flex min-w-0 items-center gap-1.5">
                        <span className="aegis-text-primary truncate font-semibold">
                          {app.friendlyName}
                        </span>
                        {app.processCount > 1 && (
                          <span className="aegis-text-muted shrink-0 text-[10px] tabular-nums">
                            ({app.processCount})
                          </span>
                        )}
                        {app.isProtected && (
                          <Lock className="aegis-text-muted h-3 w-3 shrink-0" />
                        )}
                      </div>
                      <span className="aegis-text-primary shrink-0 font-bold tabular-nums">
                        {app.totalRamMb >= 1024
                          ? `${(app.totalRamMb / 1024).toFixed(1)} GB`
                          : `${Math.round(app.totalRamMb)} MB`}
                      </span>
                    </div>
                    <div className="h-1.5 w-full overflow-hidden rounded-full bg-zinc-500/15">
                      <div
                        className={`h-full rounded-full transition-all duration-300 ${barCls}`}
                        style={{ width: `${widthPct}%` }}
                      />
                    </div>
                    <div className="aegis-text-muted flex items-center justify-between text-[10px]">
                      <span className="truncate">{app.plainImpactLabel}</span>
                      <span className="shrink-0 tabular-nums">
                        CPU {app.totalCpuPercent.toFixed(1)}%
                      </span>
                    </div>
                  </div>
                );
              })
            )}
          </div>
        ) : (
          <div className="grid grid-cols-1 gap-2.5 @3xl:grid-cols-2">
            {topFourNet.length === 0 ? (
              <p className="aegis-text-muted col-span-full py-4 text-center text-xs">
                {t.pill.noTraffic}
              </p>
            ) : (
              topFourNet.map((app) => {
                const widthPct = Math.max(
                  6,
                  Math.min(100, (app.totalBps / maxNetBps) * 100),
                );
                return (
                  <div
                    key={app.appKey}
                    className="aegis-subtle-surface flex flex-col gap-1.5 rounded-2xl px-3.5 py-2.5"
                  >
                    <div className="flex items-center justify-between gap-2 text-xs">
                      <div className="flex min-w-0 items-center gap-1.5">
                        <span className="aegis-text-primary truncate font-semibold">
                          {app.friendlyName}
                        </span>
                        <span className="aegis-text-muted shrink-0 text-[10px]">
                          {app.categoryLabel}
                        </span>
                      </div>
                      <span className="aegis-text-primary inline-flex shrink-0 items-center gap-2 font-semibold tabular-nums">
                        <span className="inline-flex items-center gap-0.5 text-[11px]">
                          <ArrowDown className="h-3 w-3 text-emerald-500" />
                          {app.downloadMbps.toFixed(1)}
                        </span>
                        <span className="aegis-text-secondary inline-flex items-center gap-0.5 text-[11px]">
                          <ArrowUp className="h-3 w-3 text-sky-500" />
                          {app.uploadMbps.toFixed(1)}
                        </span>
                        <span className="aegis-text-muted text-[9px] font-normal">Mbps</span>
                      </span>
                    </div>
                    <div className="h-1.5 w-full overflow-hidden rounded-full bg-zinc-500/15">
                      <div
                        className="h-full rounded-full bg-sky-500 transition-all duration-300"
                        style={{ width: `${widthPct}%` }}
                      />
                    </div>
                    <div className="aegis-text-muted flex items-center justify-between text-[10px]">
                      <span className="truncate">{app.plainStatus}</span>
                      <span className="shrink-0 tabular-nums">
                        {app.sessionTotalMb.toFixed(1)} MB sesi
                      </span>
                    </div>
                  </div>
                );
              })
            )}
          </div>
        )}
      </section>

      {/* Level 3: Quick Actions */}
      <section className="space-y-3">
        <div className="flex items-center justify-between px-1">
          <h2 className="aegis-glass-label text-xs font-semibold tracking-wider uppercase">
            {t.dashboard.quickActionsTitle}
          </h2>
          <button
            type="button"
            disabled={isBusy}
            onClick={() => setSimModalOpen(true)}
            className="aegis-glass-label inline-flex items-center gap-1.5 text-xs font-medium transition hover:opacity-80 disabled:opacity-50"
          >
            <FlaskConical className="h-3.5 w-3.5" />
            {t.commandPalette.secSim}
          </button>
        </div>

        <div className="grid grid-cols-1 gap-3.5 @2xl:grid-cols-2 @5xl:grid-cols-3">
          {quickActions.map((action) => {
            const Icon = action.icon;
            return (
              <button
                key={action.scenarioId}
                type="button"
                disabled={isBusy}
                onClick={() => onTriggerScenario(action.scenarioId)}
                className="aegis-card group flex items-start gap-3.5 rounded-[22px] p-4 text-left transition-all duration-200 hover:-translate-y-0.5 disabled:cursor-not-allowed disabled:opacity-50"
              >
                <span className="aegis-subtle-surface aegis-text-primary flex h-10 w-10 shrink-0 items-center justify-center rounded-2xl transition group-hover:bg-[#141416] group-hover:text-white">
                  <Icon className="h-4.5 w-4.5" />
                </span>
                <div className="min-w-0">
                  <p className="aegis-text-primary text-sm font-semibold">{action.title}</p>
                  <p className="aegis-text-muted mt-1 text-xs leading-relaxed">
                    {action.subtitle}
                  </p>
                </div>
              </button>
            );
          })}
        </div>
      </section>

      {/* Level 3: Recent Sessions */}
      <section className="space-y-3">
        <div className="flex items-center justify-between px-1">
          <h2 className="aegis-glass-label text-xs font-semibold tracking-wider uppercase">
            {t.dashboard.recentSessions}
          </h2>
          <button
            type="button"
            onClick={onOpenRollback}
            className="aegis-glass-label inline-flex items-center gap-1 text-xs font-medium hover:underline"
          >
            {t.dashboard.viewAll}
            <ArrowUpRight className="h-3.5 w-3.5" />
          </button>
        </div>

        <div className={recentGridClass}>
          {recentThree.map((session) => {
            const impactPercent = session.rolledBack
              ? 35
              : Math.min(98, 68 + session.actionsCount * 10);
            return (
              <button
                key={session.id}
                type="button"
                onClick={onOpenRollback}
                className="aegis-obsidian flex items-center justify-between gap-3 rounded-[22px] px-4 py-3.5 text-left transition hover:opacity-95"
              >
                <div className="min-w-0">
                  <p className="text-[10px] font-medium text-zinc-400">{session.executedAt}</p>
                  <p className="mt-0.5 truncate text-xs font-semibold text-white">
                    {session.triggerTitle}
                  </p>
                  <p className="mt-0.5 truncate text-[11px] text-zinc-400">
                    {session.summaryBeforeAfter}
                  </p>
                </div>
                <MiniProgressRing
                  percent={impactPercent}
                  label={session.rolledBack ? "Undo" : `${session.actionsCount}x`}
                />
              </button>
            );
          })}
        </div>
      </section>

      <ProcessInspectorPopover
        open={inspectorMetric !== null}
        focusMetric={inspectorMetric ?? "ram"}
        onClose={() => setInspectorMetric(null)}
        onOpenDetailsProcesses={() => onOpenDetails("processes")}
      />

      {/* Judge Simulation Scenario Picker Modal */}
      {simModalOpen && (
        <div
          className="fixed inset-0 z-50 flex items-center justify-center bg-black/25 p-4 backdrop-blur-sm"
          onClick={() => setSimModalOpen(false)}
        >
          <div
            className="aegis-sticky-glass w-full max-w-lg rounded-[24px] p-6"
            onClick={(e) => e.stopPropagation()}
          >
            <div className="flex items-start justify-between gap-3">
              <div>
                <p className="aegis-text-muted text-[11px] font-semibold tracking-wider uppercase">
                  Judge Simulation Mode
                </p>
                <h3 className="aegis-text-primary mt-0.5 text-base font-bold">
                  {t.details.pickScenario}
                </h3>
              </div>
              <button
                type="button"
                onClick={() => setSimModalOpen(false)}
                className="aegis-subtle-surface aegis-text-secondary rounded-full p-1.5"
              >
                <X className="h-4 w-4" />
              </button>
            </div>

            <div className="mt-4 space-y-2.5">
              {SIMULATION_SCENARIOS.map((sc) => (
                <button
                  key={sc.id}
                  type="button"
                  onClick={() => {
                    setSimModalOpen(false);
                    onTriggerScenario(sc.id);
                  }}
                  className="aegis-subtle-surface w-full rounded-2xl p-3.5 text-left transition hover:border-zinc-500/40"
                >
                  <p className="aegis-text-primary text-xs font-bold">{sc.title}</p>
                  <p className="aegis-text-muted mt-1 text-[11px]">{sc.description}</p>
                </button>
              ))}
            </div>
          </div>
        </div>
      )}
    </div>
  );
}
