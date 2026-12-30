import { useEffect, useMemo, useRef, useState } from "react";
import {
  Activity,
  Cpu,
  FlaskConical,
  History,
  Layers,
  ListChecks,
  MessageSquare,
  Monitor,
  Moon,
  PictureInPicture2,
  Play,
  Search,
  Server,
  Settings,
  Smartphone,
  Sun,
  Terminal,
  Wrench,
  Zap,
} from "lucide-react";
import { useI18n } from "../i18n/I18nContext";
import type {
  ActiveView,
  DetailsSubTab,
  GlassTheme,
  PlatformInfo,
  SimulationScenarioId,
  WindowMaterial,
} from "../types/agent";

interface CommandItem {
  id: string;
  label: string;
  section: string;
  keywords: string;
  icon: typeof Activity;
  action: () => void;
}

interface CommandPaletteProps {
  open: boolean;
  glassTheme: GlassTheme;
  platform: PlatformInfo;
  onClose: () => void;
  onNavigate: (view: ActiveView) => void;
  onOpenDetailsSubTab?: (subTab: DetailsSubTab) => void;
  onRunFocusBoost?: () => void;
  onTogglePill?: () => void;
  onRunDeepAudit: () => void;
  onTriggerScenario: (id: SimulationScenarioId) => void;
  onToggleTheme: () => void;
  onChangeMaterial: (material: WindowMaterial) => void;
}

