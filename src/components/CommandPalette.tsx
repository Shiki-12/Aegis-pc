import { useEffect, useMemo, useRef, useState } from "react";
import {
  Activity,
  Cpu,
  FlaskConical,
  History,
  Layers,
  ListChecks,
  Moon,
  PictureInPicture2,
  Play,
  Search,
  Settings,
  Smartphone,
  Sun,
  Terminal,
  Wrench,
  Zap,
} from "lucide-react";
import type {
  ActiveView,
  DetailsSubTab,
  GlassTheme,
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
  const [query, setQuery] = useState("");
  const [selectedIndex, setSelectedIndex] = useState(0);
  const inputRef = useRef<HTMLInputElement | null>(null);

  const commands = useMemo<CommandItem[]>(
    () => [
      {
        id: "deep-audit",
        label: "Run Deep Audit",
        section: "Aksi Agen",
        keywords: "audit scan deep cpu ram startup",
        icon: Play,
        action: onRunDeepAudit,
      },
      {
        id: "focus-boost",
        label: "Focus Boost — Bebaskan RAM (Ctrl+Shift+B)",
        section: "Aksi Cepat",
        keywords: "focus boost ram trim free memory cepat ringan ctrl shift b",
        icon: Zap,
        action: () => onRunFocusBoost?.(),
      },
      {
        id: "toggle-pill",
        label: "Toggle Floating Pill HUD (Ctrl+Shift+P)",
        section: "Aksi Cepat",
        keywords: "floating pill dynamic island hud widget notch ctrl shift p",
        icon: PictureInPicture2,
        action: () => onTogglePill?.(),
      },
      {
        id: "nav-health",
        label: "Buka Overview (Health Dashboard)",
        section: "Navigasi",
        keywords: "overview dashboard home health",
        icon: Activity,
        action: () => onNavigate("health"),
      },
      {
        id: "nav-details",
        label: "Buka Details (System Monitor & Task Manager)",
        section: "Navigasi",
        keywords: "details monitor task manager cpu gpu thermal network processes startup services",
        icon: Cpu,
        action: () => onNavigate("details"),
      },
      {
        id: "nav-maintenance",
        label: "Buka Perawatan (Cleaner, Crash Log, Driver & Update)",
        section: "Navigasi",
        keywords: "perawatan maintenance cleaner junk cache temp crash event log driver winget power plan",
        icon: Wrench,
        action: () => onNavigate("maintenance"),
      },
      {
        id: "nav-details-processes",
        label: "Details → Processes (Grouped Heavy Apps)",
        section: "Navigasi",
        keywords: "processes berat grouped ram cpu apps",
        icon: Cpu,
        action: () =>
          onOpenDetailsSubTab ? onOpenDetailsSubTab("processes") : onNavigate("details"),
      },
      {
        id: "nav-details-network",
        label: "Details → Network (Penyedot Internet Mbps)",
        section: "Navigasi",
        keywords: "network internet mbps bandwidth wifi speed",
        icon: Cpu,
        action: () =>
          onOpenDetailsSubTab ? onOpenDetailsSubTab("network") : onNavigate("details"),
      },
      {
        id: "nav-remote",
        label: "Buka Remote Phone Monitor (QR & Tunnel)",
        section: "Navigasi",
        keywords: "remote phone hp qr cloudflared tunnel wifi",
        icon: Smartphone,
        action: () => onNavigate("remote"),
      },
      {
        id: "nav-plan",
        label: "Buka Action Plan Console",
        section: "Navigasi",
        keywords: "action plan hitl approval",
        icon: ListChecks,
        action: () => onNavigate("plan"),
      },
      {
        id: "nav-trace",
        label: "Buka Live Execution Trace",
        section: "Navigasi",
        keywords: "execution trace logs tools",
        icon: Terminal,
        action: () => onNavigate("trace"),
      },
      {
        id: "nav-rollback",
        label: "Buka Rollback History",
        section: "Navigasi",
        keywords: "rollback history snapshots undo",
        icon: History,
        action: () => onNavigate("rollback"),
      },
      {
        id: "nav-settings",
        label: "Buka Settings",
        section: "Navigasi",
        keywords: "settings appearance opacity contrast admin",
        icon: Settings,
        action: () => onNavigate("settings"),
      },
      {
        id: "sim-crash",
        label: "Inject Simulasi: App Crash 0xc0000005",
        section: "Judge Simulation",
        keywords: "simulasi crash figma 0xc0000005 event",
        icon: FlaskConical,
        action: () => onTriggerScenario("app_crash_0xc0000005"),
      },
      {
        id: "sim-ram",
        label: "Inject Simulasi: RAM Bottleneck 89%",
        section: "Judge Simulation",
        keywords: "simulasi ram bottleneck startup bloat",
        icon: FlaskConical,
        action: () => onTriggerScenario("ram_bottleneck_bloat"),
      },
      {
        id: "sim-driver",
        label: "Inject Simulasi: Outdated Driver & Winget",
        section: "Judge Simulation",
        keywords: "simulasi driver winget dns",
        icon: FlaskConical,
        action: () => onTriggerScenario("outdated_driver_winget"),
      },
      {
        id: "toggle-theme",
        label:
          glassTheme === "light"
            ? "Switch ke Dark Smoked Glass"
            : "Switch ke Light Frost Glass",
        section: "Tampilan",
        keywords: "theme dark light frost glass",
        icon: glassTheme === "light" ? Moon : Sun,
        action: onToggleTheme,
      },
      {
        id: "mat-acrylic",
        label: "Material Kaca: Acrylic (Frosted)",
        section: "Tampilan",
        keywords: "acrylic material glass",
        icon: Layers,
        action: () => onChangeMaterial("acrylic"),
      },
      {
        id: "mat-mica",
        label: "Material Kaca: Mica / Soft Blur",
        section: "Tampilan",
        keywords: "mica blur material glass",
        icon: Layers,
        action: () => onChangeMaterial("mica"),
      },
      {
        id: "mat-solid",
        label: "Material Kaca: Solid",
        section: "Tampilan",
        keywords: "solid opaque material",
        icon: Layers,
        action: () => onChangeMaterial("solid"),
      },
    ],
    [
      glassTheme,
      onChangeMaterial,
      onNavigate,
      onOpenDetailsSubTab,
      onRunDeepAudit,
      onRunFocusBoost,
      onTogglePill,
      onToggleTheme,
      onTriggerScenario,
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
            placeholder="Cari perintah, navigasi, simulasi, atau tampilan..."
            className="aegis-text-primary w-full bg-transparent text-sm outline-none placeholder:text-zinc-400"
          />
          <kbd className="aegis-subtle-surface aegis-text-muted rounded-md px-1.5 py-0.5 font-mono text-[10px]">
            ESC
          </kbd>
        </div>

        <div className="aegis-scroll max-h-80 overflow-y-auto p-2">
          {filtered.length === 0 ? (
            <p className="aegis-text-muted py-8 text-center text-xs">
              Tidak ada perintah yang cocok dengan "{query}".
            </p>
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
