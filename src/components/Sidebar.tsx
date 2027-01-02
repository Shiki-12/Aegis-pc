import { useEffect, useRef, useState, type ReactNode } from "react";
import { createPortal } from "react-dom";
import {
  Activity,
  ChevronDown,
  ChevronLeft,
  ChevronRight,
  Cpu,
  Download,
  History,
  ListChecks,
  LogOut,
  MessageSquare,
  RefreshCw,
  Search,
  Server,
  Settings,
  Smartphone,
  Sparkles,
  Terminal,
  Upload,
  User,
  UserCircle,
  Wrench,
  X,
} from "lucide-react";
import { useI18n } from "../i18n/I18nContext";
import { GoogleLogoIcon } from "./GoogleLogoIcon";
import { AegisLogo } from "./AegisLogo";
import { HoverTip } from "./ui/HoverTip";
import type {
  AccountStatus,
  ActiveView,
  AgentState,
  DetailsSubTab,
  FleetRole,
  MaintenanceSubTab,
} from "../types/agent";

const ACCORDION_STORAGE_KEY = "aegis.sidebar.accordions.v2";

interface AccordionState {
  ai: boolean;
  details: boolean;
  maintenance: boolean;
}

function loadAccordionState(): AccordionState {
  const fallback: AccordionState = { ai: false, details: false, maintenance: false };
  if (typeof window === "undefined") return fallback;
  try {
    const raw = window.localStorage.getItem(ACCORDION_STORAGE_KEY);
    if (!raw) return fallback;
    const parsed = JSON.parse(raw) as Partial<AccordionState>;
    return {
      ai: parsed.ai ?? false,
      details: parsed.details ?? false,
      maintenance: parsed.maintenance ?? false,
    };
  } catch {
    return fallback;
  }
}

interface SidebarProps {
  activeView: ActiveView;
  activeDetailsSubTab: DetailsSubTab;
  activeMaintenanceSubTab: MaintenanceSubTab;
  agentState: AgentState;
  traceCount: number;
  fleetRole: FleetRole;
  fleetOnlineCount: number;
  fleetTotalCount: number;
  remoteRunning: boolean;
  account: AccountStatus;
  accountBusy: boolean;
  onSelectView: (view: ActiveView) => void;
  onSelectDetailsSubTab: (subTab: DetailsSubTab) => void;
  onSelectMaintenanceSubTab: (subTab: MaintenanceSubTab) => void;
  onOpenCommandPalette: () => void;
  onSignInGoogle: () => void;
  onCancelAccountAction: () => void;
  onSyncCloud: () => void;
  onExportProfile: () => void;
  onImportProfileFile: () => void;
  onSignOut: () => void;
  tourHighlight?: "overview" | "details" | "chat" | "plan" | "pill" | "account" | null;
  chatRunIndicator?: "running" | "unread" | "approval" | null;
}

