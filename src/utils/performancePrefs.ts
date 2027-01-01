import type {
  AppPreferences,
  GlassBlurMode,
  PerformancePreset,
  TelemetrySpeed,
} from "../types/agent";

export interface PerformanceQualityState {
  performancePreset: PerformancePreset;
  glassBlurMode: GlassBlurMode;
  animationsEnabled: boolean;
  telemetrySpeed: TelemetrySpeed;
  extractExeIcons: boolean;
  maxChartPoints: 20 | 35 | 60;
}

export const DEFAULT_PERFORMANCE_QUALITY: PerformanceQualityState = {
  performancePreset: "balanced",
  glassBlurMode: "overlays_only",
  animationsEnabled: true,
  telemetrySpeed: "balanced",
  extractExeIcons: true,
  maxChartPoints: 35,
};

export const PRESET_QUALITY: Record<
  Exclude<PerformancePreset, "custom">,
  PerformanceQualityState
> = {
  ultra_light: {
    performancePreset: "ultra_light",
    glassBlurMode: "off",
    animationsEnabled: false,
    telemetrySpeed: "eco",
    extractExeIcons: false,
    maxChartPoints: 20,
  },
  balanced: { ...DEFAULT_PERFORMANCE_QUALITY },
  full_visual: {
    performancePreset: "full_visual",
    glassBlurMode: "full",
    animationsEnabled: true,
    telemetrySpeed: "realtime",
    extractExeIcons: true,
    maxChartPoints: 60,
  },
};

type Listener = (state: PerformanceQualityState) => void;

let current: PerformanceQualityState = { ...DEFAULT_PERFORMANCE_QUALITY };
const listeners = new Set<Listener>();

function clampChartPoints(value: number | undefined): 20 | 35 | 60 {
  if (value === 20 || value === 60) return value;
  return 35;
}

export function qualityFromPreferences(prefs?: AppPreferences | null): PerformanceQualityState {
  if (!prefs) return { ...DEFAULT_PERFORMANCE_QUALITY };
  const preset = prefs.performancePreset;
  const performancePreset: PerformancePreset =
    preset === "ultra_light" || preset === "balanced" || preset === "full_visual" || preset === "custom"
      ? preset
      : "balanced";
  const glass = prefs.glassBlurMode;
  const glassBlurMode: GlassBlurMode =
    glass === "off" || glass === "overlays_only" || glass === "full" ? glass : "overlays_only";
  const speed = prefs.telemetrySpeed;
  const telemetrySpeed: TelemetrySpeed =
    speed === "eco" || speed === "balanced" || speed === "realtime" ? speed : "balanced";
  return {
    performancePreset,
    glassBlurMode,
    animationsEnabled: prefs.animationsEnabled ?? true,
    telemetrySpeed,
    extractExeIcons: prefs.extractExeIcons ?? true,
    maxChartPoints: clampChartPoints(prefs.maxChartPoints),
  };
}

export function applyPerformanceDocumentAttrs(state: PerformanceQualityState): void {
  if (typeof document === "undefined") return;
  const root = document.documentElement;
  root.setAttribute("data-perf-preset", state.performancePreset);
  root.setAttribute("data-glass-blur", state.glassBlurMode);
  root.setAttribute("data-animations", state.animationsEnabled ? "on" : "off");
}

export function getPerformanceQuality(): PerformanceQualityState {
  return current;
}

export function setPerformanceQuality(next: PerformanceQualityState): void {
  current = next;
  applyPerformanceDocumentAttrs(next);
  listeners.forEach((listener) => listener(current));
}

export function subscribePerformanceQuality(listener: Listener): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

export function overviewPollMs(speed: TelemetrySpeed = current.telemetrySpeed): number {
  if (speed === "eco") return 4000;
  if (speed === "realtime") return 1000;
  return 2500;
}

export function detailPollMs(
  subTab: string,
  speed: TelemetrySpeed = current.telemetrySpeed,
): number {
  if (subTab === "thermal") {
    if (speed === "eco") return 6000;
    if (speed === "realtime") return 2000;
    return 5000;
  }
  if (subTab === "performance") return overviewPollMs(speed);
  if (speed === "eco") return 5000;
  if (speed === "realtime") return 1500;
  return 3000;
}

export function mergePreferencesWithQuality(
  prefs: AppPreferences,
  quality: PerformanceQualityState,
): AppPreferences {
  return {
    ...prefs,
    performancePreset: quality.performancePreset,
    glassBlurMode: quality.glassBlurMode,
    animationsEnabled: quality.animationsEnabled,
    telemetrySpeed: quality.telemetrySpeed,
    extractExeIcons: quality.extractExeIcons,
    maxChartPoints: quality.maxChartPoints,
  };
}

export function detectCustomPreset(quality: PerformanceQualityState): PerformancePreset {
  const named: Array<Exclude<PerformancePreset, "custom">> = [
    "ultra_light",
    "balanced",
    "full_visual",
  ];
  for (const preset of named) {
    const spec = PRESET_QUALITY[preset];
    if (
      spec.glassBlurMode === quality.glassBlurMode &&
      spec.animationsEnabled === quality.animationsEnabled &&
      spec.telemetrySpeed === quality.telemetrySpeed &&
      spec.extractExeIcons === quality.extractExeIcons &&
      spec.maxChartPoints === quality.maxChartPoints
    ) {
      return preset;
    }
  }
  return "custom";
}
