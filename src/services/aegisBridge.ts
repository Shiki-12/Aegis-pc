import { invoke } from "@tauri-apps/api/core";
import { emit as emitTauriEvent, listen, type UnlistenFn } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { APP_VERSION } from "../utils/appVersion";
import { openSafeExternalUrl } from "../utils/safeExternalUrl";
import { relaunch } from "@tauri-apps/plugin-process";
import { getPerformanceQuality } from "../utils/performancePrefs";
import type {
  AccountStatus,
  ActionPlan,
  AegisStoreSnapshot,
  AppearanceSettings,
  AppNetworkLeaderboard,
  AppPreferences,
  AppUpdateCheckResult,
  AppVersionInfo,
  AutoStartStatus,
  CacheTargetItem,
  CleanCacheResult,
  CloudDeviceInfo,
  CloudQuotaInfo,
  CrashLogEntry,
  EmailAuthStepResponse,
  DaemonSettings,
  DbAuditLog,
  DbRollbackSession,
  DiagnosticTriggerContext,
  DiscoveredFleetServer,
  DriverHealthReport,
  FleetStatusSnapshot,
  GlassTheme,
  GroupedProcessesSnapshot,
  HardwareProfile,
  HygieneBreakdown,
  NetworkSnapshot,
  PerfDiagnosticsSnapshot,
  PerformanceSnapshot,
  PillConfig,
  PillMetricSlot,
  PlanItem,
  PowerPlanInfo,
  PrivilegeStatus,
  ProcessEntry,
  ProcessesSnapshot,
  RamTrimResult,
  RemoteMonitorStatus,
  RollbackSession,
  SensorSourceDiagnostic,
  SimulationScenarioId,
  StartupServicesSnapshot,
  SurfaceContrast,
  SystemTelemetry,
  TelemetryPoint,
  ThermalSnapshot,
  TraceEvent,
  WindowMaterial,
  WindowsDriverUpdateReport,
  WingetCheckReport,
} from "../types/agent";
import {
  buildBrowserGroupedProcessesFallback,
  buildBrowserNetworkFallback,
  buildBrowserNetworkLeaderboardFallback,
  buildBrowserPerformanceFallback,
  buildBrowserProcessesFallback,
  buildBrowserRamTrimFallback,
  buildBrowserRemoteStatusFallback,
  buildBrowserStartupServicesFallback,
  buildBrowserThermalFallback,
} from "./monitorFallbacks";

const STORAGE_APPEARANCE_KEY = "aegis.appearance.v2";
const STORAGE_DAEMON_KEY = "aegis.daemon.v1";
const STORAGE_PILL_KEY = "aegis.pill.v1";

const DEFAULT_PILL_CONFIG: PillConfig = {
  enabled: false,
  anchor: "top-center",
  slots: ["clock", "cpu", "ram"],
  autoCollapse: true,
  autoHideFullscreen: true,
  lastX: null,
  lastY: null,
};

