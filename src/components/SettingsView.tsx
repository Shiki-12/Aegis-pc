import { useEffect, useRef, useState } from "react";
import {
  Activity,
  Check,
  ChevronDown,
  ChevronUp,
  Download,
  FileText,
  FlaskConical,
  Globe,
  Keyboard,
  Layers,
  Moon,
  PictureInPicture2,
  RefreshCw,
  Shield,
  ShieldCheck,
  SlidersHorizontal,
  Sun,
  Thermometer,
  Trash2,
  WifiOff,
} from "lucide-react";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { AegisLogo } from "./AegisLogo";
import { AiProviderCard } from "./AiProviderCard";
import { formatMessage } from "../i18n/format";
import { useI18n } from "../i18n/I18nContext";
import { aegisBridge } from "../services/aegisBridge";
import { isWindowsPlatform, linuxHelperReady, supportsUacElevation } from "../services/platform";
import type {
  AppearanceSettings,
  AppUpdateCheckResult,
  AppUpdateProgress,
  AppVersionInfo,
  AutoStartStatus,
  DaemonSettings,
  GlassTheme,
  PerfDiagnosticsSnapshot,
  PillAnchor,
  PillConfig,
  PillMetricSlot,
  PlatformInfo,
  PrivilegeStatus,
  SensorSourceDiagnostic,
  SimulationScenarioId,
  SurfaceContrast,
  WindowMaterial,
} from "../types/agent";
import { APP_VERSION } from "../utils/appVersion";
import { openSafeExternalUrl } from "../utils/safeExternalUrl";

interface SettingsViewProps {
  platform: PlatformInfo;
  appearance: AppearanceSettings;
  daemonSettings: DaemonSettings;
  privilege: PrivilegeStatus;
  standardFallbackActive: boolean;
  autostart: AutoStartStatus;
  pillOpen: boolean;
  pillConfig: PillConfig;
  simulationMode: boolean;
  offlineMode: boolean;
  autoCheckUpdates: boolean;
  initialUpdateResult?: AppUpdateCheckResult | null;
  scrollToUpdatesSignal?: number;
  onOpenUpdateModal?: (res: AppUpdateCheckResult) => void;
  onToggleAutoCheckUpdates: (enabled: boolean) => void;
  onChangeAppearance: (next: Partial<AppearanceSettings>) => void;
  onChangeDaemonSettings: (next: Partial<DaemonSettings>) => void;
  onChangeAutostart: (enabled: boolean, runAsAdmin: boolean, startMinimized: boolean) => void;
  onElevateAndEnableAdminAutostart: () => void;
  onOpenTosModal: () => void;
  onTogglePill: (enabled: boolean) => void;
  onChangePillConfig: (next: PillConfig) => void;
  onRestartAsAdmin: () => void;
  onToggleSimulation: (enabled: boolean) => void;
  onTriggerScenario: (scenarioId: SimulationScenarioId) => void;
  onToggleOffline: (offline: boolean) => void;
  onReplayTour: () => void;
}

