import { Component, useCallback, useEffect, useRef, useState, type ReactNode } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type {
  AppNetworkLeaderboard,
  FleetAdminNotice,
  FleetStatusSnapshot,
  GlassTheme,
  GroupedProcessesSnapshot,
  PillConfig,
  PillMetricSlot,
  PlatformCapabilities,
  RamTrimResult,
  ThermalSnapshot,
} from "../types/agent";
import {
  buildBrowserGroupedProcessesFallback,
  buildBrowserNetworkLeaderboardFallback,
  buildBrowserRamTrimFallback,
} from "../services/monitorFallbacks";
import { formatMessage } from "../i18n/format";
import { useI18n } from "../i18n/I18nContext";
import { aegisBridge } from "../services/aegisBridge";
import { resolveCapabilities } from "../services/platform";
import { PillCollapsedBar } from "./PillCollapsedBar";
import { PillExpandedPanel, type PillTab } from "./PillExpandedPanel";
import "../App.css";

interface RustLiveTelemetry {
  cpuPercent: number;
  ramUsedGb: number;
  ramTotalGb: number;
  ramPercent: number;
  diskFreeGb: number;
  healthScore: number;
}

const STORAGE_APPEARANCE_KEY = "aegis.appearance.v2";
const STORAGE_PILL_KEY = "aegis.pill.v1";

const DEFAULT_PILL_CONFIG: PillConfig = {
  enabled: true,
  anchor: "top-center",
  slots: ["clock", "cpu", "ram"],
  autoCollapse: true,
  autoHideFullscreen: true,
  lastX: null,
  lastY: null,
};