export function Sidebar({
  activeView,
  activeDetailsSubTab,
  activeMaintenanceSubTab,
  agentState,
  traceCount,
  fleetRole,
  fleetOnlineCount,
  fleetTotalCount,
  remoteRunning,
  account,
  accountBusy,
  onSelectView,
  onSelectDetailsSubTab,
  onSelectMaintenanceSubTab,
  onOpenCommandPalette,
  onSignInGoogle,
  onCancelAccountAction,
  onSyncCloud,
  onExportProfile,
  onImportProfileFile,
  onSignOut,
  tourHighlight = null,
  chatRunIndicator = null,
}: SidebarProps) {
  const { t } = useI18n();
  const [manualCollapsed, setManualCollapsed] = useState<boolean | null>(null);
  const [narrowViewport, setNarrowViewport] = useState<boolean>(() =>
    typeof window !== "undefined" ? window.innerWidth < 1080 : false,
  );
  const isCompact = manualCollapsed ?? narrowViewport;
  const [openGroups, setOpenGroups] = useState<AccordionState>(() => loadAccordionState());
  const [accountMenuOpen, setAccountMenuOpen] = useState(false);
  const [flyout, setFlyout] = useState<{
    key: keyof AccordionState;
    top: number;
    left: number;
  } | null>(null);
  const menuRef = useRef<HTMLDivElement | null>(null);
  const asideRef = useRef<HTMLElement | null>(null);
  const flyoutRef = useRef<HTMLDivElement | null>(null);
  const flyoutCloseTimer = useRef<number | null>(null);

  useEffect(() => {
    const onResize = () => setNarrowViewport(window.innerWidth < 1080);
    window.addEventListener("resize", onResize);
    return () => window.removeEventListener("resize", onResize);
  }, []);

  useEffect(() => {
    if (tourHighlight === "chat" || tourHighlight === "plan") {
      setOpenGroups((prev) => (prev.ai ? prev : { ...prev, ai: true }));
    }
    if (tourHighlight === "details") {
      setOpenGroups((prev) => (prev.details ? prev : { ...prev, details: true }));
    }
  }, [tourHighlight]);

  useEffect(() => {
    if (activeView === "maintenance" && !openGroups.maintenance) {
      setOpenGroups((prev) => {
        const next = { ...prev, maintenance: true };
        window.localStorage.setItem(ACCORDION_STORAGE_KEY, JSON.stringify(next));
        return next;
      });
    }
  }, [activeView, openGroups.maintenance]);

  useEffect(() => {
    if (!accountMenuOpen) return;
    const onClickOutside = (e: MouseEvent) => {
      if (menuRef.current && !menuRef.current.contains(e.target as Node)) {
        setAccountMenuOpen(false);
      }
    };
    window.addEventListener("mousedown", onClickOutside);
    return () => window.removeEventListener("mousedown", onClickOutside);
  }, [accountMenuOpen]);

  useEffect(() => {
    if (!isCompact) setFlyout(null);
  }, [isCompact]);

  useEffect(() => {
    if (!flyout) return;
    const onPointerDown = (event: MouseEvent) => {
      const target = event.target as Node;
      if (flyoutRef.current?.contains(target)) return;
      if (asideRef.current?.contains(target)) return;
      setFlyout(null);
    };
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") setFlyout(null);
    };
    window.addEventListener("mousedown", onPointerDown);
    window.addEventListener("keydown", onKeyDown);
    return () => {
      window.removeEventListener("mousedown", onPointerDown);
      window.removeEventListener("keydown", onKeyDown);
    };
  }, [flyout]);

  const toggleGroup = (key: keyof AccordionState) => {
    setOpenGroups((prev) => {
      const next = { ...prev, [key]: !prev[key] };
      window.localStorage.setItem(ACCORDION_STORAGE_KEY, JSON.stringify(next));
      return next;
    });
  };

  const chooseView = (view: ActiveView) => {
    onSelectView(view);
    setFlyout(null);
  };

  const chooseDetails = (subTab: DetailsSubTab) => {
    onSelectDetailsSubTab(subTab);
    setFlyout(null);
  };

  const chooseMaintenance = (subTab: MaintenanceSubTab) => {
    onSelectMaintenanceSubTab(subTab);
    setFlyout(null);
  };

  const clearFlyoutCloseTimer = () => {
    if (flyoutCloseTimer.current !== null) {
      window.clearTimeout(flyoutCloseTimer.current);
      flyoutCloseTimer.current = null;
    }
  };

  const openCompactFlyout = (key: keyof AccordionState, anchor: HTMLElement) => {
    clearFlyoutCloseTimer();
    const rect = anchor.getBoundingClientRect();
    const estimatedHeight = key === "details" ? 248 : 188;
    const top = Math.min(rect.top, Math.max(12, window.innerHeight - estimatedHeight - 12));
    setFlyout({ key, top, left: rect.right + 10 });
  };

  const scheduleCloseFlyout = () => {
    clearFlyoutCloseTimer();
    flyoutCloseTimer.current = window.setTimeout(() => setFlyout(null), 140);
  };

  const awaitingApproval = agentState === "AWAITING_HUMAN_APPROVAL";
  const chatIndicatorLabel =
    chatRunIndicator === "approval"
      ? t.nav.chatNeedsApproval
      : chatRunIndicator === "unread"
        ? t.nav.chatUnread
        : chatRunIndicator === "running"
          ? t.nav.chatRunning
          : null;
  const aiActive =
    activeView === "chat" ||
    activeView === "plan" ||
    activeView === "trace" ||
    activeView === "rollback";

  const statusText = accountBusy
    ? t.nav.syncing
    : account.signedIn
      ? account.lastSyncedAt
        ? `${t.nav.synced} • ${account.lastSyncedAt}`
        : account.lastSyncStatus || t.nav.synced
      : t.nav.localOnly;

  const detailsItems: Array<{ id: DetailsSubTab; label: string }> = [
    { id: "performance", label: t.details.tabPerformance },
    { id: "processes", label: t.details.tabProcesses },
    { id: "network", label: t.details.tabNetwork },
    { id: "startup", label: t.details.tabStartup },
    { id: "thermal", label: t.details.tabThermal },
    { id: "about", label: t.details.tabAbout },
  ];

  const maintenanceItems: Array<{ id: MaintenanceSubTab; label: string }> = [
    { id: "cleaner", label: t.maintenance.tabCleaner },
    { id: "crashes", label: t.maintenance.tabCrashes },
    { id: "drivers", label: t.maintenance.tabDrivers },
    { id: "updates", label: t.maintenance.tabUpdates },
  ];

  const compactTip = (label: string, node: ReactNode) =>
    isCompact ? (
      <HoverTip label={label} side="right" className="flex w-full">
        {node}
      </HoverTip>
    ) : (
      node
    );

  const flyoutTitle =
    flyout?.key === "ai"
      ? t.nav.aiAgent
      : flyout?.key === "details"
        ? t.nav.systemMonitor
        : t.nav.maintenance;

  const flyoutItems =
    flyout?.key === "ai"
      ? [
          {
            id: "chat",
            label: t.nav.chat,
            active: activeView === "chat",
            onClick: () => chooseView("chat"),
            badge: chatRunIndicator ? (chatRunIndicator === "running" ? "…" : "1") : null,
          },
          {
            id: "plan",
            label: t.nav.actionPlan,
            active: activeView === "plan",
            onClick: () => chooseView("plan"),
            badge: awaitingApproval ? "HITL" : null,
          },
          {
            id: "trace",
            label: t.nav.executionTrace,
            active: activeView === "trace",
            onClick: () => chooseView("trace"),
            badge: traceCount > 0 ? String(traceCount) : null,
          },
          {
            id: "rollback",
            label: t.nav.rollbackAudit,
            active: activeView === "rollback",
            onClick: () => chooseView("rollback"),
            badge: null,
          },
        ]
      : flyout?.key === "details"
        ? detailsItems.map((sub) => ({
            id: sub.id,
            label: sub.label,
            active: activeView === "details" && activeDetailsSubTab === sub.id,
            onClick: () => chooseDetails(sub.id),
            badge: null,
          }))
        : flyout?.key === "maintenance"
          ? maintenanceItems.map((sub) => ({
              id: sub.id,
              label: sub.label,
              active: activeView === "maintenance" && activeMaintenanceSubTab === sub.id,
              onClick: () => chooseMaintenance(sub.id),
              badge: null,
            }))
          : [];

  return (
    <>
      <aside
        ref={asideRef}
        className={`aegis-sidebar flex shrink-0 flex-col rounded-[24px] p-2.5 transition-all duration-200 ${
          isCompact ? "w-[68px]" : "w-[238px]"
        }`}
      >
        <div ref={menuRef} className="relative shrink-0">
          <div
            className={`flex items-center gap-1.5 ${
              isCompact ? "flex-col" : "justify-between"
            }`}
          >
            <button
              type="button"
              onClick={() => setAccountMenuOpen((o) => !o)}
              title={account.signedIn ? account.name : t.nav.localProfile}
              className={`aegis-subtle-surface flex min-w-0 flex-1 items-center rounded-2xl p-1.5 text-left transition hover:opacity-90 ${
                isCompact ? "justify-center" : "gap-2.5 pr-2"
              }`}
            >
              {account.picture ? (
                <img
                  src={account.picture}
                  alt={account.name}
                  className="h-8 w-8 shrink-0 rounded-xl object-cover"
                />
              ) : account.signedIn ? (
                <div className="flex h-8 w-8 shrink-0 items-center justify-center rounded-xl bg-[#141416] text-white shadow-xs">
                  <User className="h-4 w-4" />
                </div>
              ) : (
                <AegisLogo size={32} />
              )}

              {!isCompact && (
                <div className="min-w-0 flex-1">
                  <p className="aegis-text-primary truncate text-xs font-bold leading-tight">
                    {account.signedIn ? account.name : t.nav.localProfile}
                  </p>
                  <p className="aegis-text-muted truncate text-[10px] leading-tight">
                    {statusText}
                  </p>
                </div>
              )}
            </button>

            {accountBusy ? (
              <button
                type="button"
                onClick={onCancelAccountAction}
                title={t.account.cancelSync}
                aria-label={t.account.cancelSync}
                className="inline-flex h-6.5 w-6.5 shrink-0 items-center justify-center rounded-full border border-rose-500/30 bg-rose-500/15 text-rose-400 transition hover:bg-rose-500/25"
              >
                <X className="h-3.5 w-3.5" />
              </button>
            ) : (
              <HoverTip
                label={isCompact ? t.nav.expandSidebar : t.nav.collapseSidebar}
                side={isCompact ? "right" : "bottom"}
              >
                <button
                  type="button"
                  onClick={() => setManualCollapsed(!isCompact)}
                  aria-label={isCompact ? t.nav.expandSidebar : t.nav.collapseSidebar}
                  className="aegis-subtle-surface aegis-text-muted inline-flex h-6.5 w-6.5 shrink-0 items-center justify-center rounded-full transition hover:opacity-90"
                >
                  {isCompact ? (
                    <ChevronRight className="h-3.5 w-3.5" />
                  ) : (
                    <ChevronLeft className="h-3.5 w-3.5" />
                  )}
                </button>
              </HoverTip>
            )}
          </div>

          {accountMenuOpen && (
            <div
              className={`aegis-sticky-glass absolute top-full z-40 mt-2 w-56 space-y-1 rounded-2xl p-1.5 shadow-xl ${
                isCompact ? "left-full -top-1 ml-2 mt-0" : "left-0"
              }`}
            >
              <div className="border-b border-zinc-500/15 px-2.5 py-1.5">
                <p className="aegis-text-primary truncate text-xs font-bold">
                  {account.signedIn ? account.name : t.nav.localProfile}
                </p>
                <p className="aegis-text-muted truncate text-[10.5px]">
                  {account.email || t.nav.localOnly}
                </p>
              </div>

              {accountBusy && (
                <button
                  type="button"
                  onClick={() => {
                    setAccountMenuOpen(false);
                    onCancelAccountAction();
                  }}
                  className="flex w-full items-center gap-2 rounded-xl bg-rose-500/12 px-2.5 py-2 text-left text-xs font-semibold text-rose-500 hover:bg-rose-500/20"
                >
                  <X className="h-3.5 w-3.5" />
                  {t.account.cancelSync}
                </button>
              )}

              {!account.signedIn ? (
                <button
                  type="button"
                  disabled={accountBusy}
                  onClick={() => {
                    setAccountMenuOpen(false);
                    onSignInGoogle();
                  }}
                  className="aegis-text-primary flex w-full items-center gap-2 rounded-xl px-2.5 py-2 text-left text-xs font-medium hover:bg-zinc-500/12 disabled:opacity-50"
                >
                  <GoogleLogoIcon size={16} />
                  {t.nav.signInGoogle}
                </button>
              ) : (
                <button
                  type="button"
                  disabled={accountBusy}
                  onClick={() => {
                    setAccountMenuOpen(false);
                    onSyncCloud();
                  }}
                  className="aegis-text-primary flex w-full items-center gap-2 rounded-xl px-2.5 py-2 text-left text-xs font-medium hover:bg-zinc-500/12 disabled:opacity-50"
                >
                  <RefreshCw className={`h-3.5 w-3.5 ${accountBusy ? "animate-spin" : ""}`} />
                  {t.nav.syncNow}
                </button>
              )}

              <button
                type="button"
                onClick={() => {
                  setAccountMenuOpen(false);
                  onExportProfile();
                }}
                className="aegis-text-primary flex w-full items-center gap-2 rounded-xl px-2.5 py-2 text-left text-xs font-medium hover:bg-zinc-500/12"
              >
                <Download className="h-3.5 w-3.5" />
                {t.nav.exportProfile}
              </button>

              <button
                type="button"
                onClick={() => {
                  setAccountMenuOpen(false);
                  onImportProfileFile();
                }}
                className="aegis-text-primary flex w-full items-center gap-2 rounded-xl px-2.5 py-2 text-left text-xs font-medium hover:bg-zinc-500/12"
              >
                <Upload className="h-3.5 w-3.5" />
                {t.nav.importProfile}
              </button>

              <button
                type="button"
                onClick={() => {
                  setAccountMenuOpen(false);
                  chooseView("account");
                }}
                className="aegis-text-primary flex w-full items-center gap-2 rounded-xl px-2.5 py-2 text-left text-xs font-medium hover:bg-zinc-500/12"
              >
                <Settings className="h-3.5 w-3.5" />
                {t.nav.accountSettings}
              </button>

              {account.signedIn && (
                <button
                  type="button"
                  onClick={() => {
                    setAccountMenuOpen(false);
                    onSignOut();
                  }}
                  className="flex w-full items-center gap-2 rounded-xl px-2.5 py-2 text-left text-xs font-medium text-rose-500 hover:bg-rose-500/12"
                >
                  <LogOut className="h-3.5 w-3.5" />
                  {t.nav.signOut}
                </button>
              )}
            </div>
          )}
        </div>

        {compactTip(
          t.titleBar.commandPaletteTooltip,
          <button
            type="button"
            onClick={onOpenCommandPalette}
            aria-label={t.titleBar.commandPaletteTooltip}
            className={`aegis-subtle-surface aegis-text-muted mt-2.5 flex w-full shrink-0 items-center rounded-xl transition hover:opacity-90 ${
              isCompact ? "justify-center p-2" : "justify-between px-2.5 py-1.5 text-xs"
            }`}
          >
            <span className="flex items-center gap-2">
              <Search className="h-3.5 w-3.5 shrink-0" />
              {!isCompact && <span className="truncate">{t.nav.quickSearch}</span>}
            </span>
            {!isCompact && (
              <kbd className="rounded bg-zinc-500/15 px-1.5 py-0.5 font-mono text-[9.5px] font-semibold">
                Ctrl K
              </kbd>
            )}
          </button>,
        )}

        <nav
          className="aegis-scroll mt-3 min-h-0 flex-1 space-y-3 overflow-y-auto pr-0.5"
          aria-label={t.nav.overview}
        >
          {compactTip(
            t.nav.overview,
            <button
              type="button"
              data-tour="overview"
              aria-label={t.nav.overview}
              onClick={() => chooseView("health")}
              className={`group relative flex w-full items-center rounded-xl py-2 text-xs font-semibold transition ${
                isCompact ? "justify-center px-0" : "gap-2.5 px-3"
              } ${
                activeView === "health"
                  ? "bg-[#141416] text-white shadow-xs"
                  : "aegis-text-secondary hover:bg-zinc-500/10"
              }`}
            >
              <Activity className="h-4 w-4 shrink-0" />
              {!isCompact && <span>{t.nav.overview}</span>}
            </button>,
          )}

          <div className="space-y-1">
            {!isCompact && (
              <p className="aegis-text-muted px-3 text-[10px] font-semibold tracking-wider uppercase opacity-60">
                {t.nav.groupAiAgent}
              </p>
            )}
            {isCompact ? (
              <button
                type="button"
                data-tour={tourHighlight === "plan" ? "plan" : "chat"}
                aria-label={t.nav.aiAgent}
                aria-haspopup="menu"
                aria-expanded={flyout?.key === "ai"}
                onMouseEnter={(event) => openCompactFlyout("ai", event.currentTarget)}
                onMouseLeave={scheduleCloseFlyout}
                onClick={(event) => openCompactFlyout("ai", event.currentTarget)}
                className={`relative flex w-full items-center justify-center rounded-xl py-2 transition ${
                  aiActive || flyout?.key === "ai"
                    ? "bg-[#141416] text-white"
                    : "aegis-text-secondary hover:bg-zinc-500/10"
                }`}
              >
                <Sparkles className="h-4 w-4" />
                {(awaitingApproval || chatRunIndicator) && (
                  <span
                    title={chatIndicatorLabel ?? undefined}
                    className={`absolute right-2 top-2 h-2 w-2 rounded-full ${
                      chatRunIndicator === "running" ? "animate-pulse bg-sky-400" : "bg-amber-400"
                    }`}
                  />
                )}
              </button>
            ) : (
              <div>
                <button
                  type="button"
                  onClick={() => toggleGroup("ai")}
                  className={`flex w-full items-center justify-between rounded-xl px-3 py-1.5 text-xs font-semibold transition ${
                    aiActive ? "aegis-text-primary" : "aegis-text-secondary hover:bg-zinc-500/10"
                  }`}
                >
                  <span className="flex items-center gap-2.5">
                    <Sparkles className="h-3.5 w-3.5 shrink-0" />
                    <span>{t.nav.aiAgent}</span>
                  </span>
                  <ChevronDown
                    className={`h-3.5 w-3.5 opacity-60 transition-transform duration-200 ${
                      openGroups.ai ? "rotate-0" : "-rotate-90"
                    }`}
                  />
                </button>
                <div
                  className={`grid transition-[grid-template-rows] duration-200 ease-out ${
                    openGroups.ai ? "grid-rows-[1fr]" : "grid-rows-[0fr]"
                  }`}
                >
                  <div className="overflow-hidden">
                    <div className="ml-4.5 mt-1 space-y-0.5 border-l border-zinc-500/20 pl-2.5">
                      <button
                        type="button"
                        data-tour="chat"
                        onClick={() => chooseView("chat")}
                        className={`flex w-full items-center gap-2 rounded-lg px-2.5 py-1.5 text-left text-[11.5px] font-medium transition ${
                          activeView === "chat"
                            ? "bg-[#141416] text-white"
                            : "aegis-text-secondary hover:bg-zinc-500/10"
                        }`}
                      >
                        <MessageSquare className="h-3.5 w-3.5 shrink-0" />
                        <span className="min-w-0 flex-1 truncate text-left">{t.nav.chat}</span>
                        {chatRunIndicator && (
                          <span
                            title={chatIndicatorLabel ?? undefined}
                            aria-label={chatIndicatorLabel ?? undefined}
                            className={
                              chatRunIndicator === "running"
                                ? "h-1.5 w-1.5 shrink-0 animate-pulse rounded-full bg-sky-400"
                                : "inline-flex h-4 min-w-4 shrink-0 items-center justify-center rounded-full bg-amber-400 px-1 text-[9px] font-bold text-zinc-950"
                            }
                          >
                            {chatRunIndicator === "running" ? null : "1"}
                          </span>
                        )}
                      </button>

                      <button
                        type="button"
                        data-tour="plan"
                        onClick={() => chooseView("plan")}
                        className={`flex w-full items-center justify-between rounded-lg px-2.5 py-1.5 text-[11.5px] font-medium transition ${
                          activeView === "plan"
                            ? "bg-[#141416] text-white"
                            : "aegis-text-secondary hover:bg-zinc-500/10"
                        }`}
                      >
                        <span className="flex items-center gap-2">
                          <ListChecks className="h-3.5 w-3.5" />
                          {t.nav.actionPlan}
                        </span>
                        {awaitingApproval && (
                          <span className="rounded-full bg-amber-400 px-1.5 py-0.2 text-[9px] font-bold text-zinc-950">
                            HITL
                          </span>
                        )}
                      </button>

                      <button
                        type="button"
                        onClick={() => chooseView("trace")}
                        className={`flex w-full items-center justify-between rounded-lg px-2.5 py-1.5 text-[11.5px] font-medium transition ${
                          activeView === "trace"
                            ? "bg-[#141416] text-white"
                            : "aegis-text-secondary hover:bg-zinc-500/10"
                        }`}
                      >
                        <span className="flex items-center gap-2">
                          <Terminal className="h-3.5 w-3.5" />
                          {t.nav.executionTrace}
                        </span>
                        {traceCount > 0 && (
                          <span
                            className={`text-[10px] tabular-nums ${
                              activeView === "trace" ? "text-zinc-300" : "aegis-text-muted"
                            }`}
                          >
                            {traceCount}
                          </span>
                        )}
                      </button>

                      <button
                        type="button"
                        onClick={() => chooseView("rollback")}
                        className={`flex w-full items-center gap-2 rounded-lg px-2.5 py-1.5 text-[11.5px] font-medium transition ${
                          activeView === "rollback"
                            ? "bg-[#141416] text-white"
                            : "aegis-text-secondary hover:bg-zinc-500/10"
                        }`}
                      >
                        <History className="h-3.5 w-3.5" />
                        {t.nav.rollbackAudit}
                      </button>
                    </div>
                  </div>
                </div>
              </div>
            )}
          </div>

          <div className="space-y-1">
            {!isCompact && (
              <p className="aegis-text-muted px-3 text-[10px] font-semibold tracking-wider uppercase opacity-60">
                {t.nav.groupSystem}
              </p>
            )}
            {isCompact ? (
              <>
                <button
                  type="button"
                  data-tour="details"
                  aria-label={t.nav.systemMonitor}
                  aria-haspopup="menu"
                  aria-expanded={flyout?.key === "details"}
                  onMouseEnter={(event) => openCompactFlyout("details", event.currentTarget)}
                  onMouseLeave={scheduleCloseFlyout}
                  onClick={(event) => openCompactFlyout("details", event.currentTarget)}
                  className={`flex w-full items-center justify-center rounded-xl py-2 transition ${
                    activeView === "details" || flyout?.key === "details"
                      ? "bg-[#141416] text-white"
                      : "aegis-text-secondary hover:bg-zinc-500/10"
                  }`}
                >
                  <Cpu className="h-4 w-4" />
                </button>
                <button
                  type="button"
                  aria-label={t.nav.maintenance}
                  aria-haspopup="menu"
                  aria-expanded={flyout?.key === "maintenance"}
                  onMouseEnter={(event) => openCompactFlyout("maintenance", event.currentTarget)}
                  onMouseLeave={scheduleCloseFlyout}
                  onClick={(event) => openCompactFlyout("maintenance", event.currentTarget)}
                  className={`flex w-full items-center justify-center rounded-xl py-2 transition ${
                    activeView === "maintenance" || flyout?.key === "maintenance"
                      ? "bg-[#141416] text-white"
                      : "aegis-text-secondary hover:bg-zinc-500/10"
                  }`}
                >
                  <Wrench className="h-4 w-4" />
                </button>
              </>
            ) : (
              <>
                <div>
                  <button
                    type="button"
                    data-tour="details"
                    onClick={() => toggleGroup("details")}
                    className={`flex w-full items-center justify-between rounded-xl px-3 py-1.5 text-xs font-semibold transition ${
                      activeView === "details"
                        ? "aegis-text-primary"
                        : "aegis-text-secondary hover:bg-zinc-500/10"
                    }`}
                  >
                    <span className="flex items-center gap-2.5">
                      <Cpu className="h-3.5 w-3.5 shrink-0" />
                      <span>{t.nav.systemMonitor}</span>
                    </span>
                    <ChevronDown
                      className={`h-3.5 w-3.5 opacity-60 transition-transform duration-200 ${
                        openGroups.details ? "rotate-0" : "-rotate-90"
                      }`}
                    />
                  </button>
                  <div
                    className={`grid transition-[grid-template-rows] duration-200 ease-out ${
                      openGroups.details ? "grid-rows-[1fr]" : "grid-rows-[0fr]"
                    }`}
                  >
                    <div className="overflow-hidden">
                      <div className="ml-4.5 mt-1 space-y-0.5 border-l border-zinc-500/20 pl-2.5">
                        {detailsItems.map((sub) => {
                          const isActive =
                            activeView === "details" && activeDetailsSubTab === sub.id;
                          return (
                            <button
                              key={sub.id}
                              type="button"
                              onClick={() => chooseDetails(sub.id)}
                              className={`flex w-full items-center rounded-lg px-2.5 py-1.5 text-left text-[11.5px] font-medium transition ${
                                isActive
                                  ? "bg-[#141416] text-white"
                                  : "aegis-text-secondary hover:bg-zinc-500/10"
                              }`}
                            >
                              {sub.label}
                            </button>
                          );
                        })}
                      </div>
                    </div>
                  </div>
                </div>

                <div>
                  <button
                    type="button"
                    onClick={() => toggleGroup("maintenance")}
                    className={`flex w-full items-center justify-between rounded-xl px-3 py-1.5 text-xs font-semibold transition ${
                      activeView === "maintenance"
                        ? "aegis-text-primary"
                        : "aegis-text-secondary hover:bg-zinc-500/10"
                    }`}
                  >
                    <span className="flex items-center gap-2.5">
                      <Wrench className="h-3.5 w-3.5 shrink-0" />
                      <span>{t.nav.maintenance}</span>
                    </span>
                    <ChevronDown
                      className={`h-3.5 w-3.5 opacity-60 transition-transform duration-200 ${
                        openGroups.maintenance ? "rotate-0" : "-rotate-90"
                      }`}
                    />
                  </button>
                  <div
                    className={`grid transition-[grid-template-rows] duration-200 ease-out ${
                      openGroups.maintenance ? "grid-rows-[1fr]" : "grid-rows-[0fr]"
                    }`}
                  >
                    <div className="overflow-hidden">
                      <div className="ml-4.5 mt-1 space-y-0.5 border-l border-zinc-500/20 pl-2.5">
                        {maintenanceItems.map((sub) => {
                          const isActive =
                            activeView === "maintenance" && activeMaintenanceSubTab === sub.id;
                          return (
                            <button
                              key={sub.id}
                              type="button"
                              onClick={() => chooseMaintenance(sub.id)}
                              className={`flex w-full items-center rounded-lg px-2.5 py-1.5 text-left text-[11.5px] font-medium transition ${
                                isActive
                                  ? "bg-[#141416] text-white"
                                  : "aegis-text-secondary hover:bg-zinc-500/10"
                              }`}
                            >
                              {sub.label}
                            </button>
                          );
                        })}
                      </div>
                    </div>
                  </div>
                </div>
              </>
            )}
          </div>

          <div className="space-y-1">
            {!isCompact && (
              <p className="aegis-text-muted px-3 text-[10px] font-semibold tracking-wider uppercase opacity-60">
                {t.nav.groupConnect}
              </p>
            )}
            {compactTip(
              t.nav.fleetHub,
              <button
                type="button"
                aria-label={t.nav.fleetHub}
                onClick={() => chooseView("fleet")}
                className={`relative flex w-full items-center rounded-xl py-2 text-xs font-semibold transition ${
                  isCompact ? "justify-center px-0" : "justify-between px-3"
                } ${
                  activeView === "fleet"
                    ? "bg-[#141416] text-white shadow-xs"
                    : "aegis-text-secondary hover:bg-zinc-500/10"
                }`}
              >
                <span className="flex items-center gap-2.5">
                  <Server className="h-4 w-4 shrink-0" />
                  {!isCompact && <span>{t.nav.fleetHub}</span>}
                </span>
                {!isCompact && fleetRole === "server" && (
                  <span className="rounded-full bg-emerald-500/18 px-2 py-0.5 font-mono text-[10px] font-bold text-emerald-500 tabular-nums">
                    {fleetOnlineCount}/{fleetTotalCount}
                  </span>
                )}
                {!isCompact && fleetRole === "client" && (
                  <span className="rounded-full bg-sky-500/18 px-2 py-0.5 text-[9.5px] font-bold text-sky-400">
                    LAN
                  </span>
                )}
              </button>,
            )}

            {compactTip(
              t.nav.remoteMonitor,
              <button
                type="button"
                aria-label={t.nav.remoteMonitor}
                onClick={() => chooseView("remote")}
                className={`relative flex w-full items-center rounded-xl py-2 text-xs font-semibold transition ${
                  isCompact ? "justify-center px-0" : "justify-between px-3"
                } ${
                  activeView === "remote"
                    ? "bg-[#141416] text-white shadow-xs"
                    : "aegis-text-secondary hover:bg-zinc-500/10"
                }`}
              >
                <span className="flex items-center gap-2.5">
                  <Smartphone className="h-4 w-4 shrink-0" />
                  {!isCompact && <span>{t.nav.remoteMonitor}</span>}
                </span>
                {remoteRunning && (
                  <span
                    className={`h-2 w-2 rounded-full bg-emerald-400 ${
                      isCompact ? "absolute right-2 top-2" : ""
                    }`}
                  />
                )}
              </button>,
            )}
          </div>
        </nav>

        <div className="mt-2 shrink-0 space-y-1 border-t border-zinc-500/12 pt-2.5">
          {compactTip(
            t.nav.account,
            <button
              type="button"
              data-tour="account"
              aria-label={t.nav.account}
              onClick={() => chooseView("account")}
              className={`flex w-full items-center rounded-xl py-2 text-xs font-semibold transition ${
                isCompact ? "justify-center px-0" : "gap-2.5 px-3"
              } ${
                activeView === "account"
                  ? "bg-[#141416] text-white shadow-xs"
                  : "aegis-text-secondary hover:bg-zinc-500/10"
              }`}
            >
              <UserCircle className="h-4 w-4 shrink-0" />
              {!isCompact && <span>{t.nav.account}</span>}
            </button>,
          )}

          {compactTip(
            t.nav.settings,
            <button
              type="button"
              aria-label={t.nav.settings}
              onClick={() => chooseView("settings")}
              className={`flex w-full items-center rounded-xl py-2 text-xs font-semibold transition ${
                isCompact ? "justify-center px-0" : "gap-2.5 px-3"
              } ${
                activeView === "settings"
                  ? "bg-[#141416] text-white shadow-xs"
                  : "aegis-text-secondary hover:bg-zinc-500/10"
              }`}
            >
              <Settings className="h-4 w-4 shrink-0" />
              {!isCompact && <span>{t.nav.settings}</span>}
            </button>,
          )}
        </div>
      </aside>
      {isCompact &&
        flyout &&
        createPortal(
          <div
            ref={flyoutRef}
            role="menu"
            aria-label={flyoutTitle}
            onMouseEnter={clearFlyoutCloseTimer}
            onMouseLeave={scheduleCloseFlyout}
            className="aegis-sticky-glass fixed z-[80] min-w-[196px] rounded-2xl p-1.5 shadow-2xl"
            style={{ top: flyout.top, left: flyout.left }}
          >
            <p className="aegis-text-muted px-2.5 py-1.5 text-[10px] font-semibold tracking-wider uppercase opacity-70">
              {flyoutTitle}
            </p>
            {flyoutItems.map((item) => (
              <button
                key={item.id}
                type="button"
                role="menuitem"
                onClick={item.onClick}
                className={`flex w-full items-center justify-between gap-3 rounded-xl px-2.5 py-2 text-left text-xs font-medium transition ${
                  item.active
                    ? "bg-[#141416] text-white"
                    : "aegis-text-primary hover:bg-zinc-500/12"
                }`}
              >
                <span className="min-w-0 truncate">{item.label}</span>
                {item.badge && (
                  <span
                    className={`shrink-0 rounded-full px-1.5 py-0.5 text-[9px] font-bold ${
                      item.active ? "bg-white/15 text-white" : "bg-amber-400 text-zinc-950"
                    }`}
                  >
                    {item.badge}
                  </span>
                )}
              </button>
            ))}
          </div>,
          document.body,
        )}
    </>
  );
}