export function CommandPalette({
  open,
  glassTheme,
  platform,
  onClose,
  onNavigate,
  onOpenDetailsSubTab,
  onRunFocusBoost,
  onTogglePill,
  onRunDeepAudit,
  onTriggerScenario,
  onToggleTheme,
  onChangeMaterial,
}: CommandPaletteProps) {
  const { t } = useI18n();
  const capabilities = platform.capabilities;
  const [query, setQuery] = useState("");
  const [selectedIndex, setSelectedIndex] = useState(0);
  const inputRef = useRef<HTMLInputElement | null>(null);

  const commands = useMemo<CommandItem[]>(
    () => [
      {
        id: "deep-audit",
        label: t.commandPalette.deepAudit,
        section: t.commandPalette.secAgent,
        keywords: "audit scan deep cpu ram startup",
        icon: Play,
        action: onRunDeepAudit,
      },
      ...(capabilities.ramTrim
        ? [
            {
              id: "focus-boost",
              label: t.commandPalette.focusBoost,
              section: t.commandPalette.secQuick,
              keywords: "focus boost ram trim free memory ctrl shift b",
              icon: Zap,
              action: () => onRunFocusBoost?.(),
            },
          ]
        : []),
      {
        id: "toggle-pill",
        label: t.commandPalette.togglePill,
        section: t.commandPalette.secQuick,
        keywords: "floating pill dynamic island hud widget ctrl shift p",
        icon: PictureInPicture2,
        action: () => onTogglePill?.(),
      },
      {
        id: "nav-health",
        label: t.commandPalette.openOverview,
        section: t.commandPalette.secNav,
        keywords: "overview dashboard home health",
        icon: Activity,
        action: () => onNavigate("health"),
      },
      {
        id: "nav-details",
        label: t.commandPalette.openDetails,
        section: t.commandPalette.secNav,
        keywords: "details monitor task manager cpu gpu thermal network processes startup services",
        icon: Cpu,
        action: () => onNavigate("details"),
      },
      {
        id: "nav-maintenance",
        label: t.commandPalette.openMaintenance,
        section: t.commandPalette.secNav,
        keywords: "maintenance cleaner cache temp crash event log driver winget power plan",
        icon: Wrench,
        action: () => onNavigate("maintenance"),
      },
      {
        id: "nav-fleet",
        label: t.commandPalette.openFleet,
        section: t.commandPalette.secNav,
        keywords: "fleet multi pc lan server client hub lab admin watchlist",
        icon: Server,
        action: () => onNavigate("fleet"),
      },
      {
        id: "nav-details-processes",
        label: t.commandPalette.openProcesses,
        section: t.commandPalette.secNav,
        keywords: "processes grouped ram cpu apps",
        icon: Cpu,
        action: () =>
          onOpenDetailsSubTab ? onOpenDetailsSubTab("processes") : onNavigate("details"),
      },
      {
        id: "nav-details-network",
        label: t.commandPalette.openNetwork,
        section: t.commandPalette.secNav,
        keywords: "network internet mbps bandwidth wifi speed",
        icon: Cpu,
        action: () =>
          onOpenDetailsSubTab ? onOpenDetailsSubTab("network") : onNavigate("details"),
      },
      {
        id: "nav-remote",
        label: t.commandPalette.openRemote,
        section: t.commandPalette.secNav,
        keywords: "remote phone qr cloudflared tunnel wifi",
        icon: Smartphone,
        action: () => onNavigate("remote"),
      },
      {
        id: "nav-chat",
        label: t.commandPalette.openChat,
        section: t.commandPalette.secAgent,
        keywords: "chat ai assistant ask question troubleshoot",
        icon: MessageSquare,
        action: () => onNavigate("chat"),
      },
      {
        id: "nav-about",
        label: t.commandPalette.openAbout,
        section: t.commandPalette.secNav,
        keywords: "about computer specs hardware cpu ram slots gpu battery bios",
        icon: Monitor,
        action: () =>
          onOpenDetailsSubTab ? onOpenDetailsSubTab("about") : onNavigate("details"),
      },
      {
        id: "nav-plan",
        label: t.commandPalette.openPlan,
        section: t.commandPalette.secNav,
        keywords: "action plan hitl approval",
        icon: ListChecks,
        action: () => onNavigate("plan"),
      },
      {
        id: "nav-trace",
        label: t.commandPalette.openTrace,
        section: t.commandPalette.secNav,
        keywords: "execution trace logs tools",
        icon: Terminal,
        action: () => onNavigate("trace"),
      },
      {
        id: "nav-rollback",
        label: t.commandPalette.openRollback,
        section: t.commandPalette.secNav,
        keywords: "rollback history snapshots undo restore point",
        icon: History,
        action: () => onNavigate("rollback"),
      },
      {
        id: "nav-settings",
        label: t.commandPalette.openSettings,
        section: t.commandPalette.secNav,
        keywords: "settings appearance opacity contrast admin language",
        icon: Settings,
        action: () => onNavigate("settings"),
      },
      {
        id: "sim-crash",
        label: t.commandPalette.simCrash,
        section: t.commandPalette.secSim,
        keywords: "simulation crash figma 0xc0000005 event",
        icon: FlaskConical,
        action: () => onTriggerScenario("app_crash_0xc0000005"),
      },
      {
        id: "sim-ram",
        label: t.commandPalette.simRam,
        section: t.commandPalette.secSim,
        keywords: "simulation ram bottleneck startup bloat",
        icon: FlaskConical,
        action: () => onTriggerScenario("ram_bottleneck_bloat"),
      },
      {
        id: "sim-driver",
        label: t.commandPalette.simDriver,
        section: t.commandPalette.secSim,
        keywords: "simulation driver winget dns",
        icon: FlaskConical,
        action: () => onTriggerScenario("outdated_driver_winget"),
      },
      {
        id: "toggle-theme",
        label: glassTheme === "light" ? t.commandPalette.themeDark : t.commandPalette.themeLight,
        section: t.commandPalette.secAppearance,
        keywords: "theme dark light frost glass",
        icon: glassTheme === "light" ? Moon : Sun,
        action: onToggleTheme,
      },
      {
        id: "mat-acrylic",
        label: t.commandPalette.matAcrylic,
        section: t.commandPalette.secAppearance,
        keywords: "acrylic material glass",
        icon: Layers,
        action: () => onChangeMaterial("acrylic"),
      },
      ...(capabilities.nativeMica
        ? [
            {
              id: "mat-mica",
              label: t.commandPalette.matMica,
              section: t.commandPalette.secAppearance,
              keywords: "mica blur material glass",
              icon: Layers,
              action: () => onChangeMaterial("mica"),
            },
          ]
        : []),
      {
        id: "mat-solid",
        label: t.commandPalette.matSolid,
        section: t.commandPalette.secAppearance,
        keywords: "solid opaque material",
        icon: Layers,
        action: () => onChangeMaterial("solid"),
      },
    ],
    [
      capabilities.nativeMica,
      capabilities.ramTrim,
      glassTheme,
      onChangeMaterial,
      onNavigate,
      onOpenDetailsSubTab,
      onRunDeepAudit,
      onRunFocusBoost,
      onTogglePill,
      onToggleTheme,
      onTriggerScenario,
      t,
    ],
  );

  const filtered = useMemo(() => {
    const q = query.trim().toLowerCase();
    if (!q) return commands;
    return commands.filter(
      (cmd) =>
        cmd.label.toLowerCase().includes(q) ||
        cmd.section.toLowerCase().includes(q) ||
        cmd.keywords.toLowerCase().includes(q),
    );
  }, [commands, query]);

  useEffect(() => {
    if (!open) return;
    setQuery("");
    setSelectedIndex(0);
    const id = window.setTimeout(() => inputRef.current?.focus(), 20);
    return () => window.clearTimeout(id);
  }, [open]);

  useEffect(() => {
    if (!open) return;
    const handleKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.preventDefault();
        onClose();
      } else if (e.key === "ArrowDown") {
        e.preventDefault();
        setSelectedIndex((idx) => (filtered.length === 0 ? 0 : (idx + 1) % filtered.length));
      } else if (e.key === "ArrowUp") {
        e.preventDefault();
        setSelectedIndex((idx) =>
          filtered.length === 0 ? 0 : (idx - 1 + filtered.length) % filtered.length,
        );
      } else if (e.key === "Enter" && filtered[selectedIndex]) {
        e.preventDefault();
        filtered[selectedIndex].action();
        onClose();
      }
    };
    window.addEventListener("keydown", handleKey);
    return () => window.removeEventListener("keydown", handleKey);
  }, [filtered, onClose, open, selectedIndex]);

  if (!open) return null;

  return (
    <div
      className="fixed inset-0 z-50 flex items-start justify-center bg-black/25 px-4 pt-20 backdrop-blur-sm"
      onClick={onClose}
    >
      <div
        className="aegis-sticky-glass w-full max-w-xl overflow-hidden rounded-[24px]"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="flex items-center gap-3 border-b border-zinc-500/15 px-4 py-3.5">
          <Search className="aegis-text-muted h-4 w-4 shrink-0" />
          <input
            ref={inputRef}
            type="text"
            value={query}
            onChange={(e) => {
              setQuery(e.target.value);
              setSelectedIndex(0);
            }}
            placeholder={t.commandPalette.placeholder}
            className="aegis-text-primary w-full bg-transparent text-sm outline-none placeholder:text-zinc-400"
          />
          <kbd className="aegis-subtle-surface aegis-text-muted rounded-md px-1.5 py-0.5 font-mono text-[10px]">
            ESC
          </kbd>
        </div>

        <div className="aegis-scroll max-h-80 overflow-y-auto p-2">
          {filtered.length === 0 ? (
            <p className="aegis-text-muted py-8 text-center text-xs">{t.commandPalette.empty}</p>
          ) : (
            filtered.map((cmd, idx) => {
              const Icon = cmd.icon;
              const isSelected = idx === selectedIndex;
              return (
                <button
                  key={cmd.id}
                  type="button"
                  onMouseEnter={() => setSelectedIndex(idx)}
                  onClick={() => {
                    cmd.action();
                    onClose();
                  }}
                  className={`flex w-full items-center justify-between rounded-2xl px-3.5 py-2.5 text-left text-xs transition ${
                    isSelected
                      ? "bg-[#141416] text-white"
                      : "aegis-text-primary hover:bg-zinc-500/10"
                  }`}
                >
                  <span className="flex items-center gap-2.5 font-medium">
                    <Icon className="h-4 w-4 shrink-0" />
                    {cmd.label}
                  </span>
                  <span
                    className={`text-[10px] font-medium ${
                      isSelected ? "text-zinc-300" : "aegis-text-muted"
                    }`}
                  >
                    {cmd.section}
                  </span>
                </button>
              );
            })
          )}
        </div>
      </div>
    </div>
  );
}