function isTauri(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

function readStoredTheme(): GlassTheme {
  if (typeof window === "undefined") return "dark";
  try {
    const raw = window.localStorage.getItem(STORAGE_APPEARANCE_KEY);
    if (!raw) return "dark";
    const parsed = JSON.parse(raw) as { glassTheme?: string };
    return parsed.glassTheme === "light" ? "light" : "dark";
  } catch {
    return "dark";
  }
}

function readStoredPillConfig(): PillConfig {
  if (typeof window === "undefined") return DEFAULT_PILL_CONFIG;
  try {
    const raw = window.localStorage.getItem(STORAGE_PILL_KEY);
    if (!raw) return DEFAULT_PILL_CONFIG;
    const parsed = JSON.parse(raw) as Partial<PillConfig>;
    return {
      ...DEFAULT_PILL_CONFIG,
      ...parsed,
      slots:
        Array.isArray(parsed.slots) && parsed.slots.length > 0
          ? (parsed.slots.slice(0, 4) as PillMetricSlot[])
          : DEFAULT_PILL_CONFIG.slots,
    };
  } catch {
    return DEFAULT_PILL_CONFIG;
  }
}

function computeCollapsedSize(
  slots: PillMetricSlot[],
  awaitingApproval: boolean,
  hasFleetChip: boolean,
  hasLiveNotice: boolean,
) {
  if (hasLiveNotice) {
    return { width: 320, height: 42 };
  }
  let w = 48; // padding + shield handle
  for (const s of slots) {
    if (s === "clock") w += 60;
    else if (s === "cpu") w += 72;
    else if (s === "ram") w += 72;
    else if (s === "network") w += 68;
    else if (s === "thermal") w += 46;
  }
  w += Math.max(0, slots.length - 1) * 16;
  if (awaitingApproval) w += 54;
  if (hasFleetChip) w += 58;
  return { width: Math.max(168, Math.min(460, w)), height: 42 };
}

function formatClock(d: Date): string {
  return d.toLocaleTimeString("en-US", {
    hour12: false,
    hour: "2-digit",
    minute: "2-digit",
  });
}

interface ErrorBoundaryState {
  hasError: boolean;
  message: string;
}

class PillErrorBoundary extends Component<
  { children: ReactNode; hudError: string; hudUnknown: string },
  ErrorBoundaryState
> {
  state: ErrorBoundaryState = { hasError: false, message: "" };

  static getDerivedStateFromError(error: unknown): ErrorBoundaryState {
    return {
      hasError: true,
      message: error instanceof Error ? error.message : String(error),
    };
  }

  componentDidCatch(error: unknown) {
    console.error("[FloatingPill] Render error:", error);
  }

  render() {
    if (this.state.hasError) {
      return (
        <div className="aegis-pill-dark flex h-[42px] w-full items-center justify-center rounded-full px-3 text-[11px] font-medium text-rose-300">
          {formatMessage(this.props.hudError, {
            message: this.state.message || this.props.hudUnknown,
          })}
        </div>
      );
    }
    return this.props.children;
  }
}

export function FloatingPillApp() {
  const { t } = useI18n();
  return (
    <PillErrorBoundary hudError={t.pill.hudError} hudUnknown={t.pill.hudUnknownError}>
      <FloatingPillInner />
    </PillErrorBoundary>
  );
}

function FloatingPillInner() {
  const { lang, t } = useI18n();
  const tauri = isTauri();
  const [glassTheme, setGlassTheme] = useState<GlassTheme>(() => readStoredTheme());
  const [pillConfig, setPillConfig] = useState<PillConfig>(() => readStoredPillConfig());
  const [expanded, setExpanded] = useState(false);
  const [customizing, setCustomizing] = useState(false);
  const [activeTab, setActiveTab] = useState<PillTab>("system");
  const [now, setNow] = useState(() => new Date());

  const [telemetry, setTelemetry] = useState<RustLiveTelemetry>({
    cpuPercent: 18,
    ramUsedGb: 8.6,
    ramTotalGb: 16,
    ramPercent: 54,
    diskFreeGb: 54.2,
    healthScore: 88,
  });
  const [networkData, setNetworkData] = useState<AppNetworkLeaderboard | null>(null);
  const [groupedApps, setGroupedApps] = useState<GroupedProcessesSnapshot | null>(null);
  const [thermal, setThermal] = useState<ThermalSnapshot | null>(null);
  const [fleetStatus, setFleetStatus] = useState<FleetStatusSnapshot | null>(null);
  const [liveNotice, setLiveNotice] = useState<FleetAdminNotice | null>(null);
  const [awaitingApproval, setAwaitingApproval] = useState(false);
  const [trimBusy, setTrimBusy] = useState(false);
  const [trimToast, setTrimToast] = useState<string | null>(null);
  const [activePowerMode, setActivePowerMode] = useState<string>("balanced");
  const [capabilities, setCapabilities] = useState<PlatformCapabilities>(() =>
    resolveCapabilities(null),
  );

  const expandGuardUntil = useRef(0);
  const isDark = glassTheme === "dark";

  // Hydrate backend platform capabilities (this window never runs the main bootstrap).
  useEffect(() => {
    if (!tauri) return;
    const unsubscribe = aegisBridge.subscribe((snapshot) => {
      setCapabilities(snapshot.platform.capabilities);
    });
    void aegisBridge.hydratePlatform();
    return () => unsubscribe();
  }, [tauri]);

  // Keep local JS clock ticking every second (zero IPC)
  useEffect(() => {
    const id = window.setInterval(() => setNow(new Date()), 1000);
    return () => window.clearInterval(id);
  }, []);

  // Ensure pure transparent html/body/root for the pill window
  useEffect(() => {
    document.documentElement.classList.add("aegis-pill-root");
    document.body.style.background = "transparent";
  }, []);

  const fleetRole = fleetStatus?.role ?? "standalone";
  const fleetOnlineCount = fleetStatus?.nodes.filter((n) => n.status === "ONLINE").length ?? 0;
  const fleetTotalCount = fleetStatus?.nodes.length ?? 0;
  const fleetFlaggedCount = fleetStatus?.nodes.filter((n) => n.flags.length > 0).length ?? 0;

  // Sync window size cleanly when collapsed/expanded, Fleet chip, or live notice changes
  const resizeWindow = useCallback(
    async (
      nextExpanded: boolean,
      slots: PillMetricSlot[],
      hasAlert: boolean,
      hasFleetChip: boolean,
      hasNotice: boolean,
    ) => {
      if (!tauri) return;
      const target = nextExpanded
        ? { width: 386, height: 332 }
        : computeCollapsedSize(slots, hasAlert, hasFleetChip, hasNotice);
      try {
        await invoke("set_pill_expanded", {
          expanded: nextExpanded,
          width: target.width,
          height: target.height,
        });
      } catch {
        // Ignore gracefully in preview
      }
    },
    [tauri],
  );

  useEffect(() => {
    void resizeWindow(
      expanded,
      pillConfig.slots,
      awaitingApproval,
      fleetRole !== "standalone",
      liveNotice !== null,
    );
  }, [awaitingApproval, expanded, fleetRole, liveNotice, pillConfig.slots, resizeWindow]);

  const handleExpand = () => {
    expandGuardUntil.current = Date.now() + 260;
    setExpanded(true);
  };

  const handleCollapse = useCallback(() => {
    setCustomizing(false);
    setExpanded(false);
  }, []);

  // Listen to Tauri cross-window events (theme, config, blur auto-collapse, agent state)
  useEffect(() => {
    if (!tauri) return;
    const unlisteners: UnlistenFn[] = [];

    void (async () => {
      try {
        const cfg = await invoke<PillConfig>("get_pill_config");
        setPillConfig(cfg);
      } catch {
        // keep stored config
      }

      unlisteners.push(
        await listen("aegis://pill-blur", () => {
          if (Date.now() < expandGuardUntil.current) return;
          setCustomizing(false);
          setExpanded(false);
        }),
      );

      unlisteners.push(
        await listen<{ glassTheme?: GlassTheme }>("aegis://appearance-changed", (ev) => {
          if (ev.payload?.glassTheme === "light" || ev.payload?.glassTheme === "dark") {
            setGlassTheme(ev.payload.glassTheme);
          }
        }),
      );

      unlisteners.push(
        await listen<PillConfig>("aegis://pill-config-changed", (ev) => {
          if (ev.payload) {
            setPillConfig(ev.payload);
            window.localStorage.setItem(STORAGE_PILL_KEY, JSON.stringify(ev.payload));
          }
        }),
      );

      unlisteners.push(
        await listen<{ agentState?: string }>("aegis://agent-state-changed", (ev) => {
          setAwaitingApproval(ev.payload?.agentState === "AWAITING_HUMAN_APPROVAL");
        }),
      );

      unlisteners.push(
        await listen<FleetAdminNotice>("aegis://fleet-admin-notice", (ev) => {
          if (!ev.payload) return;
          setLiveNotice(ev.payload);
          setFleetStatus((prev) =>
            prev
              ? {
                  ...prev,
                  clientAdminNotices: [ev.payload, ...prev.clientAdminNotices].slice(0, 30),
                }
              : prev,
          );
          window.setTimeout(() => {
            setLiveNotice((cur) => (cur?.id === ev.payload.id ? null : cur));
          }, 8000);
        }),
      );
    })();

    return () => {
      unlisteners.forEach((fn) => fn());
    };
  }, [tauri]);

  // Smart polling with in-flight guard so IPC requests never overlap/stack:
  useEffect(() => {
    let cancelled = false;
    let inFlight = false;
    const needNetSlot = !expanded && pillConfig.slots.includes("network");
    const needTempSlot = !expanded && pillConfig.slots.includes("thermal");

    const fetchTick = async () => {
      if (cancelled || inFlight) return;
      inFlight = true;
      try {
        if (tauri) {
          try {
            const live = await invoke<RustLiveTelemetry>("get_live_telemetry");
            if (!cancelled) setTelemetry(live);
          } catch (err) {
            console.error("[FloatingPill] get_live_telemetry failed:", err);
          }

          try {
            const fl = await aegisBridge.getFleetStatus();
            if (!cancelled) setFleetStatus(fl);
          } catch {
            // ignore silently
          }

          if (needNetSlot || (expanded && activeTab === "network")) {
            try {
              const net = await invoke<AppNetworkLeaderboard>("get_app_network_leaderboard");
              const keys = net.apps
                .slice(0, 6)
                .map((a) => a.iconKey)
                .filter((k): k is string => Boolean(k));
              if (keys.length > 0) {
                const icons = await aegisBridge.getAppIconsBatch(keys);
                net.apps = net.apps.map((a) => ({
                  ...a,
                  iconDataUrl: a.iconDataUrl ?? (a.iconKey ? (icons.get(a.iconKey) ?? null) : null),
                }));
              }
              if (!cancelled) setNetworkData(net);
            } catch (err) {
              console.error("[FloatingPill] get_app_network_leaderboard failed:", err);
            }
          }

          if (needTempSlot || (expanded && activeTab === "system")) {
            try {
              const th = await invoke<ThermalSnapshot>("get_details_thermal", {
                forceRefresh: false,
              });
              if (!cancelled) setThermal(th);
            } catch (err) {
              console.error("[FloatingPill] get_details_thermal failed:", err);
            }
          }

          if (expanded && activeTab === "apps") {
            try {
              const apps = await invoke<GroupedProcessesSnapshot>("get_grouped_heavy_processes");
              const keys = apps.apps
                .slice(0, 8)
                .map((a) => a.iconKey)
                .filter((k): k is string => Boolean(k));
              if (keys.length > 0) {
                const icons = await aegisBridge.getAppIconsBatch(keys);
                apps.apps = apps.apps.map((a) => ({
                  ...a,
                  iconDataUrl: a.iconDataUrl ?? (a.iconKey ? (icons.get(a.iconKey) ?? null) : null),
                }));
              }
              if (!cancelled) setGroupedApps(apps);
            } catch (err) {
              console.error("[FloatingPill] get_grouped_heavy_processes failed:", err);
            }
          }
        } else {
          if (needNetSlot || (expanded && activeTab === "network")) {
            setNetworkData(buildBrowserNetworkLeaderboardFallback());
          }
          if (expanded && activeTab === "apps") {
            setGroupedApps(buildBrowserGroupedProcessesFallback());
          }
        }
      } finally {
        inFlight = false;
      }
    };

    void fetchTick();
    const timer = window.setInterval(() => void fetchTick(), 2000);
    return () => {
      cancelled = true;
      window.clearInterval(timer);
    };
  }, [activeTab, expanded, pillConfig.slots, tauri]);

  const handleConfigChange = async (next: PillConfig) => {
    setPillConfig(next);
    window.localStorage.setItem(STORAGE_PILL_KEY, JSON.stringify(next));
    if (tauri) {
      try {
        await invoke("update_pill_config", { config: next });
      } catch {
        // ignore
      }
    }
  };

  const handleFocusBoost = async () => {
    if (!capabilities.ramTrim) {
      setTrimToast(t.platform.ramTrimUnavailable);
      window.setTimeout(() => setTrimToast(null), 3200);
      return;
    }
    setTrimBusy(true);
    try {
      const res = tauri
        ? await invoke<RamTrimResult>("run_safe_ram_trim")
        : buildBrowserRamTrimFallback();
      const label =
        res.freedMb >= 10
          ? `+${Math.round(res.freedMb)} ${t.pill.freedSuffix}`
          : t.pill.ramOptimal;
      setTrimToast(label);
      window.setTimeout(() => setTrimToast(null), 3200);
    } catch {
      setTrimToast(t.pill.boostFailed);
      window.setTimeout(() => setTrimToast(null), 2800);
    } finally {
      setTrimBusy(false);
    }
  };

  const handleOpenMainTab = (tab: string, subTab?: string) => {
    handleCollapse();
    if (tauri) {
      void invoke("open_main_window_to_tab", { tab, subTab: subTab ?? null });
    }
  };

  useEffect(() => {
    if (!expanded || activeTab !== "system" || !tauri) return;
    if (!capabilities.powershellDiagnostics) return;
    void aegisBridge
      .getPowerPlans()
      .then((plans) => {
        const active = plans.find((p) => p.active);
        if (active) setActivePowerMode(active.modeKey);
      })
      .catch(() => {});
  }, [activeTab, capabilities.powershellDiagnostics, expanded, tauri]);

  const handleSelectPowerMode = async (mode: "saver" | "balanced" | "performance") => {
    if (!capabilities.powershellDiagnostics) return;
    try {
      const updated = await aegisBridge.setPowerProfile(mode);
      setActivePowerMode(updated.modeKey);
      setTrimToast(formatMessage(t.pill.powerProfileToast, { name: updated.friendlyName }));
      window.setTimeout(() => setTrimToast(null), 2600);
    } catch {
      setTrimToast(t.pill.powerFailed);
      window.setTimeout(() => setTrimToast(null), 2600);
    }
  };

  const clockText = formatClock(now);
  const dateText = now.toLocaleDateString(lang === "en" ? "en-US" : "id-ID", {
    weekday: "short",
    day: "numeric",
    month: "short",
  });
  const downloadMbps = networkData
    ? ((networkData.totalDownloadBps * 8) / 1_000_000)
    : null;
  const primaryTempC = thermal?.cpuTempC ?? thermal?.gpuTempC ?? thermal?.diskTempC ?? null;
  const primaryTempStatus =
    primaryTempC === null
      ? t.details.standby
      : primaryTempC >= 82
        ? t.details.thermalStatusHot
        : primaryTempC >= 68
          ? t.details.thermalStatusWarm
          : t.details.thermalStatusNormal;

  return (
    <div className="flex h-screen w-screen items-start justify-center overflow-hidden bg-transparent p-[2px]">
      {expanded ? (
        <PillExpandedPanel
          isDark={isDark}
          clockText={clockText}
          dateText={dateText}
          healthScore={telemetry.healthScore}
          cpuPercent={telemetry.cpuPercent}
          ramPercent={telemetry.ramPercent}
          ramUsedGb={telemetry.ramUsedGb}
          ramTotalGb={telemetry.ramTotalGb}
          diskFreeGb={telemetry.diskFreeGb}
          tempC={primaryTempC}
          tempStatus={primaryTempStatus}
          awaitingApproval={awaitingApproval}
          activeTab={activeTab}
          customizing={customizing}
          pillConfig={pillConfig}
          networkData={networkData}
          activeAdapterName={networkData ? t.pill.activeAdapterFallback : null}
          groupedApps={groupedApps}
          fleetStatus={fleetStatus}
          trimBusy={trimBusy}
          trimToast={trimToast}
          activePowerMode={activePowerMode}
          canTrim={capabilities.ramTrim}
          onSelectPowerMode={
            capabilities.powershellDiagnostics
              ? (mode) => void handleSelectPowerMode(mode)
              : undefined
          }
          onSelectTab={setActiveTab}
          onToggleCustomize={() => setCustomizing((c) => !c)}
          onChangeConfig={(cfg) => void handleConfigChange(cfg)}
          onCollapse={handleCollapse}
          onFocusBoost={() => void handleFocusBoost()}
          onOpenMainTab={handleOpenMainTab}
          onDismissNotice={() => setLiveNotice(null)}
        />
      ) : (
        <PillCollapsedBar
          isDark={isDark}
          slots={pillConfig.slots}
          clockText={clockText}
          cpuPercent={telemetry.cpuPercent}
          ramPercent={telemetry.ramPercent}
          downloadMbps={downloadMbps}
          tempC={primaryTempC}
          awaitingApproval={awaitingApproval}
          fleetRole={fleetRole}
          fleetOnlineCount={fleetOnlineCount}
          fleetTotalCount={fleetTotalCount}
          fleetFlaggedCount={fleetFlaggedCount}
          liveNotice={liveNotice}
          onExpand={handleExpand}
          onOpenFleetAlert={() => {
            setLiveNotice(null);
            setActiveTab("fleet");
            handleExpand();
          }}
        />
      )}
    </div>
  );
}
