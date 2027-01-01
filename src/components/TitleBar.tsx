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
import { formatMessage } from "../i18n/format";
import { aegisBridge } from "../services/aegisBridge";
import type { ActiveView, AgentState, GlassTheme } from "../types/agent";
import { AegisLogo } from "./AegisLogo";
import { TourHelpButton } from "./OnboardingTour";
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
            <span className="hidden sm:inline tabular-nums">
              {formatMessage(t.titleBar.remoteChipLabel, { count: remoteClients })}
            </span>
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
        <TourHelpButton onClick={onReplayTour} />
        <button
          type="button"
          onClick={onTogglePill}
          title={pillOpen ? t.titleBar.pillCloseTooltip : t.titleBar.pillOpenTooltip}
          aria-label={t.titleBar.togglePillAria}
          className={`inline-flex h-8 w-8 items-center justify-center rounded-full border transition-all duration-200 ${
            pillOpen
              ? "border-[#141416] bg-[#141416] text-white"
              : "aegis-subtle-surface aegis-text-primary hover:opacity-85"
          }`}
        >
          <PictureInPicture2 className="h-3.5 w-3.5" />
        </button>

        <button
          type="button"
          onClick={onToggleTheme}
          title={glassTheme === "light" ? t.titleBar.themeToDark : t.titleBar.themeToLight}
          aria-label={t.titleBar.toggleThemeAria}
          className="aegis-subtle-surface aegis-text-primary inline-flex h-8 w-8 items-center justify-center rounded-full transition hover:opacity-85"
        >
          {glassTheme === "light" ? (
            <Moon className="h-3.5 w-3.5" />
          ) : (
            <Sun className="h-3.5 w-3.5" />
          )}
        </button>

        <button
          type="button"
          onClick={onToggleTraceDrawer}
          title={t.titleBar.traceDrawerTooltip}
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

        <div className="ml-1 flex items-center gap-1 border-l border-zinc-500/18 pl-2">
          <button
            type="button"
            aria-label={t.titleBar.minimizeTooltip}
            title={t.titleBar.minimizeTooltip}
            onClick={() => void aegisBridge.minimizeWindow()}
            className="aegis-subtle-surface aegis-text-primary inline-flex h-7 w-7 items-center justify-center rounded-full transition hover:opacity-80"
          >
            <Minus className="h-3.5 w-3.5" />
          </button>
          <button
            type="button"
            aria-label={t.titleBar.maximizeTooltip}
            title={t.titleBar.maximizeTooltip}
            onClick={() => void aegisBridge.toggleMaximizeWindow()}
            className="aegis-subtle-surface aegis-text-primary inline-flex h-7 w-7 items-center justify-center rounded-full transition hover:opacity-80"
          >
            <Square className="h-3 w-3" />
          </button>
          <button
            type="button"
            aria-label={t.titleBar.closeToTrayTooltip}
            title={t.titleBar.closeToTrayTooltip}
            onClick={() => void aegisBridge.closeToTray()}
            className="aegis-subtle-surface aegis-text-primary inline-flex h-7 w-7 items-center justify-center rounded-full transition hover:border-rose-500/40 hover:bg-rose-500/20 hover:text-rose-500"
          >
            <X className="h-3.5 w-3.5" />
          </button>
        </div>
      </div>
    </header>
  );
}
