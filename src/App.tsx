import { lazy, Suspense, useEffect, useState } from "react";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { X } from "lucide-react";
import { AgentActivityPill } from "./components/AgentActivityPill";
import { CommandPalette } from "./components/CommandPalette";
import { AdminActionNoticeToast } from "./components/fleet/AdminActionNoticeToast";
import { HealthDashboard } from "./components/HealthDashboard";
import { OnboardingConsentModal } from "./components/OnboardingConsentModal";
import { Sidebar } from "./components/Sidebar";
import { TitleBar } from "./components/TitleBar";
import { UpdateBanner } from "./components/UpdateBanner";
import { UpdateModal } from "./components/UpdateModal";

const ActionPlanConsole = lazy(() =>
  import("./components/ActionPlanConsole").then((m) => ({ default: m.ActionPlanConsole })),
);
const DetailsView = lazy(() =>
  import("./components/DetailsView").then((m) => ({ default: m.DetailsView })),
);
const ExecutionTrace = lazy(() =>
  import("./components/ExecutionTrace").then((m) => ({ default: m.ExecutionTrace })),
);
const FleetView = lazy(() =>
  import("./components/FleetView").then((m) => ({ default: m.FleetView })),
);
const MaintenanceView = lazy(() =>
  import("./components/MaintenanceView").then((m) => ({ default: m.MaintenanceView })),
);
const RemoteMonitorView = lazy(() =>
  import("./components/RemoteMonitorView").then((m) => ({ default: m.RemoteMonitorView })),
);
const RollbackHistory = lazy(() =>
  import("./components/RollbackHistory").then((m) => ({ default: m.RollbackHistory })),
);
const SettingsView = lazy(() =>
  import("./components/SettingsView").then((m) => ({ default: m.SettingsView })),
);
import { aegisBridge } from "./services/aegisBridge";
import type {
  ActiveView,
  AegisStoreSnapshot,
  AppPreferences,
  AppUpdateCheckResult,
  AutoStartStatus,
  DetailsSubTab,
  DiagnosticTriggerContext,
  FleetAdminNotice,
  FleetNodeAlert,
  FleetStatusSnapshot,
  MaintenanceSubTab,
  PillConfig,
  ProactiveAlertPayload,
  RemoteActionLog,
  RemoteMonitorStatus,
  RollbackSession,
  SimulationScenarioId,
} from "./types/agent";
import "./App.css";

const KEY_TOS_ACCEPTED = "aegis_tos_accepted_v1";
const KEY_PENDING_ADMIN_AUTOSTART = "pending_enable_admin_autostart";

const INITIAL_AUTOSTART_STATUS: AutoStartStatus = {
  enabled: false,
  runAsAdmin: false,
  startMinimized: true,
  exePath: "",
  needsAdminToConfigure: true,
  taskMatchesCurrentExe: true,
  visibleInTaskManager: false,
};

const INITIAL_REMOTE_STATUS: RemoteMonitorStatus = {
  running: false,
  port: 19420,
  pin: "000000",
  token: "",
  localUrl: null,
  localUrlWithToken: null,
  tailscaleUrl: null,
  publicUrl: null,
  publicUrlWithToken: null,
  tunnelState: "OFF",
  cloudflaredInstalled: false,
  connectedClients: 0,
  remoteControlEnabled: true,
  recentActions: [],
};

const INITIAL_FLEET_STATUS: FleetStatusSnapshot = {
  role: "standalone",
  serverRunning: false,
  serverId: null,
  serverName: null,
  serverIp: null,
  serverPort: 19430,
  joinCode: null,
  autoRotateJoinCode: true,
  previewMode: false,
  watchlist: [],
  nodes: [],
  pendingRequests: [],
  blockedClients: [],
  commandLogs: [],
  clientConnected: false,
  clientWaitingApproval: false,
  clientServerName: null,
  clientServerUrl: null,
  clientDisplayName: null,
  clientLastHeartbeatAt: null,
  clientError: null,
  clientAdminNotices: [],
  localHardware: null,
};

