import {
  FlaskConical,
  Minus,
  Moon,
  PanelRight,
  Search,
  Square,
  Sun,
  WifiOff,
  X,
} from "lucide-react";
import { aegisBridge } from "../services/aegisBridge";
import type { AgentState, GlassTheme } from "../types/agent";
import { AgentStatePill } from "./ui/StateBadge";

interface TitleBarProps {
  agentState: AgentState;
  glassTheme: GlassTheme;
  simulationMode: boolean;
  offlineMode: boolean;
  traceOpen: boolean;
  traceCount: number;
  onOpenCommandPalette: () => void;
  onToggleTheme: () => void;
  onToggleTraceDrawer: () => void;
}

export function TitleBar({
  agentState,
  glassTheme,
  simulationMode,
  offlineMode,
  traceOpen,
  traceCount,
  onOpenCommandPalette,
  onToggleTheme,
  onToggleTraceDrawer,
}: TitleBarProps) {
  const showActiveState = agentState !== "MONITORING" && agentState !== "COMPLETED";

  return (
    <header
      data-tauri-drag-region
      className="flex h-13 shrink-0 items-center justify-between gap-3 border-b border-zinc-500/12 px-4 md:px-5"
    >
      <div data-tauri-drag-region className="flex min-w-0 items-center gap-2.5">
        <span
          data-tauri-drag-region
          className="aegis-glass-heading truncate text-sm font-semibold tracking-tight"
        >
          Selamat Datang di AegisPC
        </span>

        {showActiveState && <AgentStatePill state={agentState} />}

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

      <div className="flex shrink-0 items-center gap-1.5">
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