export function SettingsView({
  platform,
  appearance,
  daemonSettings,
  privilege,
  standardFallbackActive,
  autostart,
  pillOpen,
  pillConfig,
  simulationMode,
  offlineMode,
  autoCheckUpdates,
  initialUpdateResult,
  scrollToUpdatesSignal = 0,
  onOpenUpdateModal,
  onToggleAutoCheckUpdates,
  onChangeAppearance,
  onChangeDaemonSettings,
  onChangeAutostart,
  onElevateAndEnableAdminAutostart,
  onOpenTosModal,
  onTogglePill,
  onChangePillConfig,
  onRestartAsAdmin,
  onToggleSimulation,
  onTriggerScenario,
  onToggleOffline,
  onReplayTour,
}: SettingsViewProps) {
  const { lang, setLang, t } = useI18n();
  const capabilities = platform.capabilities;
  const windowsPlatform = isWindowsPlatform(platform);
  const canElevate = supportsUacElevation(platform);
  const helperReady = linuxHelperReady(platform);
  const [sensorDiagOpen, setSensorDiagOpen] = useState(false);
  const [sensorDiags, setSensorDiags] = useState<SensorSourceDiagnostic[]>([]);
  const [perfDiagOpen, setPerfDiagOpen] = useState(false);
  const [perfDiag, setPerfDiag] = useState<PerfDiagnosticsSnapshot | null>(null);
  const [versionInfo, setVersionInfo] = useState<AppVersionInfo>({
    currentVersion: APP_VERSION,
    isInstalledBuild: false,
    uninstallerPath: null,
    autoUpdaterConfigured: false,
  });
  const [updateChecking, setUpdateChecking] = useState(false);
  const [updateResult, setUpdateResult] = useState<AppUpdateCheckResult | null>(
    initialUpdateResult ?? null,
  );
  const [updateInstalling, setUpdateInstalling] = useState(false);
  const [updateProgress, setUpdateProgress] = useState<AppUpdateProgress | null>(null);
  const [updateError, setUpdateError] = useState<string | null>(null);
  const [uninstallErr, setUninstallErr] = useState<string | null>(null);
  const [highlightUpdates, setHighlightUpdates] = useState(false);
  const aboutSectionRef = useRef<HTMLElement | null>(null);

  useEffect(() => {
    void aegisBridge.getAppVersionInfo().then(setVersionInfo).catch(() => {});
  }, []);

  useEffect(() => {
    if (scrollToUpdatesSignal <= 0) return;
    const id = window.setTimeout(() => {
      aboutSectionRef.current?.scrollIntoView({ behavior: "smooth", block: "center" });
      setHighlightUpdates(true);
      window.setTimeout(() => setHighlightUpdates(false), 2200);
    }, 120);
    return () => window.clearTimeout(id);
  }, [scrollToUpdatesSignal]);

  useEffect(() => {
    if (initialUpdateResult) {
      setUpdateResult(initialUpdateResult);
    }
  }, [initialUpdateResult]);

  useEffect(() => {
    if (typeof window === "undefined" || !("__TAURI_INTERNALS__" in window)) return;
    let unlisten: UnlistenFn | null = null;
    void listen<AppUpdateProgress>("aegis://update-progress", (ev) => {
      if (ev.payload) {
        setUpdateProgress(ev.payload);
      }
    }).then((fn) => {
      unlisten = fn;
    });
    return () => {
      if (unlisten) unlisten();
    };
  }, []);

  const handleCheckUpdate = () => {
    setUpdateChecking(true);
    setUpdateError(null);
    setUninstallErr(null);
    void aegisBridge
      .checkAndPrepareUpdate()
      .then(setUpdateResult)
      .catch((err) => {
        setUpdateResult({
          currentVersion: versionInfo.currentVersion,
          latestVersion: null,
          updateAvailable: false,
          canAutoInstall: false,
          source: "none",
          releaseUrl: null,
          downloadUrl: null,
          notes: null,
          summary: err instanceof Error ? err.message : String(err),
          checkedAt: new Date().toLocaleTimeString("en-GB", { hour12: false }),
        });
      })
      .finally(() => setUpdateChecking(false));
  };

  const handleInstallUpdate = () => {
    setUpdateInstalling(true);
    setUpdateError(null);
    setUpdateProgress({
      downloadedBytes: 0,
      totalBytes: null,
      percent: 0,
      phase: "downloading",
    });
    void aegisBridge
      .downloadAndInstallUpdate()
      .catch((err) => {
        setUpdateError(err instanceof Error ? err.message : String(err));
        setUpdateInstalling(false);
        setUpdateProgress(null);
      });
  };

  const handleOpenUpdateUrl = (url: string) => {
    void openSafeExternalUrl(url);
  };

  const handleLaunchUninstaller = () => {
    setUninstallErr(null);
    void aegisBridge.launchUninstaller().catch((err) => {
      setUninstallErr(err instanceof Error ? err.message : String(err));
    });
  };

  useEffect(() => {
    if (!perfDiagOpen) return;
    let cancelled = false;
    const load = () => {
      void aegisBridge
        .getPerfDiagnostics()
        .then((d) => {
          if (!cancelled) setPerfDiag(d);
        })
        .catch(() => {});
    };
    load();
    const timer = window.setInterval(load, 2500);
    return () => {
      cancelled = true;
      window.clearInterval(timer);
    };
  }, [perfDiagOpen]);

  useEffect(() => {
    if (!sensorDiagOpen) return;
    let cancelled = false;
    void aegisBridge
      .getSensorDiagnostics()
      .then((list) => {
        if (!cancelled) setSensorDiags(list);
      })
      .catch(() => {});
    return () => {
      cancelled = true;
    };
  }, [sensorDiagOpen]);
  const togglePillSlot = (slot: PillMetricSlot) => {
    const exists = pillConfig.slots.includes(slot);
    if (exists) {
      if (pillConfig.slots.length <= 1) return;
      onChangePillConfig({
        ...pillConfig,
        slots: pillConfig.slots.filter((s) => s !== slot),
      });
    } else {
      if (pillConfig.slots.length >= 4) return;
      onChangePillConfig({ ...pillConfig, slots: [...pillConfig.slots, slot] });
    }
  };
  const pillSlotOptions: Array<{ id: PillMetricSlot; label: string }> = [
    { id: "clock", label: t.settings.slotClock },
    { id: "cpu", label: t.settings.slotCpu },
    { id: "ram", label: t.settings.slotRam },
    { id: "network", label: t.settings.slotNetwork },
    { id: "thermal", label: t.settings.slotThermal },
  ];

  const pillAnchorOptions: Array<{ id: PillAnchor; label: string }> = [
    { id: "top-center", label: t.settings.anchorTopCenter },
    { id: "top-right", label: t.settings.anchorTopRight },
    { id: "bottom-right", label: t.settings.anchorBottomRight },
    { id: "free", label: t.settings.anchorFree },
  ];

  const materialOptions: Array<{ id: WindowMaterial; label: string; desc: string }> = [
    { id: "acrylic", label: t.settings.acrylic, desc: t.settings.acrylicDesc },
    {
      id: "mica",
      label: t.settings.mica,
      desc: capabilities.nativeMica
        ? t.settings.micaNativeDesc
        : windowsPlatform
          ? t.settings.micaWin10Hint
          : t.platform.micaUnsupported,
    },
    { id: "solid", label: t.settings.solid, desc: t.settings.solidDesc },
  ];
  const themeOptions: Array<{ id: GlassTheme; label: string; icon: typeof Sun }> = [
    { id: "light", label: t.settings.lightFrost, icon: Sun },
    { id: "dark", label: t.settings.darkSmoked, icon: Moon },
  ];
  const contrastOptions: Array<{ id: SurfaceContrast; label: string }> = [
    { id: "soft", label: t.settings.soft },
    { id: "balanced", label: t.settings.balanced },
    { id: "high", label: t.settings.high },
  ];
  const scenarioOptions: Array<{ id: SimulationScenarioId; label: string }> = [
    { id: "app_crash_0xc0000005", label: t.sim.crashLabel },
    { id: "ram_bottleneck_bloat", label: t.sim.ramLabel },
    { id: "outdated_driver_winget", label: t.sim.driverLabel },
  ];

  return (
    <div className="mx-auto flex max-w-3xl flex-col gap-5 pb-6">
      <div>
        <h2 className="aegis-glass-heading text-lg font-semibold tracking-tight">
          {t.nav.settings}
        </h2>
        <p className="aegis-glass-label text-xs">{t.settings.appearanceSub}</p>
      </div>

      {/* AI Engine & API Provider */}
      <AiProviderCard />

      {/* 0. Language / Bahasa Switcher */}
      <section className="aegis-card flex flex-wrap items-center justify-between gap-3 rounded-[24px] p-5">
        <div className="flex items-center gap-2.5">
          <Globe className="aegis-text-primary h-4 w-4" />
          <div>
            <h3 className="aegis-text-primary text-sm font-semibold">
              {t.settings.languageTitle}
            </h3>
            <p className="aegis-text-muted text-[11px]">{t.settings.languageSub}</p>
          </div>
        </div>
        <div className="aegis-subtle-surface inline-flex items-center gap-1 rounded-full p-1 text-xs font-semibold">
          <button
            type="button"
            onClick={() => void setLang("en")}
            className={`rounded-full px-3.5 py-1.5 transition ${
              lang === "en" ? "bg-[#141416] text-white" : "aegis-text-secondary"
            }`}
          >
            {t.settings.langEn}
          </button>
          <button
            type="button"
            onClick={() => void setLang("id")}
            className={`rounded-full px-3.5 py-1.5 transition ${
              lang === "id" ? "bg-[#141416] text-white" : "aegis-text-secondary"
            }`}
          >
            {t.settings.langId}
          </button>
        </div>
      </section>

      {/* 1. Appearance & Glassmorphism */}
      <section className="aegis-card space-y-4 rounded-[24px] p-5">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div className="flex items-center gap-2.5">
            <Layers className="aegis-text-primary h-4 w-4" />
            <h3 className="aegis-text-primary text-sm font-semibold">
              {t.settings.appearanceTitle}
            </h3>
          </div>

          <div className="aegis-subtle-surface inline-flex rounded-full p-1">
            {themeOptions.map((opt) => {
              const Icon = opt.icon;
              const active = appearance.glassTheme === opt.id;
              return (
                <button
                  key={opt.id}
                  type="button"
                  onClick={() => onChangeAppearance({ glassTheme: opt.id })}
                  className={`inline-flex items-center gap-1.5 rounded-full px-3 py-1 text-[11px] font-semibold transition ${
                    active ? "bg-[#141416] text-white" : "aegis-text-secondary"
                  }`}
                >
                  <Icon className="h-3 w-3" />
                  {opt.label}
                </button>
              );
            })}
          </div>
        </div>

        {/* Live Glass Preview Strip */}
        <div
          className="relative overflow-hidden rounded-2xl border border-zinc-500/20 p-3.5"
          style={{
            background:
              appearance.glassTheme === "dark"
                ? "linear-gradient(125deg, #1e293b 0%, #0f172a 48%, #312e81 100%)"
                : "linear-gradient(125deg, #bfdbfe 0%, #e0e7ff 50%, #fbcfe8 100%)",
          }}
        >
          <div className="aegis-card flex flex-wrap items-center justify-between gap-3 rounded-xl px-4 py-2.5">
            <div>
              <p className="aegis-text-primary text-xs font-semibold">
                {t.settings.liveGlassPreview}
              </p>
              <p className="aegis-text-muted text-[11px]">
                {formatMessage(t.settings.materialSummary, {
                  material: appearance.material,
                  opacity: appearance.opacity,
                  contrast: appearance.contrast,
                })}
              </p>
            </div>
            <span className="rounded-full bg-[#141416] px-3 py-1 text-[10px] font-semibold text-white tabular-nums">
              {appearance.glassTheme === "dark"
                ? t.settings.darkSmoked
                : t.settings.lightFrost}
            </span>
          </div>
        </div>

        <div className="grid gap-2.5 sm:grid-cols-3">
          {materialOptions.map((opt) => {
            const active = appearance.material === opt.id;
            return (
              <button
                key={opt.id}
                type="button"
                onClick={() => onChangeAppearance({ material: opt.id })}
                className={`rounded-2xl border px-3.5 py-2.5 text-left transition-all duration-200 ${
                  active
                    ? "border-[#141416] bg-[#141416] text-white shadow-sm"
                    : "aegis-subtle-surface aegis-text-primary hover:opacity-90"
                }`}
              >
                <p className="text-xs font-semibold">{opt.label}</p>
                <p className={`text-[11px] ${active ? "text-zinc-300" : "aegis-text-muted"}`}>
                  {opt.desc}
                </p>
              </button>
            );
          })}
        </div>

        <div className="grid gap-4 pt-1 sm:grid-cols-2">
          <div className="aegis-subtle-surface rounded-2xl p-3.5">
            <div className="mb-2 flex items-center justify-between text-xs">
              <span className="aegis-text-primary font-medium">{t.settings.glassOpacity}</span>
              <span className="aegis-text-primary font-semibold tabular-nums">
                {appearance.opacity}%
              </span>
            </div>
            <input
              type="range"
              min={15}
              max={95}
              value={appearance.opacity}
              onChange={(e) => onChangeAppearance({ opacity: Number(e.target.value) })}
              className="h-1.5 w-full cursor-pointer accent-[#141416]"
              aria-label={t.settings.glassOpacity}
            />
            <div className="aegis-text-muted mt-1 flex justify-between text-[10px] tabular-nums">
              <span>{t.settings.opacityMinLabel}</span>
              <span>{t.settings.opacityMaxLabel}</span>
            </div>
          </div>

          <div className="aegis-subtle-surface rounded-2xl p-3.5">
            <p className="aegis-text-primary mb-2 text-xs font-medium">
              {t.settings.surfaceContrast}
            </p>
            <div className="grid grid-cols-3 gap-1 rounded-xl bg-zinc-500/10 p-1">
              {contrastOptions.map((opt) => {
                const active = appearance.contrast === opt.id;
                return (
                  <button
                    key={opt.id}
                    type="button"
                    onClick={() => onChangeAppearance({ contrast: opt.id })}
                    className={`rounded-lg py-1 text-[11px] font-semibold transition ${
                      active
                        ? "bg-[#141416] text-white shadow-xs"
                        : "aegis-text-secondary"
                    }`}
                  >
                    {opt.label}
                  </button>
                );
              })}
            </div>
          </div>
        </div>

        <div className="aegis-subtle-surface flex items-center justify-between gap-3 rounded-2xl px-4 py-3">
          <div>
            <p className="aegis-text-primary text-xs font-semibold">
              {t.settings.reduceMotion}
            </p>
            <p className="aegis-text-muted text-[11px]">{t.settings.reduceMotionSub}</p>
          </div>
          <button
            type="button"
            onClick={() => onChangeAppearance({ reduceMotion: !appearance.reduceMotion })}
            className={`shrink-0 rounded-full px-3.5 py-1 text-[11px] font-semibold transition ${
              appearance.reduceMotion
                ? "bg-[#141416] text-white"
                : "aegis-subtle-surface aegis-text-secondary"
            }`}
          >
            {appearance.reduceMotion ? t.settings.onLabel : t.settings.offLabel}
          </button>
        </div>
      </section>

      {/* 2. Floating Pill (Dynamic HUD) */}
      <section className="aegis-card space-y-3.5 rounded-[24px] p-5">
        <div className="flex flex-wrap items-center justify-between gap-3">
          <div className="flex items-center gap-2.5">
            <PictureInPicture2 className="aegis-text-primary h-4 w-4" />
            <div>
              <h3 className="aegis-text-primary text-sm font-semibold">
                {t.settings.pillTitle}
              </h3>
              <p className="aegis-text-muted text-[11px]">
                {t.settings.pillSub}
              </p>
            </div>
          </div>

          <button
            type="button"
            onClick={() => onTogglePill(!pillOpen)}
            className={`rounded-full px-4 py-1.5 text-xs font-semibold transition ${
              pillOpen
                ? "bg-[#141416] text-white"
                : "aegis-subtle-surface aegis-text-primary"
            }`}
          >
            {pillOpen ? t.settings.pillActive : t.settings.pillEnable}
          </button>
        </div>

        <div className="grid gap-3 sm:grid-cols-2">
          <div className="aegis-subtle-surface rounded-2xl p-3.5">
            <div className="mb-2 flex items-center justify-between text-xs">
              <span className="aegis-text-primary font-medium">{t.settings.pillSlots}</span>
              <span className="aegis-text-muted text-[10px] tabular-nums">
                {pillConfig.slots.length}/4
              </span>
            </div>
            <div className="flex flex-wrap gap-1.5">
              {pillSlotOptions.map((opt) => {
                const active = pillConfig.slots.includes(opt.id);
                const disabled = !active && pillConfig.slots.length >= 4;
                return (
                  <button
                    key={opt.id}
                    type="button"
                    disabled={disabled}
                    onClick={() => togglePillSlot(opt.id)}
                    className={`inline-flex items-center gap-1 rounded-full px-3 py-1 text-[11px] font-semibold transition disabled:opacity-40 ${
                      active
                        ? "bg-[#141416] text-white"
                        : "aegis-subtle-surface aegis-text-secondary"
                    }`}
                  >
                    {active && <Check className="h-3 w-3" />}
                    {opt.label}
                  </button>
                );
              })}
            </div>
          </div>

          <div className="aegis-subtle-surface rounded-2xl p-3.5">
            <p className="aegis-text-primary mb-2 text-xs font-medium">{t.settings.pillAnchor}</p>
            <div className="grid grid-cols-2 gap-1.5">
              {pillAnchorOptions.map((opt) => {
                const active = pillConfig.anchor === opt.id;
                return (
                  <button
                    key={opt.id}
                    type="button"
                    onClick={() => onChangePillConfig({ ...pillConfig, anchor: opt.id })}
                    className={`rounded-xl py-1.5 text-[11px] font-semibold transition ${
                      active
                        ? "bg-[#141416] text-white"
                        : "aegis-subtle-surface aegis-text-secondary"
                    }`}
                  >
                    {opt.label}
                  </button>
                );
              })}
            </div>
          </div>
        </div>

        <div className="aegis-subtle-surface flex items-center justify-between gap-3 rounded-2xl px-4 py-2.5">
          <div>
            <p className="aegis-text-primary text-xs font-semibold">
              {t.settings.pillAutoCollapse}
            </p>
            <p className="aegis-text-muted text-[11px]">
              {t.settings.pillAutoCollapseSub}
            </p>
          </div>
          <button
            type="button"
            onClick={() =>
              onChangePillConfig({ ...pillConfig, autoCollapse: !pillConfig.autoCollapse })
            }
            className={`shrink-0 rounded-full px-3.5 py-1 text-[11px] font-semibold transition ${
              pillConfig.autoCollapse
                ? "bg-[#141416] text-white"
                : "aegis-subtle-surface aegis-text-secondary"
            }`}
          >
            {pillConfig.autoCollapse ? t.settings.onLabel : t.settings.manualLabel}
          </button>
        </div>

        <div className="aegis-subtle-surface flex items-center justify-between gap-3 rounded-2xl px-4 py-2.5">
          <div>
            <p className="aegis-text-primary text-xs font-semibold">
              {t.settings.pillAutoHideFs}
            </p>
            <p className="aegis-text-muted text-[11px]">
              {t.settings.pillAutoHideFsSub}
            </p>
          </div>
          <button
            type="button"
            onClick={() =>
              onChangePillConfig({
                ...pillConfig,
                autoHideFullscreen: !pillConfig.autoHideFullscreen,
              })
            }
            className={`shrink-0 rounded-full px-3.5 py-1 text-[11px] font-semibold transition ${
              pillConfig.autoHideFullscreen
                ? "bg-[#141416] text-white"
                : "aegis-subtle-surface aegis-text-secondary"
            }`}
          >
            {pillConfig.autoHideFullscreen ? t.settings.onLabel : t.settings.offLabel}
          </button>
        </div>
      </section>

      {/* 3. System Access & Startup */}
      <section className="aegis-card space-y-3.5 rounded-[24px] p-5">
        <div className="flex flex-wrap items-center justify-between gap-3">
          <div className="flex items-center gap-2.5">
            {privilege.isAdmin || helperReady ? (
              <ShieldCheck className="h-4 w-4 text-emerald-600" />
            ) : (
              <Shield className="aegis-text-primary h-4 w-4" />
            )}
            <div>
              <h3 className="aegis-text-primary text-sm font-semibold">
                {t.platform.adminSectionTitle}
              </h3>
              <p className="aegis-text-muted text-[11px]">
                {privilege.osVersion} · {privilege.computerNameMasked}
              </p>
            </div>
          </div>

          <span
            className={`rounded-full border px-3 py-1 text-[11px] font-semibold ${
              privilege.isAdmin || helperReady
                ? "border-emerald-500/30 bg-emerald-500/12 text-emerald-600"
                : "aegis-subtle-surface aegis-text-primary"
            }`}
          >
            {privilege.isAdmin
              ? t.settings.adminActive
              : helperReady
                ? t.common.helperReady
                : t.common.standardMode}
          </span>
        </div>

        <div className="aegis-subtle-surface flex flex-wrap items-center justify-between gap-3 rounded-2xl px-4 py-3">
          <p className="aegis-text-secondary max-w-md text-xs leading-relaxed">
            {privilege.isAdmin
              ? windowsPlatform
                ? t.platform.adminWindowsNote
                : t.platform.adminLinuxNote
              : !windowsPlatform
                ? t.platform.adminLinuxNote
                : standardFallbackActive
                  ? t.settings.fallbackNote
                  : t.platform.adminStandardNote}
          </p>

          {!privilege.isAdmin && canElevate && (
            <button
              type="button"
              onClick={onRestartAsAdmin}
              className="rounded-full bg-[#141416] px-4 py-2 text-xs font-semibold text-white transition hover:bg-zinc-800"
            >
              {t.settings.adminBtn}
            </button>
          )}
        </div>

        <div className="space-y-2 border-t border-zinc-500/12 pt-3">
          <div className="aegis-subtle-surface flex items-center justify-between gap-3 rounded-2xl px-4 py-2.5">
            <div>
              <p className="aegis-text-primary text-xs font-semibold">
                {windowsPlatform ? t.settings.autoStartTitle : t.platform.autoStartTitle}
              </p>
              <p className="aegis-text-muted text-[11px]">
                {windowsPlatform ? t.settings.autoStartSub : t.platform.autoStartLinuxHint}
              </p>
            </div>
            <button
              type="button"
              onClick={() =>
                onChangeAutostart(
                  !autostart.enabled,
                  windowsPlatform ? (privilege.isAdmin ? true : autostart.runAsAdmin) : false,
                  autostart.startMinimized,
                )
              }
              className={`shrink-0 rounded-full px-3.5 py-1 text-[11px] font-semibold transition ${
                autostart.enabled
                  ? "bg-[#141416] text-white"
                  : "aegis-subtle-surface aegis-text-secondary"
              }`}
            >
              {autostart.enabled ? t.common.enabled : t.common.disabled}
            </button>
          </div>

          {capabilities.taskManagerStartup && (
            <div className="aegis-subtle-surface flex flex-wrap items-center justify-between gap-3 rounded-2xl px-4 py-2.5">
              <div>
                <p className="aegis-text-primary text-xs font-semibold">
                  {t.settings.autoStartAdminBtn}
                </p>
                <p className="aegis-text-muted text-[11px]">
                  {t.settings.autoStartTaskSchedulerNote}
                </p>
              </div>
              {privilege.isAdmin ? (
                <button
                  type="button"
                  onClick={() =>
                    onChangeAutostart(true, !autostart.runAsAdmin, autostart.startMinimized)
                  }
                  className={`shrink-0 rounded-full px-3.5 py-1 text-[11px] font-semibold transition ${
                    autostart.enabled && autostart.runAsAdmin
                      ? "bg-[#141416] text-white"
                      : "aegis-subtle-surface aegis-text-secondary"
                  }`}
                >
                  {autostart.enabled && autostart.runAsAdmin
                    ? t.settings.onLabel
                    : t.common.enabled}
                </button>
              ) : (
                <button
                  type="button"
                  onClick={onElevateAndEnableAdminAutostart}
                  className="shrink-0 rounded-full bg-[#141416] px-3.5 py-1.5 text-[11px] font-semibold text-white transition hover:bg-zinc-800"
                >
                  {t.settings.autoStartAdminBtn}
                </button>
              )}
            </div>
          )}

          <div className="aegis-subtle-surface flex items-center justify-between gap-3 rounded-2xl px-4 py-2.5">
            <div>
              <p className="aegis-text-primary text-xs font-semibold">
                {t.settings.startMinimized}
              </p>
              <p className="aegis-text-muted text-[11px]">
                {t.settings.startMinimizedSub}
              </p>
            </div>
            <button
              type="button"
              disabled={!autostart.enabled}
              onClick={() =>
                onChangeAutostart(
                  autostart.enabled,
                  autostart.runAsAdmin,
                  !autostart.startMinimized,
                )
              }
              className={`shrink-0 rounded-full px-3.5 py-1 text-[11px] font-semibold transition disabled:opacity-45 ${
                autostart.startMinimized
                  ? "bg-[#141416] text-white"
                  : "aegis-subtle-surface aegis-text-secondary"
              }`}
            >
              {autostart.startMinimized ? t.settings.onLabel : t.settings.showUiLabel}
            </button>
          </div>
        </div>

        {/* Collapsible Sensor Diagnostics */}
        <div className="border-t border-zinc-500/12 pt-3">
          <button
            type="button"
            onClick={() => setSensorDiagOpen((o) => !o)}
            className="aegis-subtle-surface flex w-full items-center justify-between rounded-2xl px-4 py-2.5 text-xs font-semibold aegis-text-primary"
          >
            <span className="inline-flex items-center gap-2">
              <Thermometer className="h-3.5 w-3.5" />
              {t.settings.sensorDiagTitle}
            </span>
            {sensorDiagOpen ? (
              <ChevronUp className="h-4 w-4" />
            ) : (
              <ChevronDown className="h-4 w-4" />
            )}
          </button>

          {sensorDiagOpen && (
            <div className="mt-2 space-y-1.5">
              {sensorDiags.map((d) => (
                <div
                  key={d.source}
                  className="aegis-subtle-surface flex items-center justify-between gap-3 rounded-xl px-3.5 py-2 text-[11px]"
                >
                  <div className="min-w-0">
                    <p className="aegis-text-primary truncate font-semibold">{d.source}</p>
                    <p className="aegis-text-muted truncate text-[10px]">{d.detail}</p>
                  </div>
                  <span
                    className={`shrink-0 rounded-full px-2 py-0.5 text-[9.5px] font-bold ${
                      d.status === "OK"
                        ? "bg-emerald-500/15 text-emerald-600"
                        : d.status === "REQUIRES_ADMIN"
                          ? "bg-amber-500/15 text-amber-600"
                          : "bg-zinc-500/15 aegis-text-muted"
                    }`}
                  >
                    {d.status}
                  </span>
                </div>
              ))}
            </div>
          )}
        </div>

        {/* Collapsible Perf Diagnostics */}
        <div className="space-y-2 border-t border-zinc-500/12 pt-3">
          <button
            type="button"
            onClick={() => setPerfDiagOpen((o) => !o)}
            className="aegis-subtle-surface flex w-full items-center justify-between rounded-2xl px-4 py-2.5 text-xs font-semibold aegis-text-primary"
          >
            <span className="inline-flex items-center gap-2">
              <Activity className="h-3.5 w-3.5" />
              {t.settings.perfDiagTitle}
            </span>
            {perfDiagOpen ? (
              <ChevronUp className="h-4 w-4" />
            ) : (
              <ChevronDown className="h-4 w-4" />
            )}
          </button>

          {perfDiagOpen && perfDiag && (
            <div className="space-y-2">
              <div className="grid grid-cols-2 gap-2 sm:grid-cols-4">
                <div className="aegis-subtle-surface rounded-xl px-3 py-2 text-[11px]">
                  <p className="aegis-text-muted text-[10px]">{t.settings.perfRustCore}</p>
                  <p className="aegis-text-primary font-bold tabular-nums">
                    {perfDiag.aegisRssMb} MB
                  </p>
                </div>
                <div className="aegis-subtle-surface rounded-xl px-3 py-2 text-[11px]">
                  <p className="aegis-text-muted text-[10px]">
                    {formatMessage(t.settings.perfWebView, {
                      count: perfDiag.webview2ProcessCount,
                    })}
                  </p>
                  <p className="aegis-text-primary font-bold tabular-nums">
                    {perfDiag.webview2RssMb} MB
                  </p>
                </div>
                <div className="aegis-subtle-surface rounded-xl px-3 py-2 text-[11px]">
                  <p className="aegis-text-muted text-[10px]">{t.settings.perfTotalRss}</p>
                  <p className="aegis-text-primary font-bold tabular-nums">
                    {perfDiag.totalRssMb} MB
                  </p>
                </div>
                <div className="aegis-subtle-surface rounded-xl px-3 py-2 text-[11px]">
                  <p className="aegis-text-muted text-[10px]">{t.settings.perfIconCache}</p>
                  <p className="aegis-text-primary font-bold tabular-nums">
                    {formatMessage(t.settings.perfIconCacheItems, {
                      count: perfDiag.iconCacheEntries,
                    })}
                  </p>
                </div>
              </div>

              {perfDiag.collectors.length > 0 && (
                <div className="grid grid-cols-2 gap-1.5 sm:grid-cols-3">
                  {perfDiag.collectors.map((c) => (
                    <div
                      key={c.name}
                      className="aegis-subtle-surface flex items-center justify-between rounded-xl px-3 py-1.5 text-[10.5px]"
                    >
                      <span className="aegis-text-secondary font-medium">{c.name}</span>
                      <span className="aegis-text-primary font-mono tabular-nums">
                        {c.lastMs.toFixed(1)} / {c.avgMs.toFixed(1)} ms
                      </span>
                    </div>
                  ))}
                </div>
              )}
            </div>
          )}
        </div>

        {/* Global Shortcuts & TOS */}
        <div className="grid gap-2 border-t border-zinc-500/12 pt-3 sm:grid-cols-2">
          <div className="aegis-subtle-surface rounded-2xl px-4 py-3 text-xs">
            <p className="aegis-text-primary inline-flex items-center gap-1.5 font-semibold">
              <Keyboard className="h-3.5 w-3.5" />
              {t.platform.globalShortcutsTitle}
            </p>
            {capabilities.globalHotkeys ? (
              <div className="mt-2 space-y-1 text-[11px] aegis-text-secondary">
                <div className="flex justify-between">
                  <span>{t.settings.hotkeyToggleMain}</span>
                  <kbd className="font-mono font-semibold">Ctrl+Shift+A</kbd>
                </div>
                <div className="flex justify-between">
                  <span>{t.settings.hotkeyTogglePill}</span>
                  <kbd className="font-mono font-semibold">Ctrl+Shift+P</kbd>
                </div>
                {capabilities.ramTrim && (
                  <div className="flex justify-between">
                    <span>{t.settings.hotkeyFocusBoost}</span>
                    <kbd className="font-mono font-semibold">Ctrl+Shift+B</kbd>
                  </div>
                )}
              </div>
            ) : (
              <p className="mt-2 text-[11px] aegis-text-muted">
                {t.platform.globalShortcutsUnavailable}
              </p>
            )}
          </div>

          <button
            type="button"
            onClick={onOpenTosModal}
            className="aegis-subtle-surface flex flex-col items-start justify-center gap-1 rounded-2xl px-4 py-3 text-left transition hover:opacity-85"
          >
            <span className="aegis-text-primary inline-flex items-center gap-1.5 text-xs font-semibold">
              <FileText className="h-3.5 w-3.5" />
              {t.settings.viewTosBtn}
            </span>
            <span className="aegis-text-muted text-[11px]">{t.onboarding.legalSub}</span>
          </button>

          <button
            type="button"
            onClick={onReplayTour}
            className="aegis-subtle-surface flex flex-col items-start justify-center gap-1 rounded-2xl px-4 py-3 text-left transition hover:opacity-85"
          >
            <span className="aegis-text-primary inline-flex items-center gap-1.5 text-xs font-semibold">
              {t.settings.replayTourBtn}
            </span>
            <span className="aegis-text-muted text-[11px]">{t.settings.replayTourSub}</span>
          </button>
        </div>
      </section>

      {/* 3. Daemon & Proactive Guardrails */}
      <section className="aegis-card space-y-4 rounded-[24px] p-5">
        <div className="flex items-center gap-2.5">
          <SlidersHorizontal className="aegis-text-primary h-4 w-4" />
          <h3 className="aegis-text-primary text-sm font-semibold">
            {t.settings.daemonTitle}
          </h3>
        </div>

        <div className="grid gap-3 sm:grid-cols-3">
          <div className="aegis-subtle-surface rounded-2xl p-3.5">
            <div className="mb-2 flex items-center justify-between text-xs">
              <span className="aegis-text-secondary font-medium">{t.settings.ramThreshold}</span>
              <span className="aegis-text-primary font-semibold tabular-nums">
                {daemonSettings.ramThresholdPercent}%
              </span>
            </div>
            <input
              type="range"
              min={65}
              max={95}
              value={daemonSettings.ramThresholdPercent}
              onChange={(e) =>
                onChangeDaemonSettings({ ramThresholdPercent: Number(e.target.value) })
              }
              className="h-1.5 w-full cursor-pointer accent-[#141416]"
              aria-label={t.settings.ramThreshold}
            />
          </div>

          <div className="aegis-subtle-surface rounded-2xl p-3.5">
            <div className="mb-2 flex items-center justify-between text-xs">
              <span className="aegis-text-secondary font-medium">{t.platform.diskLowLabel}</span>
              <span className="aegis-text-primary font-semibold tabular-nums">
                {daemonSettings.diskThresholdGb} GB
              </span>
            </div>
            <input
              type="range"
              min={5}
              max={40}
              value={daemonSettings.diskThresholdGb}
              onChange={(e) =>
                onChangeDaemonSettings({ diskThresholdGb: Number(e.target.value) })
              }
              className="h-1.5 w-full cursor-pointer accent-[#141416]"
              aria-label={t.settings.diskThreshold}
            />
          </div>

          <div className="aegis-subtle-surface rounded-2xl p-3.5">
            <p className="aegis-text-secondary mb-2 text-xs font-medium">
              {t.settings.pollInterval}
            </p>
            <div className="grid grid-cols-2 gap-1 rounded-xl bg-zinc-500/10 p-1">
              {([2, 5] as const).map((sec) => (
                <button
                  key={sec}
                  type="button"
                  onClick={() => onChangeDaemonSettings({ pollIntervalSecs: sec })}
                  className={`rounded-lg py-1 text-[11px] font-semibold tabular-nums transition ${
                    daemonSettings.pollIntervalSecs === sec
                      ? "bg-[#141416] text-white shadow-xs"
                      : "aegis-text-secondary"
                  }`}
                >
                  {sec} {t.settings.seconds}
                </button>
              ))}
            </div>
          </div>
        </div>

        <p className="aegis-text-muted text-[11px]">{t.settings.guardrailsNote}</p>
      </section>

      {/* 4. Demo & Testing */}
      <section className="aegis-card space-y-3.5 rounded-[24px] p-5">
        <div className="flex flex-wrap items-center justify-between gap-3">
          <div className="flex items-center gap-2.5">
            <FlaskConical className="aegis-text-primary h-4 w-4" />
            <div>
              <h3 className="aegis-text-primary text-sm font-semibold">
                {t.settings.demoTitle}
              </h3>
              <p className="aegis-text-muted text-[11px]">
                {t.settings.demoSub}
              </p>
            </div>
          </div>

          <button
            type="button"
            onClick={() => onToggleSimulation(!simulationMode)}
            className={`rounded-full px-4 py-1.5 text-xs font-semibold transition ${
              simulationMode
                ? "bg-[#141416] text-white"
                : "aegis-subtle-surface aegis-text-primary"
            }`}
          >
            {simulationMode ? t.settings.simOn : t.settings.realTelemetry}
          </button>
        </div>

        <div className="flex flex-wrap gap-2">
          {scenarioOptions.map((sc) => (
            <button
              key={sc.id}
              type="button"
              onClick={() => onTriggerScenario(sc.id)}
              className="aegis-subtle-surface aegis-text-primary rounded-full px-3.5 py-1.5 text-xs font-medium transition hover:opacity-80"
            >
              {t.settings.testPrefix} {sc.label}
            </button>
          ))}
        </div>

        <div className="aegis-subtle-surface flex items-center justify-between rounded-2xl px-4 py-2.5">
          <div className="aegis-text-primary flex items-center gap-2 text-xs font-medium">
            <WifiOff className="aegis-text-muted h-3.5 w-3.5" />
            {t.settings.offlineLabel}
          </div>
          <button
            type="button"
            onClick={() => onToggleOffline(!offlineMode)}
            className={`rounded-full px-3 py-1 text-[11px] font-semibold transition ${
              offlineMode
                ? "border border-amber-500/35 bg-amber-500/15 text-amber-600"
                : "aegis-subtle-surface aegis-text-secondary"
            }`}
          >
            {offlineMode ? t.settings.offlineOnLabel : t.common.online}
          </button>
        </div>
      </section>

      {/* 5. About & Updates */}
      <section
        ref={aboutSectionRef}
        className={`aegis-card space-y-3.5 rounded-[24px] p-5 transition-all duration-300 ${
          highlightUpdates ? "ring-2 ring-emerald-500/70" : ""
        }`}
      >
        <div className="flex flex-wrap items-center justify-between gap-3">
          <div className="flex items-center gap-3">
            <AegisLogo size="md" />
            <div>
              <div className="flex flex-wrap items-center gap-2">
                <h3 className="aegis-text-primary text-sm font-semibold">
                  {t.settings.aboutTitle}
                </h3>
                {versionInfo.autoUpdaterConfigured && (
                  <span className="rounded-full bg-emerald-500/15 px-2 py-0.5 text-[10px] font-semibold text-emerald-600">
                    {t.settings.signedUpdateBadge}
                  </span>
                )}
              </div>
              <p className="aegis-text-muted text-[11px] tabular-nums">
                {t.settings.installedVersion}{" "}
                <strong className="aegis-text-primary">v{versionInfo.currentVersion}</strong>
                {` • ${versionInfo.isInstalledBuild ? t.settings.installedBuild : t.settings.devBuild}`}
              </p>
            </div>
          </div>

          <div className="flex flex-wrap items-center gap-2">
            <button
              type="button"
              disabled={updateChecking || updateInstalling}
              onClick={handleCheckUpdate}
              className="aegis-subtle-surface aegis-text-primary inline-flex items-center gap-1.5 rounded-full px-3.5 py-1.5 text-xs font-semibold transition hover:opacity-85 disabled:opacity-50"
            >
              <RefreshCw className={`h-3.5 w-3.5 ${updateChecking ? "animate-spin" : ""}`} />
              {updateChecking ? t.settings.checking : t.settings.checkUpdates}
            </button>

            {versionInfo.isInstalledBuild && (
              <button
                type="button"
                disabled={updateInstalling}
                onClick={handleLaunchUninstaller}
                className="aegis-subtle-surface inline-flex items-center gap-1.5 rounded-full px-3.5 py-1.5 text-xs font-medium text-rose-500 transition hover:bg-rose-500/12 disabled:opacity-50"
              >
                <Trash2 className="h-3.5 w-3.5" />
                {t.settings.uninstallBtn}
              </button>
            )}
          </div>
        </div>

        <div className="aegis-subtle-surface flex items-center justify-between gap-3 rounded-2xl px-4 py-2.5">
          <div>
            <p className="aegis-text-primary text-xs font-semibold">
              {t.settings.autoCheckUpdatesTitle}
            </p>
            <p className="aegis-text-muted text-[11px]">{t.settings.autoCheckUpdatesSub}</p>
          </div>
          <button
            type="button"
            onClick={() => onToggleAutoCheckUpdates(!autoCheckUpdates)}
            className={`shrink-0 rounded-full px-3.5 py-1 text-[11px] font-semibold transition ${
              autoCheckUpdates
                ? "bg-[#141416] text-white"
                : "aegis-subtle-surface aegis-text-secondary"
            }`}
          >
            {autoCheckUpdates ? t.common.enabled : t.common.disabled}
          </button>
        </div>

        {updateResult && (
          <div
            className={`space-y-2.5 rounded-2xl border px-4 py-3 text-xs ${
              updateResult.updateAvailable
                ? "border-emerald-500/35 bg-emerald-500/12"
                : "border-zinc-500/20 bg-zinc-500/8"
            }`}
          >
            <div className="flex flex-wrap items-center justify-between gap-3">
              <div className="min-w-0 flex-1">
                <div className="flex flex-wrap items-center gap-2">
                  {updateResult.updateAvailable && updateResult.latestVersion && (
                    <span className="rounded-full bg-emerald-500 px-2 py-0.5 text-[10px] font-bold text-white tabular-nums">
                      {t.settings.updateAvailable} → v{updateResult.latestVersion}
                    </span>
                  )}
                  <span className="aegis-text-muted text-[10.5px] tabular-nums">
                    {t.settings.checkedAt} {updateResult.checkedAt}
                  </span>
                </div>
                <p className="aegis-text-primary mt-1 text-xs">{updateResult.summary}</p>
                {updateResult.updateAvailable && !updateResult.canAutoInstall && (
                  <p className="aegis-text-muted mt-0.5 text-[10.5px]">
                    {t.settings.fallbackDownloadNote}
                  </p>
                )}
              </div>

              {updateResult.updateAvailable && updateResult.canAutoInstall && (
                <button
                  type="button"
                  disabled={updateInstalling}
                  onClick={() => {
                    if (onOpenUpdateModal) {
                      onOpenUpdateModal(updateResult);
                    } else {
                      handleInstallUpdate();
                    }
                  }}
                  className="inline-flex shrink-0 items-center gap-1.5 rounded-full bg-[#141416] px-4 py-1.5 text-xs font-semibold text-white transition hover:bg-zinc-800 disabled:opacity-50"
                >
                  <Download className="h-3.5 w-3.5" />
                  {t.settings.installAndRestart}
                </button>
              )}

              {updateResult.updateAvailable &&
                !updateResult.canAutoInstall &&
                (updateResult.downloadUrl || updateResult.releaseUrl) && (
                  <button
                    type="button"
                    onClick={() =>
                      handleOpenUpdateUrl((updateResult.downloadUrl || updateResult.releaseUrl)!)
                    }
                    className="inline-flex shrink-0 items-center gap-1.5 rounded-full bg-[#141416] px-4 py-1.5 text-xs font-semibold text-white transition hover:bg-zinc-800"
                  >
                    <Download className="h-3.5 w-3.5" />
                    {t.settings.downloadUpdate}
                  </button>
                )}
            </div>

            {updateProgress && (
              <div className="space-y-1.5 pt-1">
                <div className="flex items-center justify-between text-[11px] tabular-nums">
                  <span className="aegis-text-primary font-medium">
                    {updateProgress.phase === "verifying"
                      ? t.settings.verifyingUpdate
                      : updateProgress.phase === "installing"
                        ? t.settings.installingUpdate
                        : updateProgress.phase === "restarting"
                          ? t.settings.restartingUpdate
                          : t.settings.downloadingUpdate}
                  </span>
                  <span className="aegis-text-secondary font-mono">
                    {updateProgress.phase === "downloading" && updateProgress.totalBytes
                      ? `${(updateProgress.downloadedBytes / 1_048_576).toFixed(1)} MB / ${(updateProgress.totalBytes / 1_048_576).toFixed(1)} MB • ${updateProgress.percent}%`
                      : `${updateProgress.percent}%`}
                  </span>
                </div>
                <div className="h-2 w-full overflow-hidden rounded-full bg-zinc-500/20">
                  <div
                    className="h-full rounded-full bg-emerald-500 transition-all duration-200"
                    style={{ width: `${Math.min(100, Math.max(4, updateProgress.percent))}%` }}
                  />
                </div>
                {updateProgress.phase === "restarting" && (
                  <div className="flex justify-end pt-1">
                    <button
                      type="button"
                      onClick={() => void aegisBridge.restartApp()}
                      className="rounded-full bg-[#141416] px-3.5 py-1 text-[11px] font-semibold text-white"
                    >
                      {t.settings.restartToApply}
                    </button>
                  </div>
                )}
              </div>
            )}

            {updateResult.notes && updateResult.updateAvailable && (
              <details className="pt-1">
                <summary className="aegis-text-secondary cursor-pointer text-[11px] font-semibold">
                  {t.settings.releaseNotesLabel}
                </summary>
                <pre className="aegis-subtle-surface aegis-text-secondary mt-1.5 max-h-32 overflow-y-auto whitespace-pre-wrap rounded-xl p-2.5 font-sans text-[11px]">
                  {updateResult.notes}
                </pre>
              </details>
            )}
          </div>
        )}

        {updateError && (
          <p className="text-xs text-rose-500">
            {t.settings.updateFailedPrefix} {updateError}
          </p>
        )}

        {uninstallErr && (
          <p className="text-xs text-rose-500">{uninstallErr}</p>
        )}
      </section>
    </div>
  );
}