function App() {
  const [snapshot, setSnapshot] = useState<AegisStoreSnapshot>(() => aegisBridge.getSnapshot());
  const [activeView, setActiveView] = useState<ActiveView>("health");
  const [detailsSubTab, setDetailsSubTab] = useState<DetailsSubTab>("performance");
  const [maintenanceSubTab, setMaintenanceSubTab] = useState<MaintenanceSubTab>("cleaner");
  const [dbRollbackSessions, setDbRollbackSessions] = useState<RollbackSession[]>([]);
  const [remoteStatus, setRemoteStatus] = useState<RemoteMonitorStatus>(INITIAL_REMOTE_STATUS);
  const [fleetStatus, setFleetStatus] = useState<FleetStatusSnapshot>(INITIAL_FLEET_STATUS);
  const [adminNotice, setAdminNotice] = useState<FleetAdminNotice | null>(null);
  const [autostartStatus, setAutostartStatus] =
    useState<AutoStartStatus>(INITIAL_AUTOSTART_STATUS);
  const [onboardingOpen, setOnboardingOpen] = useState<boolean>(false);
  const [tosViewOnlyOpen, setTosViewOnlyOpen] = useState<boolean>(false);
  const [standardFallbackActive, setStandardFallbackActive] = useState<boolean>(false);
  const [appPrefs, setAppPrefs] = useState<AppPreferences | null>(null);
  const [autoCheckUpdates, setAutoCheckUpdates] = useState<boolean>(true);
  const [bannerUpdate, setBannerUpdate] = useState<AppUpdateCheckResult | null>(null);
  const [updateModalOpen, setUpdateModalOpen] = useState<boolean>(false);
  const [settingsUpdateSeed, setSettingsUpdateSeed] = useState<AppUpdateCheckResult | null>(null);
  const [pillOpen, setPillOpen] = useState<boolean>(false);
  const [pillConfig, setPillConfig] = useState<PillConfig>(() =>
    aegisBridge.getStoredPillConfig(),
  );
  const [traceDrawerOpen, setTraceDrawerOpen] = useState<boolean>(false);
  const [commandPaletteOpen, setCommandPaletteOpen] = useState<boolean>(false);
  const [isMaximized, setIsMaximized] = useState<boolean>(false);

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

    void aegisBridge
      .getRemoteMonitorStatus()
      .then((st) => setRemoteStatus(st))
      .catch(() => {});

    void aegisBridge
      .getFleetStatus()
      .then((st) => setFleetStatus(st))
      .catch(() => {});

    void aegisBridge.getPillStatus().then(setPillOpen);
    void aegisBridge.getAutostartStatus().then(setAutostartStatus).catch(() => {});
    void aegisBridge.getStandardFallbackStatus().then(setStandardFallbackActive);

    // Sync stored pill config into Rust backend on startup
    if (typeof window !== "undefined" && "__TAURI_INTERNALS__" in window) {
      void aegisBridge.updatePillConfig(aegisBridge.getStoredPillConfig()).catch(() => {});
    }

    const pillUnlisteners: UnlistenFn[] = [];
    if (typeof window !== "undefined" && "__TAURI_INTERNALS__" in window) {
      const appWin = getCurrentWindow();
      void appWin
        .isMaximized()
        .then(setIsMaximized)
        .catch(() => {});
      void appWin
        .onResized(() => {
          void appWin
            .isMaximized()
            .then(setIsMaximized)
            .catch(() => {});
        })
        .then((fn) => pillUnlisteners.push(fn))
        .catch(() => {});

      void (async () => {
        pillUnlisteners.push(
          await listen<boolean>("aegis://pill-state-changed", (ev) => {
            setPillOpen(Boolean(ev.payload));
          }),
        );
        pillUnlisteners.push(
          await listen<PillConfig>("aegis://pill-config-changed", (ev) => {
            if (ev.payload) {
              setPillConfig(ev.payload);
              window.localStorage.setItem("aegis.pill.v1", JSON.stringify(ev.payload));
            }
          }),
        );
        pillUnlisteners.push(
          await listen("aegis://remote-trigger-audit", () => {
            setTraceDrawerOpen(true);
            setActiveView("plan");
            void aegisBridge.runDeepAudit();
          }),
        );
        pillUnlisteners.push(
          await listen<RemoteActionLog>("aegis://remote-action-log", (ev) => {
            if (!ev.payload) return;
            setRemoteStatus((prev) => ({
              ...prev,
              recentActions: [ev.payload, ...prev.recentActions].slice(0, 20),
            }));
          }),
        );
        pillUnlisteners.push(
          await listen<ProactiveAlertPayload>("aegis://proactive-alert", (ev) => {
            if (!ev.payload) return;
            aegisBridge.reportBanner(`${ev.payload.title}: ${ev.payload.message}`);
          }),
        );
        pillUnlisteners.push(
          await listen<FleetNodeAlert>("aegis://fleet-node-alert", (ev) => {
            if (!ev.payload) return;
            aegisBridge.reportBanner(`${ev.payload.title}: ${ev.payload.message}`);
            void aegisBridge
              .getFleetStatus()
              .then((st) => setFleetStatus(st))
              .catch(() => {});
          }),
        );
        pillUnlisteners.push(
          await listen<FleetAdminNotice>("aegis://fleet-admin-notice", (ev) => {
            if (!ev.payload) return;
            setAdminNotice(ev.payload);
            setFleetStatus((prev) => ({
              ...prev,
              clientAdminNotices: [ev.payload, ...prev.clientAdminNotices].slice(0, 30),
            }));
          }),
        );
        pillUnlisteners.push(
          await listen<{ tab: string; subTab?: string | null }>(
            "aegis://navigate-tab",
            (ev) => {
              const { tab, subTab } = ev.payload;
              if (tab === "deep-audit") {
                setTraceDrawerOpen(true);
                setActiveView("plan");
                void aegisBridge.runDeepAudit();
              } else if (tab === "details") {
                if (
                  subTab === "performance" ||
                  subTab === "processes" ||
                  subTab === "network" ||
                  subTab === "startup" ||
                  subTab === "thermal"
                ) {
                  setDetailsSubTab(subTab);
                }
                setActiveView("details");
              } else if (tab === "maintenance") {
                if (
                  subTab === "cleaner" ||
                  subTab === "crashes" ||
                  subTab === "drivers" ||
                  subTab === "updates"
                ) {
                  setMaintenanceSubTab(subTab);
                }
                setActiveView("maintenance");
              } else if (
                tab === "health" ||
                tab === "fleet" ||
                tab === "plan" ||
                tab === "trace" ||
                tab === "rollback" ||
                tab === "remote" ||
                tab === "settings"
              ) {
                setActiveView(tab);
              }
            },
          ),
        );
      })();
    }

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
      pillUnlisteners.forEach((fn) => fn());
    };
  }, []);

  // Cross-privilege First-Run TOS & Consent Gate + pending Admin Auto-Start handover
  useEffect(() => {
    if (!snapshot.isTauriRuntime) return;
    let cancelled = false;
    void aegisBridge
      .getAppPreferences()
      .then((prefs) => {
        if (cancelled) return;
        setAppPrefs(prefs);
        setAutoCheckUpdates(prefs.autoCheckUpdates ?? true);
        if (prefs.tosAccepted) {
          window.localStorage.setItem(KEY_TOS_ACCEPTED, "true");
        } else if (window.localStorage.getItem(KEY_TOS_ACCEPTED) !== "true") {
          setOnboardingOpen(true);
        }
      })
      .catch(() => {
        if (!cancelled && window.localStorage.getItem(KEY_TOS_ACCEPTED) !== "true") {
          setOnboardingOpen(true);
        }
      });

    if (snapshot.privilege.isAdmin) {
      if (window.localStorage.getItem(KEY_PENDING_ADMIN_AUTOSTART) === "true") {
        window.localStorage.removeItem(KEY_PENDING_ADMIN_AUTOSTART);
        void aegisBridge
          .setAutostart(true, true, true)
          .then(setAutostartStatus)
          .catch((err) => console.error("[App] pending admin autostart failed:", err));
      }
    }

    return () => {
      cancelled = true;
    };
  }, [snapshot.isTauriRuntime, snapshot.privilege.isAdmin]);

  // One-shot silent background update check 8s after launch (zero retry if offline)
  useEffect(() => {
    if (!snapshot.isTauriRuntime || !autoCheckUpdates) return;
    let cancelled = false;
    const timer = window.setTimeout(() => {
      void aegisBridge
        .checkAndPrepareUpdate()
        .then((res) => {
          const skipped = window.localStorage.getItem("aegis_skipped_update_version");
          if (
            !cancelled &&
            res.updateAvailable &&
            res.latestVersion &&
            res.latestVersion !== skipped
          ) {
            setBannerUpdate(res);
            setSettingsUpdateSeed(res);
          }
        })
        .catch(() => {});
    }, 8000);
    return () => {
      cancelled = true;
      window.clearTimeout(timer);
    };
  }, [snapshot.isTauriRuntime, autoCheckUpdates]);

  const handleToggleAutoCheckUpdates = (enabled: boolean) => {
    setAutoCheckUpdates(enabled);
    const base: AppPreferences = appPrefs ?? {
      tosAccepted: true,
      tosVersion: "1.0",
      defaultAdmin: snapshot.privilege.isAdmin,
      autoStartRequested: autostartStatus.enabled,
      startMinimized: autostartStatus.startMinimized,
    };
    const next: AppPreferences = { ...base, autoCheckUpdates: enabled };
    setAppPrefs(next);
    void aegisBridge.saveAppPreferences(next).catch(() => {});
  };

  // Lightweight status poll with in-flight guard ONLY while Remote Monitor is active or user is viewing Remote tab
  useEffect(() => {
    if (!remoteStatus.running && activeView !== "remote") return;
    let cancelled = false;
    let inFlight = false;
    const poll = () => {
      if (cancelled || inFlight) return;
      inFlight = true;
      void aegisBridge
        .getRemoteMonitorStatus()
        .then((st) => {
          if (!cancelled) setRemoteStatus(st);
        })
        .catch((err) => {
          console.error("[App] getRemoteMonitorStatus failed:", err);
        })
        .finally(() => {
          inFlight = false;
        });
    };
    const timer = window.setInterval(poll, 3000);
    return () => {
      cancelled = true;
      window.clearInterval(timer);
    };
  }, [activeView, remoteStatus.running]);

  // Zero-idle-overhead poll ONLY while Fleet role is active or user is viewing Fleet tab
  useEffect(() => {
    if (fleetStatus.role === "standalone" && activeView !== "fleet") return;
    let cancelled = false;
    let inFlight = false;
    const poll = () => {
      if (cancelled || inFlight) return;
      inFlight = true;
      void aegisBridge
        .getFleetStatus()
        .then((st) => {
          if (!cancelled) setFleetStatus(st);
        })
        .catch(() => {})
        .finally(() => {
          inFlight = false;
        });
    };
    const timer = window.setInterval(poll, 3000);
    return () => {
      cancelled = true;
      window.clearInterval(timer);
    };
  }, [activeView, fleetStatus.role]);

  const loadDbRollbacks = () => {
    if (!snapshot.isTauriRuntime) return;
    void aegisBridge
      .getDbRollbackSessions(60)
      .then((rows) => {
        setDbRollbackSessions(
          rows.map((r) => ({
            id: r.id,
            executedAt: r.createdAt,
            triggerTitle: r.triggerTitle,
            summaryBeforeAfter: r.summaryBeforeAfter,
            savedRamGb: Math.round((r.savedRamMb / 1024) * 100) / 100,
            savedDiskGb: Math.round((r.savedDiskMb / 1024) * 100) / 100,
            actionsCount: r.actionsCount,
            canRollback: r.canRollback,
            rolledBack: r.rolledBack,
            snapshotId: r.restorePointName || r.category.toUpperCase(),
          })),
        );
      })
      .catch(() => {});
  };

  useEffect(() => {
    if (activeView === "rollback" || activeView === "health") {
      loadDbRollbacks();
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [activeView, snapshot.isTauriRuntime]);

  const handleRollbackSession = (sessionId: string) => {
    if (snapshot.isTauriRuntime && !snapshot.simulationMode && sessionId.startsWith("sess-")) {
      void aegisBridge
        .executeDbRollbackSession(sessionId)
        .then((msg) => {
          aegisBridge.reportBanner(msg);
          loadDbRollbacks();
        })
        .catch((err) => {
          aegisBridge.reportBanner(err instanceof Error ? err.message : String(err));
        });
      return;
    }
    aegisBridge.rollbackSession(sessionId);
  };

  const handleCreateRestorePoint = async (description: string) => {
    const msg = await aegisBridge.createWindowsRestorePoint(description);
    loadDbRollbacks();
    return msg;
  };

  const effectiveRollbackHistory =
    snapshot.isTauriRuntime && !snapshot.simulationMode && dbRollbackSessions.length > 0
      ? dbRollbackSessions
      : snapshot.rollbackHistory;

  const handleOpenDetails = (subTab?: DetailsSubTab) => {
    if (subTab) setDetailsSubTab(subTab);
    setActiveView("details");
  };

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

  const handleChangeAutostart = (
    enabled: boolean,
    runAsAdmin: boolean,
    startMinimized: boolean,
  ) => {
    void aegisBridge
      .setAutostart(enabled, runAsAdmin, startMinimized)
      .then(setAutostartStatus)
      .catch((err) => {
        const msg = err instanceof Error ? err.message : String(err);
        aegisBridge.reportBanner(msg);
      });
  };

  const handleElevateAndEnableAdminAutostart = () => {
    window.localStorage.setItem(KEY_PENDING_ADMIN_AUTOSTART, "true");
    window.localStorage.setItem(KEY_TOS_ACCEPTED, "true");
    void aegisBridge.restartAsAdmin();
  };

  const handleAcceptOnboarding = async ({
    defaultAdmin,
    autoStart,
  }: {
    defaultAdmin: boolean;
    autoStart: boolean;
  }) => {
    window.localStorage.setItem(KEY_TOS_ACCEPTED, "true");
    setOnboardingOpen(false);
    try {
      await aegisBridge.saveAppPreferences({
        tosAccepted: true,
        tosVersion: "1.0",
        defaultAdmin,
        autoStartRequested: autoStart,
        startMinimized: true,
      });
    } catch (err) {
      console.error("[App] saveAppPreferences failed:", err);
    }

    if (defaultAdmin && !snapshot.privilege.isAdmin) {
      if (autoStart) {
        window.localStorage.setItem(KEY_PENDING_ADMIN_AUTOSTART, "true");
      }
      try {
        await aegisBridge.restartAsAdmin();
      } catch {
        // Fallback to Standard Mode gracefully
        setStandardFallbackActive(true);
        if (autoStart) {
          void aegisBridge.setAutostart(true, false, true).then(setAutostartStatus).catch(() => {});
        }
      }
      return;
    }

    if (autoStart) {
      void aegisBridge
        .setAutostart(true, snapshot.privilege.isAdmin, true)
        .then(setAutostartStatus)
        .catch(() => {});
    }
  };

  const handleTogglePill = (explicit?: boolean) => {
    void aegisBridge
      .toggleFloatingPill(explicit)
      .then((open) => setPillOpen(open))
      .catch(async () => {
        const actual = await aegisBridge.getPillStatus();
        setPillOpen(actual);
      });
  };

  const handleChangePillConfig = (next: PillConfig) => {
    setPillConfig(next);
    void aegisBridge.updatePillConfig(next).catch(() => {});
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

  // Windows 10 HWND is strictly 90° rectangular; rounding outer CSS exposes white WebView corners.
  const isWin11 = Boolean(
    snapshot.appearance.isWindows11 ?? snapshot.privilege.isWindows11 ?? snapshot.appearance.supportsNativeMica,
  );
  const shellRadiusClass = isWin11 && !isMaximized ? "rounded-[16px]" : "rounded-none";

  return (
    <div
      className={`aegis-shell flex h-screen w-screen flex-col overflow-hidden transition-colors duration-200 ${shellRadiusClass} ${
        isWin10MicaAmbient ? "aegis-shell-mica-win10" : ""
      }`}
    >
      <TitleBar
        activeView={activeView}
        agentState={snapshot.agentState}
        glassTheme={snapshot.appearance.glassTheme}
        simulationMode={snapshot.simulationMode}
        offlineMode={snapshot.offlineMode}
        remoteRunning={remoteStatus.running}
        remoteClients={remoteStatus.connectedClients}
        pillOpen={pillOpen}
        traceOpen={traceDrawerOpen}
        traceCount={snapshot.traceEvents.length}
        onOpenCommandPalette={() => setCommandPaletteOpen(true)}
        onOpenRemote={() => setActiveView("remote")}
        onTogglePill={() => handleTogglePill()}
        onToggleTheme={handleToggleGlassTheme}
        onToggleTraceDrawer={() => setTraceDrawerOpen((open) => !open)}
      />

      <UpdateBanner
        update={bannerUpdate}
        onDismiss={() => setBannerUpdate(null)}
        onUpdateNow={() => {
          setSettingsUpdateSeed(bannerUpdate);
          setUpdateModalOpen(true);
          setBannerUpdate(null);
        }}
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
          <Suspense
            fallback={
              <div className="aegis-card flex min-h-[240px] items-center justify-center rounded-[24px] p-8 text-xs aegis-text-muted">
                Loading...
              </div>
            }
          >
          {activeView === "health" && (
            <HealthDashboard
              agentState={snapshot.agentState}
              telemetry={snapshot.telemetry}
              hygiene={snapshot.hygiene}
              rollbackHistory={effectiveRollbackHistory}
              onRunDeepAudit={handleRunDeepAudit}
              onRunQuickScan={() => void aegisBridge.runQuickScan()}
              onTriggerScenario={handleTriggerScenario}
              onOpenRollback={() => setActiveView("rollback")}
              onOpenActionPlan={() => setActiveView("plan")}
              onOpenDetails={handleOpenDetails}
            />
          )}

          {activeView === "details" && (
            <DetailsView
              initialSubTab={detailsSubTab}
              onAnalyzeWithAI={handleAnalyzeFromDetails}
            />
          )}

          {activeView === "maintenance" && (
            <MaintenanceView
              initialSubTab={maintenanceSubTab}
              isAdmin={snapshot.privilege.isAdmin}
              onAnalyzeWithAI={handleAnalyzeFromDetails}
            />
          )}

          {activeView === "fleet" && (
            <FleetView status={fleetStatus} onStatusChange={setFleetStatus} />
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
              sessions={effectiveRollbackHistory}
              isAdmin={snapshot.privilege.isAdmin}
              onRollback={handleRollbackSession}
              onCreateRestorePoint={handleCreateRestorePoint}
            />
          )}

          {activeView === "remote" && (
            <RemoteMonitorView
              status={remoteStatus}
              onStatusChange={setRemoteStatus}
            />
          )}

          {activeView === "settings" && (
            <SettingsView
              appearance={snapshot.appearance}
              daemonSettings={snapshot.daemonSettings}
              privilege={snapshot.privilege}
              standardFallbackActive={standardFallbackActive}
              autostart={autostartStatus}
              pillOpen={pillOpen}
              pillConfig={pillConfig}
              simulationMode={snapshot.simulationMode}
              offlineMode={snapshot.offlineMode}
              autoCheckUpdates={autoCheckUpdates}
              initialUpdateResult={settingsUpdateSeed}
              onOpenUpdateModal={(res) => {
                setSettingsUpdateSeed(res);
                setUpdateModalOpen(true);
              }}
              onToggleAutoCheckUpdates={handleToggleAutoCheckUpdates}
              onChangeAppearance={(next) => void aegisBridge.setAppearance(next)}
              onChangeDaemonSettings={(next) => void aegisBridge.updateDaemonSettings(next)}
              onChangeAutostart={handleChangeAutostart}
              onElevateAndEnableAdminAutostart={handleElevateAndEnableAdminAutostart}
              onOpenTosModal={() => setTosViewOnlyOpen(true)}
              onTogglePill={(enabled) => handleTogglePill(enabled)}
              onChangePillConfig={handleChangePillConfig}
              onRestartAsAdmin={() => void aegisBridge.restartAsAdmin()}
              onToggleSimulation={(enabled) => aegisBridge.setSimulationMode(enabled)}
              onTriggerScenario={handleTriggerScenario}
              onToggleOffline={(offline) => aegisBridge.setOfflineMode(offline)}
            />
          )}
          </Suspense>
        </main>

        {traceDrawerOpen && activeView !== "trace" && (
          <Suspense fallback={null}>
            <ExecutionTrace
              events={snapshot.traceEvents}
              agentState={snapshot.agentState}
              variant="drawer"
              onClose={() => setTraceDrawerOpen(false)}
            />
          </Suspense>
        )}
      </div>

      <AgentActivityPill
        agentState={snapshot.agentState}
        latestTrace={snapshot.traceEvents[0]}
        onOpenActionPlan={() => setActiveView("plan")}
      />

      <OnboardingConsentModal
        open={onboardingOpen}
        onAccept={(opts) => void handleAcceptOnboarding(opts)}
      />

      <OnboardingConsentModal
        open={tosViewOnlyOpen}
        viewOnly
        onClose={() => setTosViewOnlyOpen(false)}
      />

      <AdminActionNoticeToast
        notice={adminNotice}
        onDismiss={() => setAdminNotice(null)}
        onOpenFleet={() => setActiveView("fleet")}
      />

      <UpdateModal
        open={updateModalOpen}
        update={settingsUpdateSeed}
        preferAdminRestart={snapshot.privilege.isAdmin || (appPrefs?.defaultAdmin ?? true)}
        onClose={() => setUpdateModalOpen(false)}
        onSkipVersion={(ver) => {
          window.localStorage.setItem("aegis_skipped_update_version", ver);
          setUpdateModalOpen(false);
          setBannerUpdate(null);
        }}
      />

      <CommandPalette
        open={commandPaletteOpen}
        glassTheme={snapshot.appearance.glassTheme}
        onClose={() => setCommandPaletteOpen(false)}
        onNavigate={setActiveView}
        onOpenDetailsSubTab={handleOpenDetails}
        onRunFocusBoost={() => void aegisBridge.runSafeRamTrim()}
        onTogglePill={() => handleTogglePill()}
        onRunDeepAudit={handleRunDeepAudit}
        onTriggerScenario={handleTriggerScenario}
        onToggleTheme={handleToggleGlassTheme}
        onChangeMaterial={(material) => void aegisBridge.setAppearance({ material })}
      />
    </div>
  );
}

export default App;
