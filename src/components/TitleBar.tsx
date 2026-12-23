import {
  FlaskConical,
  Minus,
  Moon,
  PanelRight,
  PictureInPicture2,
  Search,
  Smartphone,
  Square,
  Sun,
  WifiOff,
  X,
} from "lucide-react";
import { aegisBridge } from "../services/aegisBridge";
import type { ActiveView, AgentState, GlassTheme } from "../types/agent";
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
  onOpenCommandPalette: () => void;
  onOpenRemote: () => void;
  onTogglePill: () => void;
  onToggleTheme: () => void;
  onToggleTraceDrawer: () => void;
}

const VIEW_TITLES: Record<ActiveView, string> = {
  health: "Overview — AegisPC",
  details: "Details — System Monitor",
  maintenance: "Perawatan — Maintenance",
  plan: "Action Plan Console",
  trace: "Execution Trace",
  rollback: "Rollback History",
  remote: "Remote Phone Monitor",
  settings: "Settings",
};

/**
 * NOTE: In Tauri v2 Windows, NEVER place `<button>` or `<input>` inside a parent
 * element carrying `data-tauri-drag-region` because mouse-down gets intercepted
 * by the OS move handler. Only the title text and empty spacer carry the attribute.
 */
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
  onOpenCommandPalette,
  onOpenRemote,
  onTogglePill,
  onToggleTheme,
  onToggleTraceDrawer,
}: TitleBarProps) {
  const showActiveState = agentState !== "MONITORING" && agentState !== "COMPLETED";

  return (
    <header className="flex h-13 shrink-0 items-center justify-between gap-2 border-b border-zinc-500/12 px-4 md:px-5">
      {/* Left: non-interactive title drag region + sibling status chips */}
      <div className="flex min-w-0 items-center gap-2.5">
        <span
          data-tauri-drag-region
          className="aegis-glass-heading cursor-default truncate text-sm font-semibold tracking-tight select-none"
        >
          {VIEW_TITLES[activeView]}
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
            title="Remote Phone Monitor sedang aktif — klik untuk mengelola"
            className="aegis-subtle-surface aegis-text-primary relative z-20 inline-flex shrink-0 items-center gap-1.5 rounded-full px-2.5 py-0.5 text-[11px] font-medium transition hover:opacity-85"
          >
            <span className="h-1.5 w-1.5 rounded-full bg-emerald-500" />
            <Smartphone className="h-3 w-3" />
            <span className="hidden sm:inline tabular-nums">Remote • {remoteClients} HP</span>
          </button>
        )}

        {simulationMode && (
          <span className="aegis-subtle-surface aegis-text-secondary inline-flex shrink-0 items-center gap-1.5 rounded-full px-2.5 py-0.5 text-[11px] font-medium">
            <FlaskConical className="h-3 w-3" />
            <span className="hidden sm:inline">Simulation</span>
          </span>
        )}

        {offlineMode && (
          <span className="inline-flex shrink-0 items-center gap-1.5 rounded-full border border-amber-500/35 bg-amber-500/15 px-2.5 py-0.5 text-[11px] font-medium text-amber-600">
            <WifiOff className="h-3 w-3" />
            <span className="hidden sm:inline">Offline</span>
          </span>
        )}
      </div>

      {/* Center: Dedicated empty drag spacer (zero interactive descendants) */}
      <div
        data-tauri-drag-region
        className="h-full min-w-[24px] flex-1"
        aria-hidden="true"
      />

      {/* Right: Interactive controls strictly outside any drag region */}
      <div className="relative z-20 flex shrink-0 items-center gap-1.5">
        <button
          type="button"
          onClick={onOpenCommandPalette}
          title="Command Palette (Ctrl+K)"
          className="aegis-subtle-surface aegis-text-secondary inline-flex h-8 items-center gap-2 rounded-full px-2.5 text-xs font-medium transition hover:opacity-85"
        >
          <Search className="h-3.5 w-3.5" />
          <span className="hidden md:inline">Search</span>
          <kbd className="hidden rounded bg-zinc-500/15 px-1.5 py-0.5 font-mono text-[10px] md:inline">
            Ctrl K
          </kbd>
        </button>

        <button
          type="button"
          onClick={onTogglePill}
          title={
            pillOpen
              ? "Tutup Floating Pill (Dynamic HUD)"
              : "Buka Floating Pill (Dynamic HUD)"
          }
          aria-label="Toggle Floating Pill"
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
          title={
            glassTheme === "light"
              ? "Switch ke Dark Smoked Glass"
              : "Switch ke Light Frost Glass"
          }
          aria-label="Toggle Light/Dark Glass Theme"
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
          title="Execution Trace Drawer"
          aria-label="Toggle Execution Trace Drawer"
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
            aria-label="Minimize window"
            onClick={() => void aegisBridge.minimizeWindow()}
            className="aegis-subtle-surface aegis-text-primary inline-flex h-7 w-7 items-center justify-center rounded-full transition hover:opacity-80"
          >
            <Minus className="h-3.5 w-3.5" />
          </button>
          <button
            type="button"
            aria-label="Maximize or restore window"
            onClick={() => void aegisBridge.toggleMaximizeWindow()}
            className="aegis-subtle-surface aegis-text-primary inline-flex h-7 w-7 items-center justify-center rounded-full transition hover:opacity-80"
          >
            <Square className="h-3 w-3" />
          </button>
          <button
            type="button"
            aria-label="Close to system tray"
            title="Tutup ke System Tray (bebaskan RAM WebView)"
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
