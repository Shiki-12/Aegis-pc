import {
  FlaskConical,
  Minus,
  Moon,
  PanelRight,
  PictureInPicture2,
  Smartphone,
  Square,
  Sun,
  WifiOff,
  X,
} from "lucide-react";
import { useI18n } from "../i18n/I18nContext";
import { aegisBridge } from "../services/aegisBridge";
import type { ActiveView, AgentState, GlassTheme } from "../types/agent";
import { AegisLogo } from "./AegisLogo";
import { TourHelpButton } from "./OnboardingTour";
import { HoverTip } from "./ui/HoverTip";
import { AgentStatePill } from "./ui/StateBadge";

interface TitleBarProps {
  activeView: ActiveView;
  agentState: AgentState;
  glassTheme: GlassTheme;
  simulationMode: boolean;
  offlineMode: boolean;
  remoteRunning: boolean;
  remoteClients: number;
  pillOpen: boolean;
  traceOpen: boolean;
  traceCount: number;
  onOpenRemote: () => void;
  onTogglePill: () => void;
  onToggleTheme: () => void;
  onToggleTraceDrawer: () => void;
  onReplayTour: () => void;
}

export function TitleBar({
  activeView,
  agentState,
  glassTheme,
  simulationMode,
  offlineMode,
  remoteRunning,
  remoteClients,
  pillOpen,
  traceOpen,
  traceCount,
  onOpenRemote,
  onTogglePill,
  onToggleTheme,
  onToggleTraceDrawer,
  onReplayTour,
}: TitleBarProps) {
  const { t } = useI18n();
  const showActiveState = agentState !== "MONITORING" && agentState !== "COMPLETED";

  const viewTitles: Record<ActiveView, string> = {
    health: t.titleBar.health,
    details: t.titleBar.details,
    maintenance: t.titleBar.maintenance,
    fleet: t.titleBar.fleet,
    chat: t.titleBar.chat,
    plan: t.titleBar.plan,
    trace: t.titleBar.trace,
    rollback: t.titleBar.rollback,
    remote: t.titleBar.remote,
    account: t.titleBar.account,
    settings: t.titleBar.settings,
  };

  return (
    <header className="flex h-13 shrink-0 items-center justify-between gap-2 border-b border-zinc-500/12 px-4 md:px-5">
      <div className="flex min-w-0 items-center gap-2.5">
        <AegisLogo size={20} className="pointer-events-none" />
        <span
          data-tauri-drag-region
          className="aegis-glass-heading cursor-default truncate text-sm font-semibold tracking-tight select-none"
        >
          {viewTitles[activeView]}
        </span>

        {showActiveState && (
          <div className="relative z-20 shrink-0">
            <AgentStatePill state={agentState} />
          </div>
        )}

        {remoteRunning && (
          <button
            type="button"
            onClick={onOpenRemote}
            title={t.titleBar.remoteChipTooltip}
            className="aegis-subtle-surface aegis-text-primary relative z-20 inline-flex shrink-0 items-center gap-1.5 rounded-full px-2.5 py-0.5 text-[11px] font-medium transition hover:opacity-85"
          >
            <span className="h-1.5 w-1.5 rounded-full bg-emerald-500" />
            <Smartphone className="h-3 w-3" />
            <span className="hidden sm:inline tabular-nums">Remote • {remoteClients}</span>
          </button>
        )}

        {simulationMode && (
          <span className="aegis-subtle-surface aegis-text-secondary inline-flex shrink-0 items-center gap-1.5 rounded-full px-2.5 py-0.5 text-[11px] font-medium">
            <FlaskConical className="h-3 w-3" />
            <span className="hidden sm:inline">{t.titleBar.simulationChip}</span>
          </span>
        )}

        {offlineMode && (
          <span className="inline-flex shrink-0 items-center gap-1.5 rounded-full border border-amber-500/35 bg-amber-500/15 px-2.5 py-0.5 text-[11px] font-medium text-amber-600">
            <WifiOff className="h-3 w-3" />
            <span className="hidden sm:inline">{t.titleBar.offlineChip}</span>
          </span>
        )}
      </div>

      <div
        data-tauri-drag-region
        className="h-full min-w-[24px] flex-1"
        aria-hidden="true"
      />

      <div className="relative z-20 flex shrink-0 items-center gap-1.5">
        <HoverTip label={t.tour.replayTooltip}>
          <TourHelpButton onClick={onReplayTour} />
        </HoverTip>
        <HoverTip label={pillOpen ? t.titleBar.pillCloseTooltip : t.titleBar.pillOpenTooltip}>
          <button
            type="button"
            data-tour="pill"
            onClick={onTogglePill}
            aria-label={pillOpen ? t.titleBar.pillCloseTooltip : t.titleBar.pillOpenTooltip}
            className={`inline-flex h-8 items-center justify-center gap-1.5 rounded-full border px-2.5 transition-all duration-200 ${
              pillOpen
                ? "border-[#141416] bg-[#141416] text-white"
                : glassTheme === "light"
                  ? "border-sky-600/35 bg-sky-500/12 text-sky-700 hover:bg-sky-500/20"
                  : "border-sky-400/35 bg-sky-500/12 text-sky-300 hover:bg-sky-500/20"
            }`}
          >
            <PictureInPicture2 className="h-3.5 w-3.5" />
            <span className="text-[10px] font-bold tracking-wide">
              {t.titleBar.pillChip}
            </span>
          </button>
        </HoverTip>

        <HoverTip label={glassTheme === "light" ? t.titleBar.themeToDark : t.titleBar.themeToLight}>
          <button
            type="button"
            onClick={onToggleTheme}
            aria-label={glassTheme === "light" ? t.titleBar.themeToDark : t.titleBar.themeToLight}
            className="aegis-subtle-surface aegis-text-primary inline-flex h-8 w-8 items-center justify-center rounded-full transition hover:opacity-85"
          >
            {glassTheme === "light" ? (
              <Moon className="h-3.5 w-3.5" />
            ) : (
              <Sun className="h-3.5 w-3.5" />
            )}
          </button>
        </HoverTip>

        <HoverTip label={t.titleBar.traceDrawerTooltip}>
          <button
            type="button"
            onClick={onToggleTraceDrawer}
            aria-label={t.titleBar.traceDrawerTooltip}
            className={`relative inline-flex h-8 w-8 items-center justify-center rounded-full border transition-all duration-200 ${
              traceOpen
                ? "border-[#141416] bg-[#141416] text-white"
                : "aegis-subtle-surface aegis-text-primary hover:opacity-85"
            }`}
          >
            <PanelRight className="h-4 w-4" />
            {traceCount > 1 && (
              <span className="absolute -right-0.5 -top-0.5 h-2 w-2 rounded-full bg-amber-500 ring-2 ring-white/80" />
            )}
          </button>
        </HoverTip>

        <div className="ml-1 flex items-center gap-1 border-l border-zinc-500/18 pl-2">
          <HoverTip label={t.titleBar.minimizeTooltip}>
            <button
              type="button"
              aria-label={t.titleBar.minimizeTooltip}
              onClick={() => void aegisBridge.minimizeWindow()}
              className="aegis-subtle-surface aegis-text-primary inline-flex h-7 w-7 items-center justify-center rounded-full transition hover:opacity-80"
            >
              <Minus className="h-3.5 w-3.5" />
            </button>
          </HoverTip>
          <HoverTip label={t.titleBar.maximizeTooltip}>
            <button
              type="button"
              aria-label={t.titleBar.maximizeTooltip}
              onClick={() => void aegisBridge.toggleMaximizeWindow()}
              className="aegis-subtle-surface aegis-text-primary inline-flex h-7 w-7 items-center justify-center rounded-full transition hover:opacity-80"
            >
              <Square className="h-3 w-3" />
            </button>
          </HoverTip>
          <HoverTip label={t.titleBar.closeToTrayTooltip}>
            <button
              type="button"
              aria-label={t.titleBar.closeToTrayTooltip}
              onClick={() => void aegisBridge.closeToTray()}
              className="aegis-subtle-surface aegis-text-primary inline-flex h-7 w-7 items-center justify-center rounded-full transition hover:border-rose-500/40 hover:bg-rose-500/20 hover:text-rose-500"
            >
              <X className="h-3.5 w-3.5" />
            </button>
          </HoverTip>
        </div>
      </div>
    </header>
  );
}