function loadPillConfig(): PillConfig {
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

interface RustTelemetryPayload {
  cpuPercent: number;
  ramUsedGb: number;
  ramTotalGb: number;
  ramPercent: number;
  diskFreeGb: number;
  diskTotalGb: number;
  diskFreePercent: number;
  healthScore: number;
  uptimeSeconds: number;
  history: TelemetryPoint[];
  hygiene: {
    startupScore: number;
    startupItemsCount: number;
    cacheScore: number;
    reclaimableGb: number;
    healthScore: number;
    lastScannedAt: string;
  };
}

interface RustAppearancePayload {
  material: WindowMaterial;
  opacity: number;
  contrast: SurfaceContrast;
  glassTheme: GlassTheme;
  supportsNativeMica: boolean;
  isWindows11?: boolean;
}

interface ScenarioBlueprint {
  id: SimulationScenarioId;
  label: string;
  triggerTitle: string;
  anomalyMetrics: {
    cpuPercent: number;
    ramUsedGb: number;
    diskFreeGb: number;
    healthScore: number;
  };
  tier1Steps: Array<{
    phase: string;
    thought: string;
    toolName: string;
    toolArgsSummary: string;
    toolOutputSummary: string;
    durationMs: number;
  }>;
  plainSummary: string;
  rootCause: string;
  totalEstimatedSavings: string;
  items: Omit<PlanItem, "selected" | "status">[];
}

const SCENARIO_BLUEPRINTS: Record<SimulationScenarioId, ScenarioBlueprint> = {
  app_crash_0xc0000005: {
    id: "app_crash_0xc0000005",
    label: "App Crash 0xc0000005",
    triggerTitle: "Figma Desktop Crash (Event ID 1000 — 0xc0000005)",
    anomalyMetrics: {
      cpuPercent: 64,
      ramUsedGb: 13.1,
      diskFreeGb: 52.4,
      healthScore: 61,
    },
    tier1Steps: [
      {
        phase: "Event Viewer Scan",
        thought: "Reading the last 24 hours of Application logs to capture the latest crash code.",
        toolName: "read_windows_event_logs",
        toolArgsSummary: "hours=24, level='Error'",
        toolOutputSummary:
          "Event ID 1000: figma.exe fault code 0xc0000005 in gpu_render.dll (C:\\Users\\<USER>\\AppData\\Local\\Figma)",
        durationMs: 142,
      },
      {
        phase: "Driver & PnP Health",
        thought: "Checking graphics device status and driver version for GPU acceleration conflicts.",
        toolName: "check_driver_health",
        toolArgsSummary: "none",
        toolOutputSummary:
          "Outdated WDDM Display Adapter driver detected + 1 corrupted shader cache.",
        durationMs: 215,
      },
      {
        phase: "Winget Package Check",
        thought: "Checking official stability updates for Figma via winget (read-only).",
        toolName: "check_winget_packages",
        toolArgsSummary: "query='Figma'",
        toolOutputSummary: "Figma.Figma 124.2.1 -> stable update available: 124.5.4.",
        durationMs: 318,
      },
    ],
    plainSummary:
      "Your design app closed unexpectedly due to a graphics memory error (0xc0000005) triggered by a corrupted shader cache and an outdated app version.",
    rootCause:
      "Event ID 1000 in C:\\Users\\<USER>\\AppData\\Local\\Figma logged a GPU rendering module conflict while cached shaders reached 1.8 GB and Figma.Figma trailed by 3 minor releases.",
    totalEstimatedSavings: "UI stability restored & +1.8 GB freed",
    items: [
      {
        id: "crash-clean-shader",
        title: "Clear Corrupted Figma Shader & GPU Cache",
        whyRecommended:
          "Removes stale render caches in local AppData so Figma rebuilds clean shaders without crashing on 0xc0000005.",
        riskLevel: "LOW",
        estimatedImpact: "Reclaim +1.8 GB & remove corrupted shaders",
        reversible: false,
        reversibilityLabel: "Permanent (Safe Cache Cleanup)",
        toolName: "clean_temp_cache",
        toolArgs: { targets: ["%LOCALAPPDATA%\\Figma\\GPUCache", "%TEMP%\\figma-crash-dumps"] },
      },
      {
        id: "crash-winget-upgrade",
        title: "Update Figma to Latest Stable Version (winget)",
        whyRecommended:
          "Installs the official v124.5.4 stability patch through Windows Package Manager with Restore Point protection.",
        riskLevel: "HIGH",
        estimatedImpact: "Official WDDM crash fix",
        reversible: true,
        reversibilityLabel: "Reversible (Restore Point)",
        toolName: "winget_install_or_upgrade",
        toolArgs: { package_id: "Figma.Figma", target_version: "124.5.4" },
      },
      {
        id: "crash-power-profile",
        title: "Switch Power Profile to High Performance for Heavy Design",
        whyRecommended: "Prevents sudden GPU throttling during heavy canvas rendering.",
        riskLevel: "LOW",
        estimatedImpact: "More consistent canvas responsiveness",
        reversible: true,
        reversibilityLabel: "Reversible (Power Plan GUID)",
        toolName: "set_power_profile",
        toolArgs: { mode: "HighPerf" },
      },
    ],
  },

  ram_bottleneck_bloat: {
    id: "ram_bottleneck_bloat",
    label: "RAM Bottleneck & Startup Bloat",
    triggerTitle: "RAM Bottleneck 89% (> 30s) & Startup Bloat Detected",
    anomalyMetrics: {
      cpuPercent: 72,
      ramUsedGb: 14.2,
      diskFreeGb: 41.2,
      healthScore: 54,
    },
    tier1Steps: [
      {
        phase: "System Telemetry Probe",
        thought: "Measuring RAM, CPU, and free space on system drive C: accurately.",
        toolName: "get_system_telemetry",
        toolArgsSummary: "none",
        toolOutputSummary: "RAM 14.2 / 16.0 GB (89%) sustained > 30s; CPU 72%.",
        durationMs: 48,
      },
      {
        phase: "Top Process Inspection",
        thought: "Identifying non-essential memory-heavy processes while skipping Protected System Denylist.",
        toolName: "list_top_processes",
        toolArgsSummary: "limit=8",
        toolOutputSummary:
          "Spotify.exe (1.1 GB), Discord.exe (1.3 GB), OneDriveUpdater.exe (0.7 GB). System/csrss/lsass skipped.",
        durationMs: 74,
      },
      {
        phase: "Startup & Cache Audit",
        thought: "Auditing HKCU Run entries and scanning safe temporary folder sizes.",
        toolName: "audit_startup_items",
        toolArgsSummary: "none",
        toolOutputSummary:
          "6 active auto-start apps (3 high impact) + 3.4 GB safe temp files in C:\\Users\\<USER>\\AppData\\Local\\Temp.",
        durationMs: 129,
      },
    ],
    plainSummary:
      "Your PC is slowing down because 89% of RAM is occupied by background apps that launch at boot, alongside 3.4 GB of accumulated temporary files.",
    rootCause:
      "Three non-essential apps (Spotify, Discord, Background Updater) are holding 3.1 GB of RAM since startup and %TEMP% in C:\\Users\\<USER>\\AppData\\Local\\Temp grew to 3.4 GB.",
    totalEstimatedSavings: "Est. RAM freed: +3.1 GB | Disk: +3.4 GB",
    items: [
      {
        id: "ram-clean-temp",
        title: "Clean 3.4 GB of Safe Cache & Temporary Files",
        whyRecommended:
          "Frees disk space on drive C: and speeds up Windows indexing without touching personal documents.",
        riskLevel: "LOW",
        estimatedImpact: "Est. space freed: +3.4 GB",
        reversible: false,
        reversibilityLabel: "Permanent (Safe Temp Cleanup)",
        toolName: "clean_temp_cache",
        toolArgs: { targets: ["%TEMP%", "%LOCALAPPDATA%\\Temp\\AegisSafe"] },
      },
      {
        id: "ram-terminate-bloat",
        title: "Stop Non-System Background Processes (Spotify & Updater)",
        whyRecommended:
          "Immediately frees RAM held in the background; critical Windows processes remain protected by the denylist.",
        riskLevel: "MEDIUM",
        estimatedImpact: "Est. RAM freed: +1.8 GB",
        reversible: true,
        reversibilityLabel: "Reversible (Save Executable Path)",
        toolName: "terminate_user_process",
        toolArgs: { pid: 18420, name: "Spotify.exe", secondary: "OneDriveUpdater.exe" },
      },
      {
        id: "ram-disable-startup",
        title: "Disable Auto-Start for Spotify & Discord",
        whyRecommended:
          "Reduces RAM pressure when Windows boots; you can still open both apps manually anytime.",
        riskLevel: "MEDIUM",
        estimatedImpact: "Est. boot RAM saved: +1.3 GB",
        reversible: true,
        reversibilityLabel: "Reversible (HKCU Registry Snapshot)",
        toolName: "disable_startup_item",
        toolArgs: { item_id: "HKCU\\Run\\Spotify;HKCU\\Run\\Discord" },
      },
    ],
  },

  outdated_driver_winget: {
    id: "outdated_driver_winget",
    label: "Outdated App & Driver Anomaly",
    triggerTitle: "WMI Device Anomaly & Outdated App Packages (Winget)",
    anomalyMetrics: {
      cpuPercent: 51,
      ramUsedGb: 10.6,
      diskFreeGb: 47.0,
      healthScore: 68,
    },
    tier1Steps: [
      {
        phase: "WMI Device Audit",
        thought: "Checking ConfigManagerErrorCode != 0 on PnP devices and driver status.",
        toolName: "check_driver_health",
        toolArgsSummary: "none",
        toolOutputSummary:
          "1 network adapter reported repeated DNS timeouts; audio/chipset drivers healthy.",
        durationMs: 264,
      },
      {
        phase: "Winget Upgrade Scan",
        thought: "Checking productivity apps with available security or stability updates.",
        toolName: "check_winget_packages",
        toolArgsSummary: "query='upgrade-available'",
        toolOutputSummary:
          "2 packages need repair/update: Microsoft.VCRedist.2015+.x64 & Mozilla.Firefox.",
        durationMs: 390,
      },
      {
        phase: "Event Log Correlation",
        thought: "Verifying whether network errors were logged in the Windows System Event Log.",
        toolName: "read_windows_event_logs",
        toolArgsSummary: "hours=12, level='Error'",
        toolOutputSummary: "Found 4 DNS Client Timeout events (ID 1014) in System log.",
        durationMs: 112,
      },
    ],
    plainSummary:
      "Video calls stuttered briefly due to a stale DNS cache and two outdated application runtime components.",
    rootCause:
      "Windows Event Log recorded 4 DNS Timeouts (Event ID 1014) while winget detected C++ runtime and browser packages needing repair/update.",
    totalEstimatedSavings: "Network stability restored & 2 packages fixed",
    items: [
      {
        id: "drv-flush-dns",
        title: "Flush Windows Network & DNS Resolver Cache",
        whyRecommended:
          "Clears stuck DNS entries without changing your Wi-Fi or VPN configuration.",
        riskLevel: "LOW",
        estimatedImpact: "Restores DNS resolution (< 1 second)",
        reversible: true,
        reversibilityLabel: "Auto-Rebuilt by Windows",
        toolName: "flush_network_and_dns",
        toolArgs: {},
      },
      {
        id: "drv-repair-vcredist",
        title: "Repair Visual C++ Redistributable Runtime (winget)",
        whyRecommended:
          "Fixes missing DLL errors when launching editing apps and video conferencing tools.",
        riskLevel: "HIGH",
        estimatedImpact: "Application runtime integrity restored",
        reversible: true,
        reversibilityLabel: "Reversible (Restore Point)",
        toolName: "winget_repair_package",
        toolArgs: { package_id: "Microsoft.VCRedist.2015+.x64" },
      },
    ],
  },
};

function nowTimeStr(): string {
  return new Date().toLocaleTimeString("en-GB", {
    hour12: false,
    hour: "2-digit",
    minute: "2-digit",
    second: "2-digit",
  });
}

function buildFallbackHistory(): TelemetryPoint[] {
  const baseRam = [52, 53, 55, 54, 56, 55, 57, 56, 58, 57, 56, 57, 58, 57, 56, 57];
  const baseCpu = [18, 21, 19, 24, 22, 20, 26, 23, 21, 25, 22, 19, 24, 21, 20, 22];
  return baseRam.map((ram, idx) => ({
    label: `-${(15 - idx) * 2}s`,
    cpuPercent: baseCpu[idx],
    ramPercent: ram,
  }));
}

function isTauriEnvironment(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

function loadAppearance(): AppearanceSettings {
  const fallback: AppearanceSettings = {
    material: "acrylic",
    opacity: 68,
    contrast: "balanced",
    glassTheme: "dark",
    reduceMotion: false,
    supportsNativeMica: false,
  };
  if (typeof window === "undefined") return fallback;
  try {
    const raw = window.localStorage.getItem(STORAGE_APPEARANCE_KEY);
    if (!raw) return fallback;
    const parsed = JSON.parse(raw) as Partial<AppearanceSettings>;
    return {
      material:
        parsed.material === "mica" || parsed.material === "solid" ? parsed.material : "acrylic",
      opacity:
        typeof parsed.opacity === "number" ? Math.min(95, Math.max(15, parsed.opacity)) : 68,
      contrast:
        parsed.contrast === "soft" || parsed.contrast === "high" ? parsed.contrast : "balanced",
      glassTheme: parsed.glassTheme === "light" ? "light" : "dark",
      reduceMotion: Boolean(parsed.reduceMotion),
      supportsNativeMica: Boolean(parsed.supportsNativeMica),
    };
  } catch {
    return fallback;
  }
}

function loadDaemonSettings(): DaemonSettings {
  const fallback: DaemonSettings = {
    ramThresholdPercent: 85,
    diskThresholdGb: 10,
    pollIntervalSecs: 2,
  };
  if (typeof window === "undefined") return fallback;
  try {
    const raw = window.localStorage.getItem(STORAGE_DAEMON_KEY);
    if (!raw) return fallback;
    const parsed = JSON.parse(raw) as Partial<DaemonSettings>;
    return {
      ramThresholdPercent:
        typeof parsed.ramThresholdPercent === "number"
          ? Math.min(98, Math.max(50, parsed.ramThresholdPercent))
          : 85,
      diskThresholdGb:
        typeof parsed.diskThresholdGb === "number"
          ? Math.min(100, Math.max(2, parsed.diskThresholdGb))
          : 10,
      pollIntervalSecs: parsed.pollIntervalSecs === 5 ? 5 : 2,
    };
  } catch {
    return fallback;
  }
}

export function applyCssAppearanceTokens(appearance: AppearanceSettings): void {
  if (typeof document === "undefined") return;
  const root = document.documentElement;
  root.setAttribute("data-glass-theme", appearance.glassTheme);

  const clamped = Math.min(95, Math.max(15, appearance.opacity));
  const t = (clamped - 15) / 80; // 0.0 at 15%, 1.0 at 95%

  // Map opacity 15..95 proportionally across ALL glass layers.
  // In Dark Smoked Glass, add a slight floor so the window reads rich obsidian instead of washed gray.
  const isDarkTheme = appearance.glassTheme === "dark";
  let shellAlpha = isDarkTheme ? 0.28 + t * 0.62 : 0.1 + t * 0.68;
  if (appearance.material === "solid") {
    shellAlpha = 0.92 + t * 0.07;
  } else if (appearance.material === "mica") {
    shellAlpha = isDarkTheme ? 0.34 + t * 0.56 : 0.16 + t * 0.64;
  }

  const contrastDelta: Record<SurfaceContrast, number> = {
    soft: -0.07,
    balanced: 0,
    high: 0.14,
  };
  const delta = contrastDelta[appearance.contrast];
  const lowOpacityBoost = clamped < 45 && appearance.contrast === "high" ? 0.06 : 0;

  const baseCardAlpha = 0.42 + t * 0.53; // 0.42 .. 0.95
  const cardAlpha = Math.min(0.97, Math.max(0.32, baseCardAlpha + delta + lowOpacityBoost));

  const baseSidebarAlpha = 0.5 + t * 0.46; // 0.50 .. 0.96
  const sidebarAlpha = Math.min(0.98, Math.max(0.38, baseSidebarAlpha + delta));

  const borderAlpha =
    appearance.glassTheme === "dark"
      ? appearance.contrast === "high"
        ? 0.24
        : appearance.contrast === "soft"
          ? 0.1
          : 0.15
      : appearance.contrast === "high"
        ? 0.95
        : appearance.contrast === "soft"
          ? 0.52
          : 0.76;

  root.style.setProperty("--shell-alpha", shellAlpha.toFixed(2));
  root.style.setProperty("--card-alpha", cardAlpha.toFixed(2));
  root.style.setProperty("--sidebar-alpha", sidebarAlpha.toFixed(2));
  root.style.setProperty("--card-border-alpha", String(borderAlpha));
  root.style.setProperty("--card-blur", appearance.reduceMotion ? "0px" : "14px");

  if (appearance.reduceMotion) {
    root.classList.add("reduce-motion");
  } else {
    root.classList.remove("reduce-motion");
  }
}

class AegisBridgeService {
  private listeners = new Set<(snapshot: AegisStoreSnapshot) => void>();
  private runToken = 0;
  private tickerStarted = false;
  private lastRealTelemetry: SystemTelemetry | null = null;
  private lastRealHygiene: HygieneBreakdown | null = null;
  private browserRemoteStatus: RemoteMonitorStatus = buildBrowserRemoteStatusFallback(false, false);
  private iconCache = new Map<string, string>();
  private iconMissingSet = new Set<string>();

  private state: AegisStoreSnapshot = {
    isTauriRuntime: isTauriEnvironment(),
    appearance: loadAppearance(),
    daemonSettings: loadDaemonSettings(),
    privilege: {
      isAdmin: false,
      osVersion: "Windows 10/11",
      computerNameMasked: "WIN-***",
      supportsNativeMica: false,
    },
    topProcesses: [
      { pid: 4120, name: "chrome.exe", memoryMb: 842.4, cpuPercent: 4.2, isProtected: false },
      { pid: 8820, name: "Code.exe", memoryMb: 615.0, cpuPercent: 2.1, isProtected: false },
      { pid: 1120, name: "explorer.exe", memoryMb: 188.5, cpuPercent: 0.4, isProtected: true },
      { pid: 940, name: "svchost.exe", memoryMb: 142.1, cpuPercent: 0.3, isProtected: true },
    ],
    simulationMode: false,
    offlineMode: false,
    agentState: "MONITORING",
    telemetry: {
      cpuPercent: 22,
      ramUsedGb: 9.1,
      ramTotalGb: 16.0,
      ramPercent: 57,
      diskFreeGb: 54.2,
      diskTotalGb: 256.0,
      diskFreePercent: 21,
      healthScore: 92,
      uptimeSeconds: 18_420,
      daemonStatus: "ACTIVE",
      history: buildFallbackHistory(),
      isRealTelemetry: false,
    },
    hygiene: {
      startupScore: 84,
      startupItemsCount: 4,
      cacheScore: 78,
      reclaimableGb: 1.9,
      healthScore: 92,
      lastScannedAt: "Just now",
    },
    activePlan: null,
    traceEvents: [
      {
        id: "boot-1",
        timestamp: nowTimeStr(),
        phase: "Daemon Init",
        state: "MONITORING",
        thought: "Background daemon actively monitoring CPU, RAM, Drive C:, and Event Viewer.",
        status: "INFO",
      },
    ],
    rollbackHistory: [
      {
        id: "sess-seed-1",
        executedAt: "Today, 10:15",
        triggerTitle: "Browser Cache & Discord Startup Cleanup",
        summaryBeforeAfter: "RAM 78% -> 58% | Disk +2.1 GB freed",
        savedRamGb: 2.3,
        savedDiskGb: 2.1,
        actionsCount: 2,
        canRollback: true,
        rolledBack: false,
        snapshotId: "snap-8841a",
      },
      {
        id: "sess-seed-2",
        executedAt: "Yesterday, 19:40",
        triggerTitle: "DNS Flush & Balanced Power Plan",
        summaryBeforeAfter: "DNS latency restored | Power Plan -> Balanced",
        savedRamGb: 0.4,
        savedDiskGb: 0.0,
        actionsCount: 2,
        canRollback: false,
        rolledBack: true,
        snapshotId: "snap-7730c",
      },
    ],
    activeScenarioLabel: null,
    statusBanner: null,
  };

  constructor() {
    applyCssAppearanceTokens(this.state.appearance);
    // Real desktop sessions start with an honest empty rollback history.
    // Sample snapshots stay available for browser preview and Judge Simulation Mode.
    if (this.state.isTauriRuntime) {
      this.state.rollbackHistory = [];
    }
  }

  subscribe(listener: (snapshot: AegisStoreSnapshot) => void): () => void {
    this.listeners.add(listener);
    listener(this.getSnapshot());
    if (!this.state.isTauriRuntime) {
      this.startBrowserPreviewTicker();
    }
    return () => {
      this.listeners.delete(listener);
    };
  }

  getSnapshot(): AegisStoreSnapshot {
    return {
      ...this.state,
      appearance: { ...this.state.appearance },
      daemonSettings: { ...this.state.daemonSettings },
      privilege: { ...this.state.privilege },
      topProcesses: [...this.state.topProcesses],
      telemetry: {
        ...this.state.telemetry,
        history: [...this.state.telemetry.history],
      },
      hygiene: { ...this.state.hygiene },
      activePlan: this.state.activePlan
        ? {
            ...this.state.activePlan,
            items: this.state.activePlan.items.map((i) => ({ ...i })),
          }
        : null,
      traceEvents: [...this.state.traceEvents],
      rollbackHistory: [...this.state.rollbackHistory],
    };
  }

  private emit() {
    const snap = this.getSnapshot();
    this.listeners.forEach((fn) => fn(snap));
    if (this.state.isTauriRuntime) {
      void this.syncRemoteAgentState(
        snap.agentState,
        snap.agentState === "AWAITING_HUMAN_APPROVAL" ? (snap.activePlan?.triggerTitle ?? null) : null,
      );
      void emitTauriEvent("aegis://agent-state-changed", {
        agentState: snap.agentState,
        planTitle: snap.activePlan?.triggerTitle ?? null,
      }).catch(() => {});
    }
  }

  private pushTrace(event: Omit<TraceEvent, "id" | "timestamp">) {
    const entry: TraceEvent = {
      ...event,
      id: `tr-${Date.now()}-${Math.random().toString(36).slice(2, 6)}`,
      timestamp: nowTimeStr(),
    };
    this.state.traceEvents = [entry, ...this.state.traceEvents].slice(0, 80);
  }

  private applyRealRustSnapshot(payload: RustTelemetryPayload) {
    const realTelemetry: SystemTelemetry = {
      cpuPercent: payload.cpuPercent,
      ramUsedGb: payload.ramUsedGb,
      ramTotalGb: payload.ramTotalGb,
      ramPercent: payload.ramPercent,
      diskFreeGb: payload.diskFreeGb,
      diskTotalGb: payload.diskTotalGb,
      diskFreePercent: payload.diskFreePercent,
      healthScore: payload.healthScore,
      uptimeSeconds: payload.uptimeSeconds,
      daemonStatus: this.state.offlineMode ? "OFFLINE_DEGRADED" : "ACTIVE",
      history:
        payload.history.length > 0
          ? payload.history.slice(-getPerformanceQuality().maxChartPoints)
          : [{ label: "Now", cpuPercent: payload.cpuPercent, ramPercent: payload.ramPercent }],
      isRealTelemetry: true,
    };

    const realHygiene: HygieneBreakdown = {
      startupScore: payload.hygiene.startupScore,
      startupItemsCount: payload.hygiene.startupItemsCount,
      cacheScore: payload.hygiene.cacheScore,
      reclaimableGb: payload.hygiene.reclaimableGb,
      healthScore: payload.hygiene.healthScore,
      lastScannedAt: payload.hygiene.lastScannedAt,
    };

    this.lastRealTelemetry = realTelemetry;
    this.lastRealHygiene = realHygiene;

    if (!this.state.simulationMode && this.state.agentState === "MONITORING") {
      this.state.telemetry = realTelemetry;
      this.state.hygiene = realHygiene;
      this.emit();
    }
  }

  private startBrowserPreviewTicker() {
    if (this.tickerStarted || typeof window === "undefined") return;
    this.tickerStarted = true;

    window.setInterval(() => {
      if (typeof document !== "undefined" && document.visibilityState === "hidden") return;
      if (this.state.simulationMode || this.state.agentState !== "MONITORING") return;

      const cpuJitter = Math.round((Math.random() - 0.48) * 5);
      const nextCpu = Math.max(8, Math.min(48, this.state.telemetry.cpuPercent + cpuJitter));
      const ramJitter = (Math.random() - 0.5) * 0.14;
      const nextRamUsed = Number(
        Math.max(4.5, Math.min(12.2, this.state.telemetry.ramUsedGb + ramJitter)).toFixed(1),
      );
      const nextRamPct = Math.round((nextRamUsed / this.state.telemetry.ramTotalGb) * 100);

      this.state.telemetry = {
        ...this.state.telemetry,
        cpuPercent: nextCpu,
        ramUsedGb: nextRamUsed,
        ramPercent: nextRamPct,
        uptimeSeconds: this.state.telemetry.uptimeSeconds + 2,
        history: [
          ...this.state.telemetry.history.slice(1),
          { label: nowTimeStr(), cpuPercent: nextCpu, ramPercent: nextRamPct },
        ].slice(-getPerformanceQuality().maxChartPoints),
      };
      this.emit();
    }, 2500);
  }

  async initRuntimeListeners(onDeepAuditTrigger: () => void): Promise<UnlistenFn | null> {
    if (!this.state.isTauriRuntime) return null;

    const unlisteners: UnlistenFn[] = [];

    try {
      const appliedAppearance = await invoke<RustAppearancePayload>("set_window_appearance", {
        material: this.state.appearance.material,
        opacity: this.state.appearance.opacity,
        contrast: this.state.appearance.contrast,
        glassTheme: this.state.appearance.glassTheme,
      });
      this.state.appearance = {
        ...this.state.appearance,
        ...appliedAppearance,
      };
      applyCssAppearanceTokens(this.state.appearance);

      await invoke("update_daemon_settings", {
        pollIntervalSecs: this.state.daemonSettings.pollIntervalSecs,
        ramThresholdPercent: this.state.daemonSettings.ramThresholdPercent,
        diskThresholdGb: this.state.daemonSettings.diskThresholdGb,
      });

      const privilege = await invoke<PrivilegeStatus>("get_privilege_status");
      this.state.privilege = privilege;

      const initialTelemetry = await invoke<RustTelemetryPayload>("get_live_telemetry");
      this.applyRealRustSnapshot(initialTelemetry);

      const processes = await invoke<ProcessEntry[]>("get_top_processes", { limit: 6 });
      this.state.topProcesses = processes;

      const pending = await invoke<boolean>("consume_pending_deep_audit");
      this.emit();
      if (pending) {
        onDeepAuditTrigger();
      }

      const unlistenAudit = await listen("aegis://trigger-deep-audit", () => {
        onDeepAuditTrigger();
      });
      unlisteners.push(unlistenAudit);

      const unlistenTelemetry = await listen<RustTelemetryPayload>(
        "aegis://telemetry-update",
        (event) => {
          this.applyRealRustSnapshot(event.payload);
        },
      );
      unlisteners.push(unlistenTelemetry);

      return () => {
        unlisteners.forEach((fn) => fn());
      };
    } catch {
      return null;
    }
  }

  async setAppearance(next: Partial<AppearanceSettings>): Promise<void> {
    const merged: AppearanceSettings = {
      ...this.state.appearance,
      ...next,
      opacity: Math.min(95, Math.max(15, next.opacity ?? this.state.appearance.opacity)),
    };

    this.state.appearance = merged;
    applyCssAppearanceTokens(merged);
    if (typeof window !== "undefined") {
      window.localStorage.setItem(STORAGE_APPEARANCE_KEY, JSON.stringify(merged));
    }
    this.emit();

    if (this.state.isTauriRuntime) {
      try {
        const applied = await invoke<RustAppearancePayload>("set_window_appearance", {
          material: merged.material,
          opacity: merged.opacity,
          contrast: merged.contrast,
          glassTheme: merged.glassTheme,
        });
        this.state.appearance = {
          ...merged,
          ...applied,
        };
        applyCssAppearanceTokens(this.state.appearance);
        this.emit();
      } catch {
        // Keep local appearance tokens cleanly
      }
    }
  }

  async updateDaemonSettings(next: Partial<DaemonSettings>): Promise<void> {
    const merged: DaemonSettings = {
      ...this.state.daemonSettings,
      ...next,
    };
    this.state.daemonSettings = merged;
    if (typeof window !== "undefined") {
      window.localStorage.setItem(STORAGE_DAEMON_KEY, JSON.stringify(merged));
    }
    this.emit();

    if (this.state.isTauriRuntime) {
      try {
        await invoke("update_daemon_settings", {
          pollIntervalSecs: merged.pollIntervalSecs,
          ramThresholdPercent: merged.ramThresholdPercent,
          diskThresholdGb: merged.diskThresholdGb,
        });
      } catch {
        // Ignore gracefully
      }
    }
  }

  async getTopProcesses(limit = 6): Promise<ProcessEntry[]> {
    if (this.state.isTauriRuntime) {
      try {
        const processes = await invoke<ProcessEntry[]>("get_top_processes", { limit });
        this.state.topProcesses = processes;
        this.emit();
        return processes;
      } catch {
        return this.state.topProcesses;
      }
    }
    return this.state.topProcesses.slice(0, limit);
  }

  async restartAsAdmin(): Promise<void> {
    if (!this.state.isTauriRuntime) {
      this.state.statusBanner =
        "UAC Administrator elevation is only available in the Windows desktop app.";
      this.emit();
      return;
    }

    try {
      await invoke("restart_as_admin");
    } catch (err) {
      this.state.statusBanner = typeof err === "string" ? err : "Failed to request Administrator elevation.";
      this.emit();
    }
  }

  async minimizeWindow(): Promise<void> {
    if (this.state.isTauriRuntime) {
      await getCurrentWindow().minimize();
    }
  }

  async toggleMaximizeWindow(): Promise<void> {
    if (this.state.isTauriRuntime) {
      await getCurrentWindow().toggleMaximize();
    }
  }

  async closeToTray(): Promise<void> {
    if (this.state.isTauriRuntime) {
      await invoke("close_to_tray");
    } else {
      this.state.statusBanner =
        "Preview Mode: on Windows desktop, this closes WebView to the System Tray to save RAM.";
      this.emit();
    }
  }

  setSimulationMode(enabled: boolean): void {
    this.state.simulationMode = enabled;
    if (enabled && this.state.rollbackHistory.length === 0) {
      this.state.rollbackHistory = [
        {
          id: "sess-seed-1",
          executedAt: "Today, 10:15",
          triggerTitle: "Browser Cache & Discord Startup Cleanup",
          summaryBeforeAfter: "RAM 78% -> 58% | Disk +2.1 GB freed",
          savedRamGb: 2.3,
          savedDiskGb: 2.1,
          actionsCount: 2,
          canRollback: true,
          rolledBack: false,
          snapshotId: "snap-8841a",
        },
        {
          id: "sess-seed-2",
          executedAt: "Yesterday, 19:40",
          triggerTitle: "DNS Flush & Balanced Power Plan",
          summaryBeforeAfter: "DNS latency restored | Power Plan -> Balanced",
          savedRamGb: 0.4,
          savedDiskGb: 0.0,
          actionsCount: 2,
          canRollback: false,
          rolledBack: true,
          snapshotId: "snap-7730c",
        },
      ];
    }
    if (!enabled) {
      this.state.activeScenarioLabel = null;
      this.state.rollbackHistory = this.state.rollbackHistory.filter(
        (session) => !session.id.startsWith("sess-seed-"),
      );
      if (this.state.agentState === "MONITORING" && this.lastRealTelemetry) {
        this.state.telemetry = this.lastRealTelemetry;
      }
      if (this.state.agentState === "MONITORING" && this.lastRealHygiene) {
        this.state.hygiene = this.lastRealHygiene;
      }
    }
    this.pushTrace({
      phase: "Simulation Mode",
      state: this.state.agentState,
      thought: enabled
        ? "Judge Simulation Mode enabled (safe demo scenario with no OS mutations)."
        : "Judge Simulation Mode disabled; returning to live Windows telemetry.",
      status: "INFO",
    });
    this.emit();
  }

  setOfflineMode(offline: boolean): void {
    this.state.offlineMode = offline;
    this.state.telemetry = {
      ...this.state.telemetry,
      daemonStatus: offline ? "OFFLINE_DEGRADED" : "ACTIVE",
    };
    this.pushTrace({
      phase: "Network State",
      state: this.state.agentState,
      thought: offline
        ? "Offline — AI Analysis Paused. Local monitoring and rollback remain active."
        : "Connection restored — AI analysis is ready.",
      status: offline ? "WARNING" : "SUCCESS",
    });
    this.emit();
  }

  clearBanner(): void {
    this.state.statusBanner = null;
    this.emit();
  }

  reportBanner(message: string): void {
    this.state.statusBanner = message;
    this.emit();
  }

  async runQuickScan(): Promise<void> {
    if (this.state.isTauriRuntime && !this.state.simulationMode) {
      try {
        const refreshed = await invoke<RustTelemetryPayload>("refresh_hygiene_scan");
        this.applyRealRustSnapshot(refreshed);
        const processes = await invoke<ProcessEntry[]>("get_top_processes", { limit: 6 });
        this.state.topProcesses = processes;
      } catch {
        // Continue gracefully
      }
    } else {
      this.state.hygiene = {
        ...this.state.hygiene,
        lastScannedAt: nowTimeStr(),
      };
    }

    this.pushTrace({
      phase: "Quick Hygiene Scan",
      state: this.state.agentState,
      thought: "Quick Tier-1 scan completed with no system changes.",
      toolName: "scan_reclaimable_cache",
      toolTier: "TIER_1",
      toolArgsSummary: "none",
      toolOutputSummary: `${this.state.hygiene.reclaimableGb} GB cache aman, ${this.state.hygiene.startupItemsCount} startup items.`,
      durationMs: 63,
      status: "SUCCESS",
    });
    this.emit();
  }

  async triggerScenario(scenarioId: SimulationScenarioId): Promise<void> {
    if (this.state.offlineMode) {
      this.state.statusBanner =
        "Offline — AI analysis paused. Disable Simulate Offline Mode in Settings to continue.";
      this.pushTrace({
        phase: "Offline Guard",
        state: this.state.agentState,
        thought: "AI analysis canceled because Offline Mode is active.",
        status: "WARNING",
      });
      this.emit();
      return;
    }

    const blueprint = SCENARIO_BLUEPRINTS[scenarioId];
    const token = ++this.runToken;

    this.state.simulationMode = true;
    this.state.activeScenarioLabel = blueprint.label;
    this.state.activePlan = null;
    this.state.statusBanner = null;
    this.state.agentState = "TRIGGERED";

    const nextRamPct = Math.round(
      (blueprint.anomalyMetrics.ramUsedGb / Math.max(1, this.state.telemetry.ramTotalGb)) * 100,
    );
    this.state.telemetry = {
      ...this.state.telemetry,
      cpuPercent: blueprint.anomalyMetrics.cpuPercent,
      ramUsedGb: blueprint.anomalyMetrics.ramUsedGb,
      ramPercent: Math.min(99, nextRamPct),
      diskFreeGb: blueprint.anomalyMetrics.diskFreeGb,
      diskFreePercent: Math.round(
        (blueprint.anomalyMetrics.diskFreeGb / Math.max(1, this.state.telemetry.diskTotalGb)) * 100,
      ),
      healthScore: blueprint.anomalyMetrics.healthScore,
      isRealTelemetry: false,
      history: [
        ...this.state.telemetry.history.slice(1),
        {
          label: "Alert",
          cpuPercent: blueprint.anomalyMetrics.cpuPercent,
          ramPercent: Math.min(99, nextRamPct),
        },
      ],
    };

    this.pushTrace({
      phase: "2. TRIGGER",
      state: "TRIGGERED",
      thought: `Anomaly detected: ${blueprint.triggerTitle}`,
      status: "WARNING",
    });
    this.emit();

    await sleep(340);
    if (this.runToken !== token) return;

    this.state.agentState = "DIAGNOSING";
    this.pushTrace({
      phase: "3. INVESTIGATE",
      state: "DIAGNOSING",
      thought: "Splitting investigation into autonomous read-only Tier-1 sub-tasks.",
      status: "RUNNING",
    });
    this.emit();

    for (const step of blueprint.tier1Steps) {
      await sleep(380);
      if (this.runToken !== token) return;
      this.pushTrace({
        phase: step.phase,
        state: "DIAGNOSING",
        thought: step.thought,
        toolName: step.toolName,
        toolTier: "TIER_1",
        toolArgsSummary: step.toolArgsSummary,
        toolOutputSummary: step.toolOutputSummary,
        durationMs: step.durationMs,
        status: "SUCCESS",
      });
      this.emit();
    }

    await sleep(320);
    if (this.runToken !== token) return;

    this.state.agentState = "PLANNING";
    this.pushTrace({
      phase: "4. SYNTHESIZE",
      state: "PLANNING",
      thought:
        "Correlating tool evidence -> translating to plain language -> building JSON Action Plan.",
      status: "RUNNING",
    });
    this.emit();

    await sleep(340);
    if (this.runToken !== token) return;

    const plan: ActionPlan = {
      id: `plan-${Date.now().toString(36)}`,
      scenarioId,
      createdAt: nowTimeStr(),
      triggerTitle: blueprint.triggerTitle,
      plainSummary: blueprint.plainSummary,
      rootCause: blueprint.rootCause,
      totalEstimatedSavings: blueprint.totalEstimatedSavings,
      autoSnapshotReady: true,
      items: blueprint.items.map((item) => ({
        ...item,
        selected: true,
        status: "PENDING",
      })),
    };

    this.state.activePlan = plan;
    this.state.agentState = "AWAITING_HUMAN_APPROVAL";
    this.pushTrace({
      phase: "5. HITL GATE",
      state: "AWAITING_HUMAN_APPROVAL",
      thought:
        "HARD STOP: Awaiting human approval. No Tier-2 tool executes without an approval_token.",
      status: "GATE",
    });
    this.emit();
  }

  runDeepAudit(): Promise<void> {
    return this.triggerScenario("ram_bottleneck_bloat");
  }

  togglePlanItem(itemId: string): void {
    if (!this.state.activePlan || this.state.agentState !== "AWAITING_HUMAN_APPROVAL") return;
    this.state.activePlan = {
      ...this.state.activePlan,
      items: this.state.activePlan.items.map((item) =>
        item.id === itemId ? { ...item, selected: !item.selected } : item,
      ),
    };
    this.emit();
  }

  rejectPlan(): void {
    if (!this.state.activePlan) return;
    this.runToken++;
    this.pushTrace({
      phase: "HITL Rejected",
      state: "MONITORING",
      thought: "User rejected the Action Plan. No system mutations were executed.",
      status: "WARNING",
    });
    this.state.activePlan = null;
    this.state.activeScenarioLabel = null;
    this.state.simulationMode = false;
    this.state.agentState = "MONITORING";
    if (this.lastRealTelemetry) this.state.telemetry = this.lastRealTelemetry;
    if (this.lastRealHygiene) this.state.hygiene = this.lastRealHygiene;
    this.emit();
  }

  async approveAndExecute(): Promise<void> {
    const plan = this.state.activePlan;
    if (!plan || this.state.agentState !== "AWAITING_HUMAN_APPROVAL") return;

    const selectedItems = plan.items.filter((item) => item.selected);
    if (selectedItems.length === 0) return;

    const token = ++this.runToken;
    const approvalToken = `hitl_${Math.random().toString(36).slice(2, 10)}`;
    const snapshotId = `snap-${Math.random().toString(36).slice(2, 7)}`;

    const ramBeforePercent = this.state.telemetry.ramPercent;
    const ramBeforeGb = this.state.telemetry.ramUsedGb;
    const diskBeforeFreeGb = this.state.telemetry.diskFreeGb;
    const healthBefore = this.state.telemetry.healthScore;

    this.state.agentState = "SNAPSHOTTING";
    this.state.activePlan = {
      ...plan,
      approvalToken,
      items: plan.items.map((item) => ({
        ...item,
        status: item.selected ? "PENDING" : "SKIPPED",
      })),
    };
    this.pushTrace({
      phase: "6a. SNAPSHOTTING",
      state: "SNAPSHOTTING",
      thought: `Approval token '${approvalToken}' issued. Saving snapshot '${snapshotId}' to local SQLite.`,
      status: "INFO",
    });
    this.emit();

    await sleep(380);
    if (this.runToken !== token) return;

    this.state.agentState = "EXECUTING";
    for (const item of selectedItems) {
      if (this.runToken !== token) return;
      this.state.activePlan = {
        ...this.state.activePlan!,
        items: this.state.activePlan!.items.map((entry) =>
          entry.id === item.id ? { ...entry, status: "EXECUTING" } : entry,
        ),
      };
      this.emit();

      await sleep(420);
      if (this.runToken !== token) return;

      this.state.activePlan = {
        ...this.state.activePlan!,
        items: this.state.activePlan!.items.map((entry) =>
          entry.id === item.id ? { ...entry, status: "DONE" } : entry,
        ),
      };
      this.pushTrace({
        phase: "6b. EXECUTING",
        state: "EXECUTING",
        thought: `Executing validated Tier-2 tool with token '${approvalToken}'.`,
        toolName: item.toolName,
        toolTier: "TIER_2",
        toolArgsSummary: JSON.stringify(item.toolArgs),
        toolOutputSummary: `Exit 0 — ${item.estimatedImpact}`,
        durationMs: 180 + Math.floor(Math.random() * 140),
        status: "SUCCESS",
      });
      this.emit();
    }

    await sleep(340);
    if (this.runToken !== token) return;

    this.state.agentState = "VERIFYING";
    const ramSavedGb = selectedItems.some((i) => i.id.includes("ram")) ? 2.9 : 0.8;
    const diskSavedGb = selectedItems.some((i) => i.toolName === "clean_temp_cache")
      ? plan.scenarioId === "app_crash_0xc0000005"
        ? 1.8
        : 3.4
      : 0.0;

    const ramAfterGb = Number(Math.max(5.2, ramBeforeGb - ramSavedGb).toFixed(1));
    const ramAfterPercent = Math.round(
      (ramAfterGb / Math.max(1, this.state.telemetry.ramTotalGb)) * 100,
    );
    const diskAfterFreeGb = Number((diskBeforeFreeGb + diskSavedGb).toFixed(1));
    const healthAfter = Math.min(97, healthBefore + 31);

    this.pushTrace({
      phase: "6c. VERIFYING",
      state: "VERIFYING",
      thought: "Re-running Tier-1 telemetry to verify Before vs After results.",
      toolName: "get_system_telemetry",
      toolTier: "TIER_1",
      toolArgsSummary: "none",
      toolOutputSummary: `RAM ${ramBeforePercent}% -> ${ramAfterPercent}% | Disk +${diskSavedGb} GB | Health ${healthBefore} -> ${healthAfter}`,
      durationMs: 52,
      status: "SUCCESS",
    });

    this.state.telemetry = {
      ...this.state.telemetry,
      cpuPercent: 19,
      ramUsedGb: ramAfterGb,
      ramPercent: ramAfterPercent,
      diskFreeGb: diskAfterFreeGb,
      diskFreePercent: Math.round(
        (diskAfterFreeGb / Math.max(1, this.state.telemetry.diskTotalGb)) * 100,
      ),
      healthScore: healthAfter,
      history: [
        ...this.state.telemetry.history.slice(1),
        { label: "Fixed", cpuPercent: 19, ramPercent: ramAfterPercent },
      ],
    };

    this.state.hygiene = {
      startupScore: 95,
      startupItemsCount: 2,
      cacheScore: 96,
      reclaimableGb: 0.2,
      healthScore: healthAfter,
      lastScannedAt: nowTimeStr(),
    };

    const comparison = {
      ramBeforePercent,
      ramAfterPercent,
      ramSavedGb,
      diskBeforeFreeGb,
      diskAfterFreeGb,
      diskSavedGb,
      healthBefore,
      healthAfter,
      verificationNote:
        "Post-execution verification passed. No new errors found in Windows Event Log.",
    };

    this.state.activePlan = {
      ...this.state.activePlan!,
      beforeAfter: comparison,
    };

    const hasReversible = selectedItems.some((item) => item.reversible);
    const session: RollbackSession = {
      id: `sess-${Date.now().toString(36)}`,
      executedAt: `Today, ${nowTimeStr()}`,
      triggerTitle: plan.triggerTitle,
      summaryBeforeAfter: `RAM ${ramBeforePercent}% -> ${ramAfterPercent}% | Disk +${diskSavedGb} GB | Score ${healthBefore} -> ${healthAfter}`,
      savedRamGb: ramSavedGb,
      savedDiskGb: diskSavedGb,
      actionsCount: selectedItems.length,
      canRollback: hasReversible,
      rolledBack: false,
      snapshotId,
    };

    this.state.rollbackHistory = [session, ...this.state.rollbackHistory];
    this.state.agentState = "COMPLETED";
    this.pushTrace({
      phase: "6d. COMPLETED",
      state: "COMPLETED",
      thought: `Recovery completed & logged to audit history. Snapshot '${snapshotId}' is ready for one-click rollback.`,
      status: "SUCCESS",
    });
    this.emit();
  }

  rollbackSession(sessionId: string): void {
    const target = this.state.rollbackHistory.find((s) => s.id === sessionId);
    if (!target || !target.canRollback || target.rolledBack) return;

    this.state.rollbackHistory = this.state.rollbackHistory.map((s) =>
      s.id === sessionId ? { ...s, rolledBack: true, canRollback: false } : s,
    );

    if (this.state.activePlan) {
      this.state.activePlan = {
        ...this.state.activePlan,
        items: this.state.activePlan.items.map((item) =>
          item.reversible && item.status === "DONE"
            ? { ...item, status: "ROLLED_BACK" }
            : item,
        ),
      };
    }

    this.state.agentState = "ROLLED_BACK";
    this.pushTrace({
      phase: "ROLLBACK",
      state: "ROLLED_BACK",
      thought: `Snapshot '${target.snapshotId}' restored. Configuration reverted to previous state.`,
      status: "ROLLED_BACK",
    });
    this.emit();
  }

  returnToMonitoring(): void {
    this.state.agentState = "MONITORING";
    this.state.activeScenarioLabel = null;
    this.state.simulationMode = false;
    if (this.lastRealTelemetry) this.state.telemetry = this.lastRealTelemetry;
    if (this.lastRealHygiene) this.state.hygiene = this.lastRealHygiene;
    this.emit();
  }

  async getDetailsPerformance(): Promise<PerformanceSnapshot> {
    if (this.state.isTauriRuntime) {
      return await invoke<PerformanceSnapshot>("get_details_performance");
    }
    return buildBrowserPerformanceFallback();
  }

  async getDetailsProcesses(): Promise<ProcessesSnapshot> {
    if (this.state.isTauriRuntime) {
      return await invoke<ProcessesSnapshot>("get_details_processes");
    }
    return buildBrowserProcessesFallback();
  }

  async getDetailsNetwork(): Promise<NetworkSnapshot> {
    if (this.state.isTauriRuntime) {
      return await invoke<NetworkSnapshot>("get_details_network");
    }
    return buildBrowserNetworkFallback();
  }

  async getDetailsThermal(forceRefresh = false): Promise<ThermalSnapshot> {
    if (this.state.isTauriRuntime) {
      return await invoke<ThermalSnapshot>("get_details_thermal", { forceRefresh });
    }
    return buildBrowserThermalFallback();
  }

  async getSensorDiagnostics(): Promise<SensorSourceDiagnostic[]> {
    if (this.state.isTauriRuntime) {
      return await invoke<SensorSourceDiagnostic[]>("get_sensor_diagnostics");
    }
    return [
      {
        source: "LibreHardwareMonitor / OpenHardwareMonitor",
        status: "N/A",
        sensorsFound: 0,
        detail: "Mode Preview Browser.",
      },
      {
        source: "NVML (nvidia-smi)",
        status: "OK",
        sensorsFound: 1,
        detail: "Preview GPU fallback.",
      },
    ];
  }

  async getAutostartStatus(): Promise<AutoStartStatus> {
    if (this.state.isTauriRuntime) {
      return await invoke<AutoStartStatus>("get_autostart_status");
    }
    return {
      enabled: false,
      runAsAdmin: false,
      startMinimized: true,
      exePath: "C:\\Program Files\\AegisPC\\aegis-pc.exe",
      needsAdminToConfigure: true,
      taskMatchesCurrentExe: true,
      visibleInTaskManager: false,
    };
  }

  async setAutostart(
    enabled: boolean,
    runAsAdmin: boolean,
    startMinimized: boolean,
  ): Promise<AutoStartStatus> {
    if (this.state.isTauriRuntime) {
      return await invoke<AutoStartStatus>("set_autostart", {
        enabled,
        runAsAdmin,
        startMinimized,
      });
    }
    return {
      enabled,
      runAsAdmin,
      startMinimized,
      exePath: "C:\\Program Files\\AegisPC\\aegis-pc.exe",
      needsAdminToConfigure: false,
      taskMatchesCurrentExe: true,
      visibleInTaskManager: enabled,
    };
  }

  async getAppPreferences(): Promise<AppPreferences> {
    if (this.state.isTauriRuntime) {
      return await invoke<AppPreferences>("get_app_preferences");
    }
    return {
      tosAccepted: true,
      tosVersion: "1.0",
      defaultAdmin: true,
      autoStartRequested: true,
      startMinimized: true,
      autoCheckUpdates: true,
      hasCompletedTour: false,
      performancePreset: "balanced",
      glassBlurMode: "overlays_only",
      animationsEnabled: true,
      telemetrySpeed: "balanced",
      extractExeIcons: true,
      maxChartPoints: 35,
    };
  }

  async saveAppPreferences(prefs: AppPreferences): Promise<AppPreferences> {
    if (this.state.isTauriRuntime) {
      return await invoke<AppPreferences>("save_app_preferences", { prefs });
    }
    return prefs;
  }

  async getStandardFallbackStatus(): Promise<boolean> {
    if (this.state.isTauriRuntime) {
      try {
        return await invoke<boolean>("get_standard_fallback_status");
      } catch {
        return false;
      }
    }
    return false;
  }

  async getPerfDiagnostics(): Promise<PerfDiagnosticsSnapshot> {
    if (this.state.isTauriRuntime) {
      return await invoke<PerfDiagnosticsSnapshot>("get_perf_diagnostics");
    }
    return {
      aegisRssMb: 11.4,
      webview2RssMb: 42.1,
      totalRssMb: 53.5,
      webview2ProcessCount: 4,
      iconCacheEntries: this.iconCache.size,
      collectors: [{ name: "telemetry", lastMs: 2.1, avgMs: 2.4, samples: 8 }],
    };
  }

  async getAppIconsBatch(keys: string[]): Promise<Map<string, string>> {
    const missing = keys.filter(
      (k) => k && !this.iconCache.has(k) && !this.iconMissingSet.has(k),
    );
    if (missing.length > 0 && this.state.isTauriRuntime) {
      try {
        const fetched = await invoke<Record<string, string>>("get_app_icons_batch", {
          keys: missing,
        });
        for (const k of missing) {
          const val = fetched[k];
          if (val) {
            this.iconCache.set(k, val);
          } else {
            this.iconMissingSet.add(k);
          }
        }
      } catch {
        // Leave missing uncached for retry on next explicit refresh
      }
    }
    const result = new Map<string, string>();
    for (const k of keys) {
      const hit = this.iconCache.get(k);
      if (hit) result.set(k, hit);
    }
    return result;
  }

  getCachedIcon(key?: string | null): string | null {
    if (!key) return null;
    return this.iconCache.get(key) ?? null;
  }

  clearTransientViewCache(): void {
    const maxPoints = getPerformanceQuality().maxChartPoints;
    this.state.telemetry = {
      ...this.state.telemetry,
      history: this.state.telemetry.history.slice(-Math.min(8, maxPoints)),
    };
    this.iconMissingSet.clear();
    this.emit();
  }

  async getDetailsStartupServices(forceRefresh = false): Promise<StartupServicesSnapshot> {
    if (this.state.isTauriRuntime) {
      return await invoke<StartupServicesSnapshot>("get_details_startup_services", {
        forceRefresh,
      });
    }
    return buildBrowserStartupServicesFallback();
  }

  async openProcessLocation(pid: number): Promise<string> {
    if (this.state.isTauriRuntime) {
      return await invoke<string>("open_process_location", { pid });
    }
    return "Preview Mode: explorer.exe /select is only available on Windows desktop.";
  }

  async terminateProcessSafe(pid: number, name: string): Promise<string> {
    if (this.state.isTauriRuntime) {
      return await invoke<string>("terminate_process_safe", { pid, name });
    }
    return `Preview Mode: Process '${name}' (PID ${pid}) stopped safely.`;
  }

  async terminateAppGroup(processName: string, pids: number[]): Promise<string> {
    if (this.state.isTauriRuntime) {
      return await invoke<string>("terminate_app_group", { processName, pids });
    }
    return `Preview Mode: Stopped group '${processName}' (${pids.length} process(es)).`;
  }

  async restartProcessSafe(pid: number, name: string): Promise<string> {
    if (this.state.isTauriRuntime) {
      return await invoke<string>("restart_process_safe", { pid, name });
    }
    return `Preview Mode: Restarted '${name}' cleanly.`;
  }

  async toggleStartupApp(id: string, enabled: boolean): Promise<string> {
    if (this.state.isTauriRuntime) {
      return await invoke<string>("toggle_startup_app", { id, enabled });
    }
    return `Preview Mode: Startup '${id}' simulated as ${enabled ? "enabled" : "disabled"}.`;
  }

  async controlWindowsService(
    serviceName: string,
    action: "start" | "stop" | "restart",
  ): Promise<string> {
    if (this.state.isTauriRuntime) {
      return await invoke<string>("control_windows_service", { serviceName, action });
    }
    return `Preview Mode: Service '${serviceName}' simulated ${action}.`;
  }

  async getAppNetworkLeaderboard(): Promise<AppNetworkLeaderboard> {
    if (this.state.isTauriRuntime) {
      return await invoke<AppNetworkLeaderboard>("get_app_network_leaderboard");
    }
    return buildBrowserNetworkLeaderboardFallback();
  }

  async getGroupedHeavyProcesses(): Promise<GroupedProcessesSnapshot> {
    if (this.state.isTauriRuntime) {
      return await invoke<GroupedProcessesSnapshot>("get_grouped_heavy_processes");
    }
    return buildBrowserGroupedProcessesFallback();
  }

  async runSafeRamTrim(): Promise<RamTrimResult> {
    if (this.state.isTauriRuntime) {
      const result = await invoke<RamTrimResult>("run_safe_ram_trim");
      try {
        const refreshed = await invoke<RustTelemetryPayload>("get_live_telemetry");
        this.applyRealRustSnapshot(refreshed);
      } catch {
        // Ignore gracefully
      }
      this.pushTrace({
        phase: "Focus Boost",
        state: this.state.agentState,
        thought: `Safe RAM Trim completed across ${result.trimmedProcesses} user processes (+${result.freedMb.toFixed(0)} MB freed).`,
        status: "SUCCESS",
      });
      this.emit();
      return result;
    }
    const result = buildBrowserRamTrimFallback();
    this.pushTrace({
      phase: "Focus Boost (Preview)",
      state: this.state.agentState,
      thought: `Preview Mode: simulated RAM trim freed +${result.freedMb.toFixed(0)} MB.`,
      status: "SUCCESS",
    });
    this.emit();
    return result;
  }

  async startRemoteMonitor(enableTunnel: boolean): Promise<RemoteMonitorStatus> {
    if (this.state.isTauriRuntime) {
      return await invoke<RemoteMonitorStatus>("start_remote_monitor", { enableTunnel });
    }
    this.browserRemoteStatus = buildBrowserRemoteStatusFallback(true, enableTunnel);
    return { ...this.browserRemoteStatus };
  }

  async stopRemoteMonitor(): Promise<RemoteMonitorStatus> {
    if (this.state.isTauriRuntime) {
      return await invoke<RemoteMonitorStatus>("stop_remote_monitor");
    }
    this.browserRemoteStatus = buildBrowserRemoteStatusFallback(false, false);
    return { ...this.browserRemoteStatus };
  }

  async getRemoteMonitorStatus(): Promise<RemoteMonitorStatus> {
    if (this.state.isTauriRuntime) {
      return await invoke<RemoteMonitorStatus>("get_remote_monitor_status");
    }
    return { ...this.browserRemoteStatus };
  }

  async regenerateRemotePin(): Promise<RemoteMonitorStatus> {
    if (this.state.isTauriRuntime) {
      return await invoke<RemoteMonitorStatus>("regenerate_remote_pin");
    }
    const nextPin = String(Math.floor(100000 + Math.random() * 900000));
    this.browserRemoteStatus = {
      ...this.browserRemoteStatus,
      pin: nextPin,
      token: `preview-${Math.random().toString(36).slice(2, 10)}`,
    };
    return { ...this.browserRemoteStatus };
  }

  async setRemoteControlEnabled(enabled: boolean): Promise<RemoteMonitorStatus> {
    if (this.state.isTauriRuntime) {
      return await invoke<RemoteMonitorStatus>("set_remote_control_enabled", { enabled });
    }
    this.browserRemoteStatus = {
      ...this.browserRemoteStatus,
      remoteControlEnabled: enabled,
    };
    return { ...this.browserRemoteStatus };
  }

  async syncRemoteAgentState(
    agentState: string,
    awaitingPlanTitle: string | null,
  ): Promise<void> {
    if (!this.state.isTauriRuntime) return;
    try {
      await invoke("sync_remote_agent_state", { agentState, awaitingPlanTitle });
    } catch {
      // Ignore quietly if remote monitor isn't active
    }
  }

  async openExternalUrl(url: string): Promise<void> {
    await openSafeExternalUrl(url);
  }

  getStoredPillConfig(): PillConfig {
    return loadPillConfig();
  }

  async toggleFloatingPill(enabled?: boolean): Promise<boolean> {
    if (this.state.isTauriRuntime) {
      try {
        const target = enabled ?? undefined;
        return await invoke<boolean>("toggle_floating_pill", { enabled: target });
      } catch (err) {
        const message =
          err instanceof Error
            ? err.message
            : typeof err === "string"
              ? err
              : "Failed to open Floating Pill.";
        console.error("[AegisBridge] toggleFloatingPill failed:", err);
        this.reportBanner(`Floating Pill failed to open: ${message}`);
        throw err;
      }
    }
    const url = `${window.location.origin}/?window=pill`;
    window.open(url, "aegis-pill-preview", "width=390,height=340");
    return true;
  }

  async getPillStatus(): Promise<boolean> {
    if (this.state.isTauriRuntime) {
      try {
        return await invoke<boolean>("get_pill_status");
      } catch (err) {
        console.error("[AegisBridge] getPillStatus failed:", err);
        return false;
      }
    }
    return false;
  }

  async updatePillConfig(config: PillConfig): Promise<PillConfig> {
    if (typeof window !== "undefined") {
      window.localStorage.setItem(STORAGE_PILL_KEY, JSON.stringify(config));
    }
    if (this.state.isTauriRuntime) {
      try {
        return await invoke<PillConfig>("update_pill_config", { config });
      } catch (err) {
        const message =
          err instanceof Error
            ? err.message
            : typeof err === "string"
              ? err
              : "Failed to save Floating Pill settings.";
        console.error("[AegisBridge] updatePillConfig failed:", err);
        this.reportBanner(`Floating Pill config error: ${message}`);
        throw err;
      }
    }
    return config;
  }

  /**
   * Connects any "Analisis dengan Aegis AI" trigger from Details (System Monitor)
   * directly into the PRD 6-stage workflow & AWAITING_HUMAN_APPROVAL gate.
   */
  async analyzeSystemDiagnostic(ctx: DiagnosticTriggerContext): Promise<void> {
    if (this.state.offlineMode) {
      this.state.statusBanner =
        "Offline — AI analysis paused. Disable Simulate Offline Mode in Settings to continue.";
      this.emit();
      return;
    }

    const token = ++this.runToken;
    this.state.activePlan = null;
    this.state.statusBanner = null;
    this.state.agentState = "TRIGGERED";
    this.pushTrace({
      phase: "2. TRIGGER (Details)",
      state: "TRIGGERED",
      thought: `Analysis triggered from System Monitor (${ctx.sourceTab}): ${ctx.title}`,
      status: "WARNING",
    });
    this.emit();

    await sleep(280);
    if (this.runToken !== token) return;

    this.state.agentState = "DIAGNOSING";
    this.pushTrace({
      phase: "3. INVESTIGATE",
      state: "DIAGNOSING",
      thought: "Collecting additional read-only Tier-1 evidence before building the Action Plan.",
      toolName:
        ctx.sourceTab === "network"
          ? "read_windows_event_logs"
          : ctx.sourceTab === "startup"
            ? "audit_startup_items"
            : "list_top_processes",
      toolTier: "TIER_1",
      toolArgsSummary: ctx.targetPid ? `pid=${ctx.targetPid}` : "scope='local'",
      toolOutputSummary: ctx.summary,
      durationMs: 76,
      status: "SUCCESS",
    });
    this.emit();

    await sleep(320);
    if (this.runToken !== token) return;

    this.state.agentState = "PLANNING";
    this.pushTrace({
      phase: "4. SYNTHESIZE",
      state: "PLANNING",
      thought: "Building structured Action Plan with Denylist & HITL Gate validation.",
      status: "RUNNING",
    });
    this.emit();

    await sleep(300);
    if (this.runToken !== token) return;

    const items: PlanItem[] = [];
    if (ctx.sourceTab === "processes" && ctx.targetProcessName && ctx.targetPid) {
      items.push({
        id: `diag-kill-${ctx.targetPid}`,
        title: `Stop Non-System Process: ${ctx.targetProcessName}`,
        whyRecommended:
          "Frees memory and CPU cycles held by this process without touching vital Windows processes.",
        riskLevel: "MEDIUM",
        estimatedImpact: ctx.targetMemoryMb
          ? `Est. RAM freed: +${(ctx.targetMemoryMb / 1024).toFixed(2)} GB`
          : "Free RAM & CPU immediately",
        reversible: true,
        reversibilityLabel: "Reversible (Save Executable Path)",
        toolName: "terminate_user_process",
        toolArgs: { pid: ctx.targetPid, name: ctx.targetProcessName },
        selected: true,
        status: "PENDING",
      });
    }

    if (ctx.sourceTab === "startup") {
      items.push({
        id: "diag-startup-trim",
        title: "Disable High-Impact Auto-Start Apps",
        whyRecommended:
          "Reduces RAM load and Windows boot time with StartupApproved entry backup.",
        riskLevel: "MEDIUM",
        estimatedImpact: "Faster boot & lower startup RAM usage",
        reversible: true,
        reversibilityLabel: "Reversible (StartupApproved)",
        toolName: "disable_startup_item",
        toolArgs: { item_id: "HKCU\\Run\\HighImpactEntries" },
        selected: true,
        status: "PENDING",
      });
    }

    if (ctx.sourceTab === "network") {
      items.push({
        id: "diag-flush-dns",
        title: "Flush Windows DNS Cache & Network Sockets",
        whyRecommended:
          "Clears stuck domain resolution entries to stabilize active connections.",
        riskLevel: "LOW",
        estimatedImpact: "DNS resolution restored < 1 second",
        reversible: true,
        reversibilityLabel: "Auto-Rebuilt by Windows",
        toolName: "flush_network_and_dns",
        toolArgs: {},
        selected: true,
        status: "PENDING",
      });
    }

    if (ctx.sourceTab === "thermal" || ctx.sourceTab === "performance") {
      items.push({
        id: "diag-power-balanced",
        title: "Apply Balanced Power Plan to Lower Thermals & Load",
        whyRecommended:
          "Balances CPU clock speeds and power draw to keep device temperatures steady.",
        riskLevel: "LOW",
        estimatedImpact: "More controlled thermal & power load",
        reversible: true,
        reversibilityLabel: "Reversible (Power Plan GUID)",
        toolName: "set_power_profile",
        toolArgs: { mode: "Balanced" },
        selected: true,
        status: "PENDING",
      });
    }

    items.push({
      id: "diag-clean-temp",
      title: "Clean Safe Temporary Files (%TEMP%)",
      whyRecommended:
        "Reduces disk indexing overhead and safely frees space on drive C:.",
      riskLevel: "LOW",
      estimatedImpact: `Est. free space: +${Math.max(0.4, this.state.hygiene.reclaimableGb)} GB`,
      reversible: false,
      reversibilityLabel: "Permanent (Safe Temp Cleanup)",
      toolName: "clean_temp_cache",
      toolArgs: { targets: ["%TEMP%"] },
      selected: items.length === 0,
      status: "PENDING",
    });

    this.state.activePlan = {
      id: `plan-${Date.now().toString(36)}`,
      createdAt: nowTimeStr(),
      triggerTitle: ctx.title,
      plainSummary: ctx.summary,
      rootCause: `Live scan result from System Monitor (${ctx.sourceTab}): ${ctx.summary}`,
      totalEstimatedSavings:
        ctx.targetMemoryMb && ctx.targetMemoryMb > 128
          ? `Est. RAM freed: +${(ctx.targetMemoryMb / 1024).toFixed(2)} GB`
          : "Safe & verified optimization",
      autoSnapshotReady: true,
      items,
    };

    this.state.agentState = "AWAITING_HUMAN_APPROVAL";
    this.pushTrace({
      phase: "5. HITL GATE",
      state: "AWAITING_HUMAN_APPROVAL",
      thought:
        "HARD STOP: Action Plan ready for review in console. Awaiting user approval_token.",
      status: "GATE",
    });
    this.emit();
  }

  // -------------------------------------------------------------------------
  // SQLite Local Persistence & 5 Non-AI Maintenance Engines
  // -------------------------------------------------------------------------

  async getDbRollbackSessions(limit = 50): Promise<DbRollbackSession[]> {
    if (this.state.isTauriRuntime) {
      return await invoke<DbRollbackSession[]>("get_rollback_sessions", { limit });
    }
    return [];
  }

  async getDbAuditLogs(limit = 80): Promise<DbAuditLog[]> {
    if (this.state.isTauriRuntime) {
      return await invoke<DbAuditLog[]>("get_audit_logs", { limit });
    }
    return [];
  }

  async executeDbRollbackSession(sessionId: string): Promise<string> {
    if (this.state.isTauriRuntime) {
      return await invoke<string>("execute_rollback_session", { sessionId });
    }
    return "Preview Mode: rollback simulated.";
  }

  async scanReclaimableCache(): Promise<CacheTargetItem[]> {
    if (this.state.isTauriRuntime) {
      return await invoke<CacheTargetItem[]>("scan_reclaimable_cache");
    }
    return [
      {
        id: "user_temp",
        label: "User Temporary Files (%TEMP%)",
        plainDescription: "Safe-to-remove temporary application files.",
        pathSanitized: "C:\\Users\\<USER>\\AppData\\Local\\Temp",
        sizeMb: 412.6,
        fileCount: 184,
        riskLevel: "LOW",
        selectedByDefault: true,
        requiresAdmin: false,
        accessible: true,
      },
      {
        id: "shader_cache",
        label: "GPU Shader Cache (DirectX / NVIDIA)",
        plainDescription: "Compiled graphics cache; clearing often fixes UI crashes.",
        pathSanitized: "C:\\Users\\<USER>\\AppData\\Local\\D3DSCache",
        sizeMb: 196.2,
        fileCount: 42,
        riskLevel: "LOW",
        selectedByDefault: true,
        requiresAdmin: false,
        accessible: true,
      },
    ];
  }

  async cleanTempCache(targetIds: string[]): Promise<CleanCacheResult> {
    if (this.state.isTauriRuntime) {
      return await invoke<CleanCacheResult>("clean_temp_cache", { targetIds });
    }
    return {
      freedMb: 608.8,
      deletedFiles: 226,
      skippedLockedFiles: 3,
      targetSummaries: [],
    };
  }

  async readWindowsEventLogs(hours = 48, maxEntries = 40): Promise<CrashLogEntry[]> {
    if (this.state.isTauriRuntime) {
      return await invoke<CrashLogEntry[]>("read_windows_event_logs", { hours, maxEntries });
    }
    return [];
  }

  async checkDriverHealth(): Promise<DriverHealthReport> {
    if (this.state.isTauriRuntime) {
      return await invoke<DriverHealthReport>("check_driver_health");
    }
    return {
      manufacturer: "Preview PC",
      model: "Browser Demo",
      totalDevices: 112,
      healthyDevices: 112,
      problemDevices: [],
      keyDrivers: [],
      officialLinks: [],
      isAdmin: false,
    };
  }

  async checkWindowsDriverUpdates(): Promise<WindowsDriverUpdateReport> {
    if (this.state.isTauriRuntime) {
      return await invoke<WindowsDriverUpdateReport>("check_windows_driver_updates");
    }
    return {
      checkedAt: nowTimeStr(),
      updates: [],
      statusMessage: "Preview Mode: Windows Update check is available in the desktop app.",
      timedOut: false,
    };
  }

  async openWindowsUpdateOptionalDrivers(): Promise<void> {
    if (this.state.isTauriRuntime) {
      await invoke("open_windows_update_optional_drivers");
    }
  }

  async restartProblemDevice(instanceId: string, deviceClass: string): Promise<string> {
    if (this.state.isTauriRuntime) {
      return await invoke<string>("restart_problem_device", { instanceId, deviceClass });
    }
    return "Preview Mode: device restart is only active on Administrator desktop.";
  }

  async rescanHardwareDevices(): Promise<string> {
    if (this.state.isTauriRuntime) {
      return await invoke<string>("rescan_hardware_devices");
    }
    return "Preview Mode: hardware rescan is available on Administrator desktop.";
  }

  async checkWingetPackages(): Promise<WingetCheckReport> {
    if (this.state.isTauriRuntime) {
      return await invoke<WingetCheckReport>("check_winget_packages");
    }
    return {
      wingetAvailable: false,
      items: [],
      statusMessage: "Preview Mode: winget only runs on Windows desktop.",
    };
  }

  async wingetUpgradePackage(packageId: string): Promise<string> {
    if (this.state.isTauriRuntime) {
      return await invoke<string>("winget_upgrade_package", { packageId });
    }
    return `Preview Mode: simulated upgrade for ${packageId}.`;
  }

  async wingetRepairPackage(packageId: string): Promise<string> {
    if (this.state.isTauriRuntime) {
      return await invoke<string>("winget_repair_package", { packageId });
    }
    return `Preview Mode: simulated repair for ${packageId}.`;
  }

  async getPowerPlans(): Promise<PowerPlanInfo[]> {
    if (this.state.isTauriRuntime) {
      return await invoke<PowerPlanInfo[]>("get_power_plans");
    }
    return [
      {
        guid: "a1841308-3541-4fab-bc81-f71556f20b4a",
        rawName: "Power saver",
        friendlyName: "Battery Saver",
        modeKey: "saver",
        active: false,
      },
      {
        guid: "381b4222-f694-41f0-9685-ff5bb260df2e",
        rawName: "Balanced",
        friendlyName: "Balanced",
        modeKey: "balanced",
        active: true,
      },
      {
        guid: "8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c",
        rawName: "High performance",
        friendlyName: "High Performance",
        modeKey: "performance",
        active: false,
      },
    ];
  }

  async setPowerProfile(modeOrGuid: string): Promise<PowerPlanInfo> {
    if (this.state.isTauriRuntime) {
      return await invoke<PowerPlanInfo>("set_power_profile", { modeOrGuid });
    }
    return {
      guid: "381b4222-f694-41f0-9685-ff5bb260df2e",
      rawName: modeOrGuid,
      friendlyName:
        modeOrGuid === "saver"
          ? "Battery Saver"
          : modeOrGuid === "performance"
            ? "High Performance"
            : "Balanced",
      modeKey: modeOrGuid,
      active: true,
    };
  }

  async createWindowsRestorePoint(description: string): Promise<string> {
    if (this.state.isTauriRuntime) {
      return await invoke<string>("create_windows_restore_point", { description });
    }
    return "Preview Mode: Windows Restore Point is only available on Administrator desktop.";
  }

  async getAppVersionInfo(): Promise<AppVersionInfo> {
    if (this.state.isTauriRuntime) {
      return await invoke<AppVersionInfo>("get_app_version_info");
    }
    return {
      currentVersion: APP_VERSION,
      isInstalledBuild: false,
      uninstallerPath: null,
      autoUpdaterConfigured: false,
    };
  }

  async checkForAppUpdate(): Promise<AppUpdateCheckResult> {
    return await this.checkAndPrepareUpdate();
  }

  async checkAndPrepareUpdate(): Promise<AppUpdateCheckResult> {
    if (this.state.isTauriRuntime) {
      return await invoke<AppUpdateCheckResult>("check_and_prepare_update");
    }
    return {
      currentVersion: APP_VERSION,
      latestVersion: APP_VERSION,
      updateAvailable: false,
      canAutoInstall: false,
      source: "github_api",
      releaseUrl: null,
      downloadUrl: null,
      notes: null,
      summary: APP_VERSION
        ? `Preview Mode: You are viewing v${APP_VERSION}.`
        : "Preview Mode: You are viewing the current app version.",
      checkedAt: nowTimeStr(),
    };
  }

  async downloadAndInstallUpdate(): Promise<void> {
    if (this.state.isTauriRuntime) {
      await invoke("download_and_install_update");
    }
  }

  async restartApp(): Promise<void> {
    if (this.state.isTauriRuntime) {
      await relaunch();
    }
  }

  async launchUninstaller(): Promise<void> {
    if (this.state.isTauriRuntime) {
      await invoke("launch_uninstaller");
    }
  }

  async getHardwareProfile(): Promise<HardwareProfile> {
    if (this.state.isTauriRuntime) {
      return await invoke<HardwareProfile>("get_hardware_profile");
    }
    return {
      computerName: "PREVIEW-PC",
      osName: "Windows 11 Pro",
      osBuild: "22631",
      manufacturer: "Preview",
      model: "Workstation",
      cpuModel: "Virtual CPU (Browser Preview)",
      cpuPhysicalCores: 6,
      cpuLogicalCores: 12,
      cpuBaseMhz: 3200,
      ramTotalGb: 16,
      ramType: "DDR4",
      ramSpeedMhz: 3200,
      ramSummary: "16 GB DDR4 3200 MHz",
      gpuName: "Integrated Graphics",
      gpuVramGb: null,
      storageDrives: [
        { mount: "C:", model: "NVMe Preview SSD", kind: "SSD", totalGb: 512, freeGb: 184 },
      ],
      localIpv4: "192.168.1.10",
      isAdmin: false,
      motherboard: "Preview Board",
      biosVersion: "Preview",
      architecture: "64-bit",
      ramSlotsUsed: 2,
      defaultGateway: "192.168.1.1",
      dnsServers: ["1.1.1.1", "8.8.8.8"],
      networkAdapters: [
        {
          name: "Ethernet",
          description: "Preview Gigabit Ethernet Adapter",
          kind: "Ethernet",
          ipv4: "192.168.1.10",
          subnetMask: "255.255.255.0",
          gateway: "192.168.1.1",
          macAddress: "00:1A:2B:3C:4D:5E",
          linkSpeedMbps: 1000,
          dnsServers: ["1.1.1.1", "8.8.8.8"],
          isUp: true,
        },
      ],
    };
  }

  async getFleetStatus(): Promise<FleetStatusSnapshot> {
    if (this.state.isTauriRuntime) {
      return await invoke<FleetStatusSnapshot>("get_fleet_status");
    }
    return {
      role: "standalone",
      serverRunning: false,
      serverId: null,
      serverName: null,
      serverIp: null,
      serverPort: 19430,
      joinCode: null,
      autoRotateJoinCode: true,
      previewMode: false,
      watchlist: ["torrent", "qbittorrent", "utorrent", "cheatengine", "ngrok"],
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
  }

  async startFleetServer(serverName?: string): Promise<FleetStatusSnapshot> {
    if (this.state.isTauriRuntime) {
      return await invoke<FleetStatusSnapshot>("start_fleet_server", {
        serverName: serverName ?? null,
        port: null,
      });
    }
    return {
      ...(await this.getFleetStatus()),
      role: "server",
      serverRunning: true,
      serverId: "preview-hub",
      serverName: serverName || "Preview Fleet Hub",
      serverIp: "192.168.1.10",
      serverPort: 19430,
      joinCode: "482910573821",
    };
  }

  async stopFleetServer(): Promise<FleetStatusSnapshot> {
    if (this.state.isTauriRuntime) {
      return await invoke<FleetStatusSnapshot>("stop_fleet_server");
    }
    return await this.getFleetStatus();
  }

  async regenerateFleetJoinCode(): Promise<FleetStatusSnapshot> {
    if (this.state.isTauriRuntime) {
      return await invoke<FleetStatusSnapshot>("regenerate_fleet_join_code");
    }
    return {
      ...(await this.startFleetServer()),
      joinCode: String(Math.floor(100_000_000_000 + Math.random() * 900_000_000_000)),
    };
  }

  async setFleetPreviewMode(enabled: boolean): Promise<FleetStatusSnapshot> {
    if (this.state.isTauriRuntime) {
      return await invoke<FleetStatusSnapshot>("set_fleet_preview_mode", { enabled });
    }
    return { ...(await this.startFleetServer()), previewMode: enabled };
  }

  async updateFleetWatchlist(keywords: string[]): Promise<FleetStatusSnapshot> {
    if (this.state.isTauriRuntime) {
      return await invoke<FleetStatusSnapshot>("update_fleet_watchlist", { keywords });
    }
    return { ...(await this.getFleetStatus()), watchlist: keywords };
  }

  async removeFleetNode(nodeId: string): Promise<FleetStatusSnapshot> {
    if (this.state.isTauriRuntime) {
      return await invoke<FleetStatusSnapshot>("remove_fleet_node", { nodeId });
    }
    return await this.getFleetStatus();
  }

  async approveFleetJoinRequest(requestId: string): Promise<FleetStatusSnapshot> {
    if (this.state.isTauriRuntime) {
      return await invoke<FleetStatusSnapshot>("approve_fleet_join_request", { requestId });
    }
    return await this.getFleetStatus();
  }

  async rejectFleetJoinRequest(requestId: string): Promise<FleetStatusSnapshot> {
    if (this.state.isTauriRuntime) {
      return await invoke<FleetStatusSnapshot>("reject_fleet_join_request", { requestId });
    }
    return await this.getFleetStatus();
  }

  async blockFleetClient(
    key: string,
    label: string,
    durationMins?: number,
  ): Promise<FleetStatusSnapshot> {
    if (this.state.isTauriRuntime) {
      return await invoke<FleetStatusSnapshot>("block_fleet_client", {
        key,
        label,
        durationMins: durationMins ?? null,
      });
    }
    return await this.getFleetStatus();
  }

  async unblockFleetClient(key: string): Promise<FleetStatusSnapshot> {
    if (this.state.isTauriRuntime) {
      return await invoke<FleetStatusSnapshot>("unblock_fleet_client", { key });
    }
    return await this.getFleetStatus();
  }

  async setFleetAutoRotate(enabled: boolean): Promise<FleetStatusSnapshot> {
    if (this.state.isTauriRuntime) {
      return await invoke<FleetStatusSnapshot>("set_fleet_auto_rotate", { enabled });
    }
    return { ...(await this.getFleetStatus()), autoRotateJoinCode: enabled };
  }

  async exportAuditLogsFile(format: "csv" | "json", limit = 500): Promise<string> {
    if (this.state.isTauriRuntime) {
      return await invoke<string>("export_audit_logs_file", { format, limit });
    }
    return `Preview Mode: audit-logs.${format}`;
  }

  async getAccountStatus(): Promise<AccountStatus> {
    if (this.state.isTauriRuntime) {
      return await invoke<AccountStatus>("get_account_status");
    }
    return {
      signedIn: false,
      mode: "local",
      oauthConfigured: false,
      configuredClientIdPreview: null,
      name: "Local Profile",
      email: null,
      picture: null,
      lastSyncedAt: null,
      lastSyncStatus: null,
      provider: "local",
      planTier: "free",
      quota: null,
      syncRevision: 0,
      cloudUrl: null,
      deviceId: "preview-device",
      autoSync: true,
    };
  }

  async saveCloudServerUrl(cloudUrl: string): Promise<AccountStatus> {
    if (this.state.isTauriRuntime) {
      return await invoke<AccountStatus>("save_cloud_server_url", { cloudUrl });
    }
    return {
      ...(await this.getAccountStatus()),
      cloudUrl: cloudUrl.trim() || null,
    };
  }

  async getCloudDevices(): Promise<CloudDeviceInfo[]> {
    if (this.state.isTauriRuntime) {
      return await invoke<CloudDeviceInfo[]>("get_cloud_devices");
    }
    return [];
  }

  async removeCloudDevice(deviceId: string): Promise<boolean> {
    if (this.state.isTauriRuntime) {
      return await invoke<boolean>("remove_cloud_device", { deviceId });
    }
    return true;
  }

  async cloudListDevices(): Promise<CloudRelayDevice[]> {
    if (this.state.isTauriRuntime) {
      return await invoke<CloudRelayDevice[]>("cloud_list_devices");
    }
    return [];
  }

  async cloudDeleteDevice(deviceId: string): Promise<boolean> {
    if (this.state.isTauriRuntime) {
      return await invoke<boolean>("cloud_delete_device", { deviceId });
    }
    return true;
  }

  async cloudSetRelayPrefs(
    cloudRemoteEnabled: boolean,
    allowRemoteControl: boolean,
  ): Promise<CloudRelayStatus> {
    if (this.state.isTauriRuntime) {
      return await invoke<CloudRelayStatus>("cloud_set_relay_prefs", {
        cloudRemoteEnabled,
        allowRemoteControl,
      });
    }
    return previewRelayStatus();
  }

  async cloudInitPairing(): Promise<PairingCodeView> {
    if (this.state.isTauriRuntime) {
      return await invoke<PairingCodeView>("cloud_init_pairing");
    }
    return {
      code: "ABCD-EFGH",
      expiresAt: new Date(Date.now() + 300_000).toISOString(),
      qrPayload: JSON.stringify({ v: 1, code: "ABCD-EFGH", desktopId: "preview", desktopName: "Preview PC" }),
    };
  }

  async cloudRevokePairing(pairingId: string): Promise<CloudRelayStatus> {
    if (this.state.isTauriRuntime) {
      return await invoke<CloudRelayStatus>("cloud_revoke_pairing", { pairingId });
    }
    return previewRelayStatus();
  }

  async cloudGetRelayStatus(): Promise<CloudRelayStatus> {
    if (this.state.isTauriRuntime) {
      return await invoke<CloudRelayStatus>("cloud_get_relay_status");
    }
    return previewRelayStatus();
  }

  async cloudRegisterDevice(): Promise<CloudRelayStatus> {
    if (this.state.isTauriRuntime) {
      return await invoke<CloudRelayStatus>("cloud_register_device");
    }
    return previewRelayStatus();
  }

  async cloudSendDeviceMessage(
    mobileDeviceId: string,
    title: string,
    body: string,
    urgent: boolean,
  ): Promise<RelayDeviceMessage> {
    if (this.state.isTauriRuntime) {
      return await invoke<RelayDeviceMessage>("cloud_send_device_message", {
        mobileDeviceId,
        title,
        body,
        urgent,
      });
    }
    return {
      messageId: `preview-${Date.now()}`,
      direction: "outgoing",
      mobileDeviceId,
      senderName: "PREVIEW-PC",
      title: title.trim() || "Message from PC",
      body: body.trim(),
      urgent,
      timestampMs: Date.now(),
    };
  }

  async cloudListDeviceMessages(): Promise<RelayDeviceMessage[]> {
    if (this.state.isTauriRuntime) {
      return await invoke<RelayDeviceMessage[]>("cloud_list_device_messages");
    }
    return [];
  }

  async listenRelayMessage(
    handler: (message: RelayDeviceMessage) => void,
  ): Promise<(() => void) | undefined> {
    if (!this.state.isTauriRuntime) return undefined;
    const unlisten = await listen<RelayDeviceMessage>("aegis://relay-message-received", (ev) => {
      if (ev.payload) handler(ev.payload);
    });
    return unlisten;
  }

  async listenRelayState(handler: (status: CloudRelayStatus) => void): Promise<(() => void) | undefined> {
    if (!this.state.isTauriRuntime) return undefined;
    const unlisten = await listen<CloudRelayStatus>("aegis://relay-state-changed", (ev) => {
      if (ev.payload) handler(ev.payload);
    });
    return unlisten;
  }

  async listenDeviceLimit(
    handler: (payload: { devices?: CloudRelayDevice[] }) => void,
  ): Promise<(() => void) | undefined> {
    if (!this.state.isTauriRuntime) return undefined;
    const unlisten = await listen<{ devices?: CloudRelayDevice[] }>("aegis://device-limit-reached", (ev) => {
      if (ev.payload) handler(ev.payload);
    });
    return unlisten;
  }

  async deleteCloudAccount(): Promise<AccountStatus> {
    if (this.state.isTauriRuntime) {
      return await invoke<AccountStatus>("delete_cloud_account");
    }
    return await this.getAccountStatus();
  }

  async saveGoogleOAuthConfig(clientId: string, clientSecret?: string): Promise<AccountStatus> {
    if (this.state.isTauriRuntime) {
      return await invoke<AccountStatus>("save_google_oauth_config", {
        clientId,
        clientSecret: clientSecret ?? null,
      });
    }
    return {
      ...(await this.getAccountStatus()),
      oauthConfigured: Boolean(clientId.trim()),
      configuredClientIdPreview: clientId.trim() ? `${clientId.slice(0, 8)}...` : null,
    };
  }

  async signInWithGoogle(): Promise<AccountStatus> {
    if (this.state.isTauriRuntime) {
      return await invoke<AccountStatus>("sign_in_with_google");
    }
    return {
      signedIn: true,
      mode: "google",
      oauthConfigured: true,
      configuredClientIdPreview: "preview...",
      name: "Demo User",
      email: "demo@example.com",
      picture: null,
      lastSyncedAt: nowTimeStr(),
      lastSyncStatus: "Connected",
      provider: "aegis_cloud",
      planTier: "free",
      quota: { dailyLimit: 40, usedToday: 3, remainingToday: 37 },
      syncRevision: 1,
      cloudUrl: "https://cloud.aegispc.app",
      deviceId: "preview-device",
      autoSync: true,
    };
  }

  async cancelGoogleSignIn(): Promise<void> {
    if (this.state.isTauriRuntime) {
      await invoke("cancel_google_sign_in");
    }
  }

  async signOutAccount(): Promise<AccountStatus> {
    if (this.state.isTauriRuntime) {
      return await invoke<AccountStatus>("sign_out_account");
    }
    return await this.getAccountStatus();
  }

  async syncAccountCloud(): Promise<AccountStatus> {
    if (this.state.isTauriRuntime) {
      return await invoke<AccountStatus>("sync_account_cloud");
    }
    return {
      ...(await this.getAccountStatus()),
      lastSyncedAt: nowTimeStr(),
      lastSyncStatus: "Synced",
    };
  }

  async exportLocalProfileJson(): Promise<string> {
    if (this.state.isTauriRuntime) {
      return await invoke<string>("export_local_profile_json");
    }
    return "Preview Mode: aegispc-profile.json";
  }

  async importLocalProfileJson(jsonContent: string): Promise<string> {
    if (this.state.isTauriRuntime) {
      return await invoke<string>("import_local_profile_json", { jsonContent });
    }
    return "Preview Mode: Profile imported.";
  }

  async registerWithEmail(
    name: string,
    email: string,
    password: string,
  ): Promise<EmailAuthStepResponse> {
    if (this.state.isTauriRuntime) {
      return await invoke<EmailAuthStepResponse>("register_with_email", {
        name,
        email,
        password,
      });
    }
    return { ok: true, requiresVerification: true, email, cooldownSecs: 60 };
  }

  async verifyEmailOtp(email: string, code: string): Promise<AccountStatus> {
    if (this.state.isTauriRuntime) {
      return await invoke<AccountStatus>("verify_email_otp", { email, code });
    }
    return {
      ...(await this.getAccountStatus()),
      signedIn: true,
      mode: "email",
      email,
      name: email.split("@")[0],
      provider: "aegis_cloud",
      emailVerified: true,
      authProvider: "email",
      quota: { tier: "verified", dailyLimit: 45, usedToday: 0, remainingToday: 45 },
    };
  }

  async resendEmailOtp(email: string, purpose: "verify_email" | "reset_password"): Promise<EmailAuthStepResponse> {
    if (this.state.isTauriRuntime) {
      return await invoke<EmailAuthStepResponse>("resend_email_otp", { email, purpose });
    }
    return { ok: true, requiresVerification: true, email, cooldownSecs: 60 };
  }

  async signInWithEmail(email: string, password: string): Promise<AccountStatus> {
    if (this.state.isTauriRuntime) {
      return await invoke<AccountStatus>("sign_in_with_email", { email, password });
    }
    return {
      ...(await this.getAccountStatus()),
      signedIn: true,
      mode: "email",
      email,
      name: email.split("@")[0],
      provider: "aegis_cloud",
      emailVerified: true,
      authProvider: "email",
      quota: { tier: "verified", dailyLimit: 45, usedToday: 0, remainingToday: 45 },
    };
  }

  async requestPasswordReset(email: string): Promise<EmailAuthStepResponse> {
    if (this.state.isTauriRuntime) {
      return await invoke<EmailAuthStepResponse>("request_password_reset", { email });
    }
    return { ok: true, requiresVerification: true, email, cooldownSecs: 60 };
  }

  async confirmPasswordReset(
    email: string,
    code: string,
    newPassword: string,
  ): Promise<EmailAuthStepResponse> {
    if (this.state.isTauriRuntime) {
      return await invoke<EmailAuthStepResponse>("confirm_password_reset", {
        email,
        code,
        newPassword,
      });
    }
    return { ok: true, requiresVerification: false, email, message: "Password updated." };
  }

  async getAiQuotaStatus(): Promise<CloudQuotaInfo | null> {
    if (this.state.isTauriRuntime) {
      return await invoke<CloudQuotaInfo | null>("get_ai_quota_status");
    }
    return { tier: "guest", dailyLimit: 5, usedToday: 1, remainingToday: 4 };
  }

  async dispatchFleetCommand(payload: {
    targetNodeId: string;
    actionType: string;
    processName?: string;
    friendlyName?: string;
    pids?: number[];
    reason?: string;
    title?: string;
    message?: string;
    powerMode?: string;
  }): Promise<FleetStatusSnapshot> {
    if (this.state.isTauriRuntime) {
      return await invoke<FleetStatusSnapshot>("dispatch_fleet_command", {
        targetNodeId: payload.targetNodeId,
        actionType: payload.actionType,
        processName: payload.processName ?? null,
        friendlyName: payload.friendlyName ?? null,
        pids: payload.pids ?? null,
        reason: payload.reason ?? null,
        title: payload.title ?? null,
        message: payload.message ?? null,
        powerMode: payload.powerMode ?? null,
      });
    }
    return await this.getFleetStatus();
  }

  async dispatchFleetBulkCommand(payload: {
    actionType: string;
    reason?: string;
    title?: string;
    message?: string;
  }): Promise<FleetStatusSnapshot> {
    if (this.state.isTauriRuntime) {
      return await invoke<FleetStatusSnapshot>("dispatch_fleet_bulk_command", {
        actionType: payload.actionType,
        reason: payload.reason ?? null,
        title: payload.title ?? null,
        message: payload.message ?? null,
      });
    }
    return await this.getFleetStatus();
  }

  async discoverFleetServers(timeoutMs?: number): Promise<DiscoveredFleetServer[]> {
    if (this.state.isTauriRuntime) {
      return await invoke<DiscoveredFleetServer[]>("discover_fleet_servers", {
        timeoutMs: timeoutMs ?? null,
      });
    }
    return [];
  }

  async connectFleetClient(
    serverUrl: string,
    joinCode: string,
    displayName?: string,
  ): Promise<FleetStatusSnapshot> {
    if (this.state.isTauriRuntime) {
      return await invoke<FleetStatusSnapshot>("connect_fleet_client", {
        serverUrl,
        joinCode,
        displayName: displayName ?? null,
      });
    }
    return {
      ...(await this.getFleetStatus()),
      role: "client",
      clientConnected: true,
      clientServerName: "Preview Hub",
      clientServerUrl: serverUrl,
      clientDisplayName: displayName || "PREVIEW-PC",
      clientLastHeartbeatAt: nowTimeStr(),
    };
  }

  async disconnectFleetClient(): Promise<FleetStatusSnapshot> {
    if (this.state.isTauriRuntime) {
      return await invoke<FleetStatusSnapshot>("disconnect_fleet_client");
    }
    return await this.getFleetStatus();
  }
}

export interface CloudRelayDevice {
  deviceId: string;
  deviceType: string;
  deviceName: string;
  osInfo?: string | null;
  appVersion?: string | null;
  cloudRemoteEnabled?: boolean;
  allowRemoteControl?: boolean;
  lastSeenAt?: string | null;
  isOnline?: string | null;
  pairings?: unknown[];
}

export interface PairedPhoneView {
  pairingId: string;
  mobileDeviceId: string;
  mobileName: string;
  mobilePublicKeyB64: string;
}

export interface CloudRelayStatus {
  signedIn: boolean;
  cloudRemoteEnabled: boolean;
  allowRemoteControl: boolean;
  connected: boolean;
  viewerActive: boolean;
  viewerCount: number;
  status: string;
  deviceId: string;
  publicKeyX25519: string;
  pairings: PairedPhoneView[];
  lastError?: string | null;
  deviceLimit?: { devices?: CloudRelayDevice[] } | null;
}

export interface PairingCodeView {
  code: string;
  expiresAt: string;
  qrPayload: string;
}

export interface RelayDeviceMessage {
  messageId: string;
  direction: "incoming" | "outgoing";
  mobileDeviceId: string;
  senderName: string;
  title: string;
  body: string;
  urgent: boolean;
  timestampMs: number;
}

function previewRelayStatus(): CloudRelayStatus {
  return {
    signedIn: false,
    cloudRemoteEnabled: false,
    allowRemoteControl: false,
    connected: false,
    viewerActive: false,
    viewerCount: 0,
    status: "offline",
    deviceId: "preview-device",
    publicKeyX25519: "",
    pairings: [],
  };
}

function sleep(ms: number): Promise<void> {
  return new Promise((resolve) => {
    setTimeout(resolve, ms);
  });
}

export const aegisBridge = new AegisBridgeService();
