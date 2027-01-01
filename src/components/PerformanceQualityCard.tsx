import { useState } from "react";
import { Gauge, RotateCcw, SlidersHorizontal } from "lucide-react";
import { useI18n } from "../i18n/I18nContext";
import { aegisBridge } from "../services/aegisBridge";
import type { AppPreferences, GlassBlurMode, PerformancePreset, TelemetrySpeed } from "../types/agent";
import {
  DEFAULT_PERFORMANCE_QUALITY,
  PRESET_QUALITY,
  mergePreferencesWithQuality,
  qualityFromPreferences,
  type PerformanceQualityState,
} from "../utils/performancePrefs";

interface PerformanceQualityCardProps {
  appPrefs: AppPreferences | null;
  pillOpen: boolean;
  onTogglePill: (enabled: boolean) => void;
  onAppPrefsChange: (next: AppPreferences) => void;
}

export function PerformanceQualityCard({
  appPrefs,
  pillOpen,
  onTogglePill,
  onAppPrefsChange,
}: PerformanceQualityCardProps) {
  const { t } = useI18n();
  const [fineTuneOpen, setFineTuneOpen] = useState(false);
  const [toast, setToast] = useState<string | null>(null);
  const quality = qualityFromPreferences(appPrefs);

  const persist = async (nextQuality: PerformanceQualityState) => {
    const base: AppPreferences = appPrefs ?? {
      tosAccepted: true,
      tosVersion: "1.0",
      defaultAdmin: true,
      autoStartRequested: true,
      startMinimized: true,
    };
    const saved = await aegisBridge.saveAppPreferences(mergePreferencesWithQuality(base, nextQuality));
    onAppPrefsChange(saved);
  };

  const applyPreset = (preset: Exclude<PerformancePreset, "custom">) => {
    const next = { ...PRESET_QUALITY[preset] };
    if (preset === "ultra_light" && pillOpen) {
      onTogglePill(false);
    }
    void persist(next);
  };

  const applyGranular = (patch: Partial<PerformanceQualityState>) => {
    const merged: PerformanceQualityState = {
      ...quality,
      ...patch,
      performancePreset: "custom",
    };
    void persist(merged);
  };

  const handleReset = () => {
    if (pillOpen) onTogglePill(false);
    aegisBridge.clearTransientViewCache();
    void persist({ ...DEFAULT_PERFORMANCE_QUALITY }).then(() => {
      setToast(t.settings.resetLightDefaultToast);
      window.setTimeout(() => setToast(null), 2400);
    });
  };

  const presets: Array<{
    id: Exclude<PerformancePreset, "custom">;
    title: string;
    sub: string;
  }> = [
    { id: "ultra_light", title: t.settings.presetUltraLight, sub: t.settings.presetUltraLightSub },
    { id: "balanced", title: t.settings.presetBalanced, sub: t.settings.presetBalancedSub },
    { id: "full_visual", title: t.settings.presetFullVisual, sub: t.settings.presetFullVisualSub },
  ];

  return (
    <section className="aegis-card rounded-[24px] p-5">
      <div className="flex flex-wrap items-start justify-between gap-3">
        <div className="flex items-start gap-2.5">
          <Gauge className="aegis-text-primary mt-0.5 h-4 w-4" />
          <div>
            <h3 className="aegis-text-primary text-sm font-semibold">{t.settings.perfQualityTitle}</h3>
            <p className="aegis-text-muted text-[11px]">{t.settings.perfQualitySub}</p>
          </div>
        </div>
        <button
          type="button"
          onClick={handleReset}
          className="aegis-subtle-surface aegis-text-primary inline-flex items-center gap-1.5 rounded-full px-3 py-1.5 text-[11px] font-semibold"
        >
          <RotateCcw className="h-3 w-3" />
          {t.settings.resetLightDefault}
        </button>
      </div>

      {quality.performancePreset === "custom" && (
        <div className="mt-3 inline-flex rounded-full border border-amber-500/30 bg-amber-500/12 px-2.5 py-0.5 text-[10px] font-bold text-amber-600">
          {t.settings.presetCustom}
        </div>
      )}

      <div className="mt-4 grid gap-2 sm:grid-cols-3">
        {presets.map((preset) => {
          const active = quality.performancePreset === preset.id;
          return (
            <button
              key={preset.id}
              type="button"
              onClick={() => applyPreset(preset.id)}
              className={`rounded-2xl border p-3 text-left transition ${
                active
                  ? "border-zinc-900/20 bg-zinc-900 text-white"
                  : "aegis-subtle-surface aegis-text-primary"
              }`}
            >
              <div className="flex items-center justify-between gap-2">
                <span className="text-xs font-semibold">{preset.title}</span>
                {preset.id === "balanced" && (
                  <span
                    className={`rounded-full px-2 py-0.5 text-[9px] font-bold ${
                      active ? "bg-white/15 text-white" : "bg-emerald-500/15 text-emerald-600"
                    }`}
                  >
                    {t.settings.presetBalancedBadge}
                  </span>
                )}
              </div>
              <p className={`mt-1 text-[10px] leading-relaxed ${active ? "text-white/75" : "aegis-text-muted"}`}>
                {preset.sub}
              </p>
            </button>
          );
        })}
      </div>

      <button
        type="button"
        onClick={() => setFineTuneOpen((open) => !open)}
        className="aegis-text-secondary mt-4 inline-flex items-center gap-1.5 text-[11px] font-semibold"
      >
        <SlidersHorizontal className="h-3.5 w-3.5" />
        {t.settings.fineTuneTitle}
      </button>
      {fineTuneOpen && (
        <div className="mt-3 space-y-3">
          <p className="aegis-text-muted text-[11px]">{t.settings.fineTuneSub}</p>
          <label className="block text-[11px] font-semibold">
            <span className="aegis-text-primary">{t.settings.glassBlurLabel}</span>
            <select
              className="aegis-subtle-surface aegis-text-primary mt-1 w-full rounded-xl px-3 py-2 text-xs"
              value={quality.glassBlurMode}
              onChange={(event) => applyGranular({ glassBlurMode: event.target.value as GlassBlurMode })}
            >
              <option value="off">{t.settings.glassBlurOff}</option>
              <option value="overlays_only">{t.settings.glassBlurOverlays}</option>
              <option value="full">{t.settings.glassBlurFull}</option>
            </select>
          </label>
          <label className="flex items-center justify-between gap-3 text-[11px] font-semibold">
            <span className="aegis-text-primary">{t.settings.uiAnimationsLabel}</span>
            <button
              type="button"
              onClick={() => applyGranular({ animationsEnabled: !quality.animationsEnabled })}
              className="aegis-subtle-surface rounded-full px-3 py-1 text-[11px]"
            >
              {quality.animationsEnabled ? t.settings.onLabel : t.settings.offLabel}
            </button>
          </label>
          <label className="block text-[11px] font-semibold">
            <span className="aegis-text-primary">{t.settings.telemetrySpeedLabel}</span>
            <select
              className="aegis-subtle-surface aegis-text-primary mt-1 w-full rounded-xl px-3 py-2 text-xs"
              value={quality.telemetrySpeed}
              onChange={(event) =>
                applyGranular({ telemetrySpeed: event.target.value as TelemetrySpeed })
              }
            >
              <option value="eco">{t.settings.telemetryEco}</option>
              <option value="balanced">{t.settings.telemetryBalanced}</option>
              <option value="realtime">{t.settings.telemetryRealtime}</option>
            </select>
          </label>
          <label className="flex items-center justify-between gap-3 text-[11px] font-semibold">
            <span className="aegis-text-primary">{t.settings.extractIconsLabel}</span>
            <button
              type="button"
              onClick={() => applyGranular({ extractExeIcons: !quality.extractExeIcons })}
              className="aegis-subtle-surface rounded-full px-3 py-1 text-[11px]"
            >
              {quality.extractExeIcons ? t.settings.onLabel : t.settings.offLabel}
            </button>
          </label>
        </div>
      )}

      {toast && (
        <p className="aegis-text-secondary mt-3 text-[11px] font-medium">{toast}</p>
      )}
    </section>
  );
}
