import { useEffect, useState } from "react";
import {
  Activity,
  ChevronLeft,
  ChevronRight,
  Cpu,
  History,
  ListChecks,
  Server,
  Settings,
  ShieldCheck,
  Smartphone,
  Terminal,
  Wrench,
} from "lucide-react";
import { useI18n } from "../i18n/I18nContext";
import type { ActiveView, AgentState } from "../types/agent";

interface SidebarProps {
  activeView: ActiveView;
  agentState: AgentState;
  onSelectView: (view: ActiveView) => void;
}

export function Sidebar({ activeView, agentState, onSelectView }: SidebarProps) {
  const { t } = useI18n();
  const [manualCollapsed, setManualCollapsed] = useState<boolean | null>(null);
  const [narrowViewport, setNarrowViewport] = useState<boolean>(() =>
    typeof window !== "undefined" ? window.innerWidth < 1080 : false,
  );

  useEffect(() => {
    const onResize = () => {
      setNarrowViewport(window.innerWidth < 1080);
    };
    window.addEventListener("resize", onResize);
    return () => window.removeEventListener("resize", onResize);
  }, []);

  const isCompact = manualCollapsed ?? narrowViewport;
  const awaitingApproval = agentState === "AWAITING_HUMAN_APPROVAL";

  const primaryNav: Array<{
    id: ActiveView;
    label: string;
    icon: typeof Activity;
    badge?: string;
  }> = [
    { id: "health", label: t.nav.overview, icon: Activity },
    { id: "details", label: t.nav.details, icon: Cpu },
    { id: "maintenance", label: t.nav.maintenance, icon: Wrench },
    { id: "fleet", label: t.nav.fleet, icon: Server },
    {
      id: "plan",
      label: t.nav.actionPlan,
      icon: ListChecks,
      badge: awaitingApproval ? "HITL" : undefined,
    },
    { id: "trace", label: t.nav.executionTrace, icon: Terminal },
    { id: "rollback", label: t.nav.rollback, icon: History },
    { id: "remote", label: t.nav.remote, icon: Smartphone },
  ];

  return (
    <aside
      className={`aegis-sidebar flex shrink-0 flex-col justify-between rounded-[24px] p-3 transition-all duration-200 ${
        isCompact ? "w-[68px]" : "w-[220px]"
      }`}
    >
      <div className="space-y-5">
        <div
          className={`flex items-center ${
            isCompact ? "flex-col gap-2" : "justify-between px-1.5 pt-1"
          }`}
        >
          <div className="flex items-center gap-2.5">
            <div className="flex h-9 w-9 shrink-0 items-center justify-center rounded-2xl bg-[#141416] text-white shadow-sm">
              <ShieldCheck className="h-4.5 w-4.5" />
            </div>
            {!isCompact && (
              <div className="min-w-0">
                <p className="aegis-text-primary truncate text-sm font-bold tracking-tight">
                  AegisPC
                </p>
                <p className="aegis-text-muted truncate text-[11px]">{t.nav.tagline}</p>
              </div>
            )}
          </div>

          <button
            type="button"
            onClick={() => setManualCollapsed(!isCompact)}
            title={isCompact ? t.nav.expandSidebar : t.nav.collapseSidebar}
            aria-label={isCompact ? t.nav.expandSidebar : t.nav.collapseSidebar}
            className="aegis-subtle-surface aegis-text-muted inline-flex h-6 w-6 items-center justify-center rounded-full transition hover:opacity-90"
          >
            {isCompact ? (
              <ChevronRight className="h-3.5 w-3.5" />
            ) : (
              <ChevronLeft className="h-3.5 w-3.5" />
            )}
          </button>
        </div>

        <nav className="space-y-1.5" aria-label={t.nav.overview}>
          {primaryNav.map((item) => {
            const Icon = item.icon;
            const isActive = activeView === item.id;
            return (
              <button
                key={item.id}
                type="button"
                title={isCompact ? item.label : undefined}
                onClick={() => onSelectView(item.id)}
                className={`group relative flex w-full items-center rounded-2xl py-2.5 text-xs font-semibold transition-all duration-200 ${
                  isCompact ? "justify-center px-0" : "justify-between px-3.5"
                } ${
                  isActive
                    ? "bg-[#141416] text-white shadow-sm"
                    : "aegis-text-secondary hover:bg-zinc-500/10"
                }`}
              >
                <span className="flex items-center gap-2.5">
                  <Icon className="h-4 w-4 shrink-0" />
                  {!isCompact && <span>{item.label}</span>}
                </span>

                {item.badge && !isCompact && (
                  <span className="rounded-full bg-amber-400 px-2 py-0.5 text-[10px] font-bold text-zinc-950">
                    {item.badge}
                  </span>
                )}

                {item.badge && isCompact && (
                  <span className="absolute right-2 top-2 h-2 w-2 rounded-full bg-amber-400" />
                )}

                {isCompact && (
                  <span className="aegis-sticky-glass aegis-text-primary pointer-events-none absolute left-full z-30 ml-2.5 hidden whitespace-nowrap rounded-xl px-2.5 py-1 text-[11px] font-semibold group-hover:block">
                    {item.label}
                  </span>
                )}
              </button>
            );
          })}
        </nav>
      </div>

      <div className="border-t border-zinc-500/12 pt-3">
        <button
          type="button"
          title={isCompact ? t.nav.settings : undefined}
          onClick={() => onSelectView("settings")}
          className={`group relative flex w-full items-center rounded-2xl py-2.5 text-xs font-semibold transition-all duration-200 ${
            isCompact ? "justify-center px-0" : "gap-2.5 px-3.5"
          } ${
            activeView === "settings"
              ? "bg-[#141416] text-white shadow-sm"
              : "aegis-text-secondary hover:bg-zinc-500/10"
          }`}
        >
          <Settings className="h-4 w-4 shrink-0" />
          {!isCompact && <span>{t.nav.settings}</span>}
          {isCompact && (
            <span className="aegis-sticky-glass aegis-text-primary pointer-events-none absolute left-full z-30 ml-2.5 hidden whitespace-nowrap rounded-xl px-2.5 py-1 text-[11px] font-semibold group-hover:block">
              {t.nav.settings}
            </span>
          )}
        </button>
      </div>
    </aside>
  );
}
