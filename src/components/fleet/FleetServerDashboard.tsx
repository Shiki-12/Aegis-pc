import { useMemo, useState } from "react";
import {
  Check,
  Copy,
  Eye,
  Plus,
  Power,
  RefreshCw,
  Search,
  Server,
  ShieldAlert,
  Sparkles,
  X,
  Zap,
} from "lucide-react";
import { useI18n } from "../../i18n/I18nContext";
import type { FleetNodeSnapshot, FleetStatusSnapshot } from "../../types/agent";
import { FleetNodeCard } from "./FleetNodeCard";
import { FleetNodeInspector } from "./FleetNodeInspector";

interface FleetServerDashboardProps {
  status: FleetStatusSnapshot;
  onStopServer: () => void;
  onRegenerateJoinCode: () => void;
  onTogglePreview: (enabled: boolean) => void;
  onUpdateWatchlist: (keywords: string[]) => void;
  onRemoveNode: (nodeId: string) => void;
  onApproveJoin: (requestId: string) => void;
  onRejectJoin: (requestId: string) => void;
  onBlockClient: (key: string, label: string) => void;
  onUnblockClient: (key: string) => void;
  onToggleAutoRotate: (enabled: boolean) => void;
  onRunFleetAiAdvisor?: () => void;
  onDispatchCommand: (payload: {
    targetNodeId: string;
    actionType: string;
    processName?: string;
    friendlyName?: string;
    pids?: number[];
    reason?: string;
    title?: string;
    message?: string;
  }) => Promise<void>;
  onDispatchBulk: (payload: {
    actionType: string;
    reason?: string;
    title?: string;
    message?: string;
  }) => Promise<void>;
}

type FilterMode = "all" | "flagged" | "highload" | "offline";

export function FleetServerDashboard({
  status,
  onStopServer,
  onRegenerateJoinCode,
  onTogglePreview,
  onUpdateWatchlist,
  onRemoveNode,
  onApproveJoin,
  onRejectJoin,
  onBlockClient,
  onUnblockClient,
  onToggleAutoRotate,
  onRunFleetAiAdvisor,
  onDispatchCommand,
  onDispatchBulk,
}: FleetServerDashboardProps) {
  const { t } = useI18n();
  const [search, setSearch] = useState("");
  const [filter, setFilter] = useState<FilterMode>("all");
  const [selectedNodeId, setSelectedNodeId] = useState<string | null>(null);
  const [watchlistOpen, setWatchlistOpen] = useState(false);
  const [newKeyword, setNewKeyword] = useState("");
  const [bulkOpen, setBulkOpen] = useState(false);
  const [copied, setCopied] = useState(false);

  const onlineCount = status.nodes.filter((n) => n.status === "ONLINE").length;
  const attentionCount = status.nodes.filter(
    (n) => n.status === "ONLINE" && (n.flags.length > 0 || n.ramPercent >= 85 || n.cpuPercent >= 85),
  ).length;

  const formattedCode = status.joinCode
    ? `${status.joinCode.slice(0, 3)}-${status.joinCode.slice(3, 6)}`
    : "------";

  const copyCode = () => {
    if (!status.joinCode) return;
    void navigator.clipboard.writeText(status.joinCode);
    setCopied(true);
    window.setTimeout(() => setCopied(false), 1800);
  };

  const filteredNodes = useMemo(() => {
    const q = search.trim().toLowerCase();
    return status.nodes.filter((n) => {
      if (filter === "flagged" && n.flags.length === 0) return false;
      if (filter === "highload" && !(n.ramPercent >= 85 || n.cpuPercent >= 80)) return false;
      if (filter === "offline" && n.status === "ONLINE") return false;
      if (!q) return true;
      return (
        n.displayName.toLowerCase().includes(q) ||
        n.ipAddress.toLowerCase().includes(q) ||
        n.topHeavyApps.some(
          (a) =>
            a.friendlyName.toLowerCase().includes(q) || a.processName.toLowerCase().includes(q),
        )
      );
    });
  }, [filter, search, status.nodes]);

  const selectedNode: FleetNodeSnapshot | null = useMemo(
    () => status.nodes.find((n) => n.nodeId === selectedNodeId) ?? null,
    [selectedNodeId, status.nodes],
  );

  const addKeyword = () => {
    const clean = newKeyword.trim().toLowerCase();
    if (!clean || status.watchlist.includes(clean)) return;
    onUpdateWatchlist([...status.watchlist, clean]);
    setNewKeyword("");
  };

  return (
    <div className="flex flex-col gap-4 pb-6">
      {/* Header Strip (1-line, anti-clutter) */}
      <section className="aegis-obsidian flex flex-wrap items-center justify-between gap-4 rounded-[24px] p-4 md:px-5">
        <div className="flex flex-wrap items-center gap-4">
          <div className="flex items-center gap-2.5">
            <div className="flex h-10 w-10 items-center justify-center rounded-2xl bg-white/12 text-white">
              <Server className="h-5 w-5" />
            </div>
            <div>
              <p className="text-sm font-bold text-white">
                {status.serverName || t.fleet.serverFallback}
              </p>
              <p className="font-mono text-[11px] text-zinc-400">
                {status.serverIp}:{status.serverPort}
              </p>
            </div>
          </div>

          <div className="flex items-center gap-2 rounded-2xl border border-white/12 bg-white/6 px-3.5 py-2">
            <span className="text-[10px] font-semibold uppercase tracking-wider text-zinc-400">
              {t.fleet.joinCodeLabel}
            </span>
            <span className="font-mono text-lg font-bold tracking-[0.14em] text-white tabular-nums">
              {formattedCode}
            </span>
            <button
              type="button"
              onClick={copyCode}
              className="rounded-full p-1 text-zinc-300 hover:bg-white/10"
              title={t.common.copy}
            >
              {copied ? <Check className="h-3.5 w-3.5 text-emerald-400" /> : <Copy className="h-3.5 w-3.5" />}
            </button>
            <button
              type="button"
              onClick={onRegenerateJoinCode}
              className="rounded-full p-1 text-zinc-300 hover:bg-white/10"
              title={t.fleet.newCodeTooltip}
            >
              <RefreshCw className="h-3.5 w-3.5" />
            </button>
          </div>

          <div className="text-xs text-zinc-300 tabular-nums">
            <span className="font-semibold text-emerald-400">
              {onlineCount} {t.fleet.onlineLabel}
            </span>
            <span className="mx-2 text-zinc-600">•</span>
            <span className={attentionCount > 0 ? "font-semibold text-amber-400" : "text-zinc-400"}>
              {attentionCount} {t.fleet.attentionLabel}
            </span>
          </div>
        </div>

        <div className="flex flex-wrap items-center gap-2">
          {onRunFleetAiAdvisor && (
            <button
              type="button"
              onClick={onRunFleetAiAdvisor}
              className="inline-flex items-center gap-1.5 rounded-full bg-white px-3.5 py-1.5 text-xs font-semibold text-zinc-950 transition hover:bg-zinc-200"
            >
              <Sparkles className="h-3.5 w-3.5" />
              {t.fleet.aiAdvisor}
            </button>
          )}
          <div className="relative">
            <button
              type="button"
              onClick={() => setBulkOpen((o) => !o)}
              className="inline-flex items-center gap-1.5 rounded-full bg-white/12 px-3.5 py-1.5 text-xs font-semibold text-white hover:bg-white/20"
            >
              <Zap className="h-3.5 w-3.5 text-amber-400" />
              {t.fleet.bulkActionBtn}
            </button>
            {bulkOpen && (
              <div className="aegis-sticky-glass absolute right-0 top-10 z-30 w-56 rounded-2xl p-1.5">
                <button
                  type="button"
                  onClick={() => {
                    setBulkOpen(false);
                    void onDispatchBulk({
                      actionType: "focus_boost",
                      reason: t.fleet.reasonHeavy,
                    });
                  }}
                  className="aegis-text-primary w-full rounded-xl px-3 py-2 text-left text-xs font-medium hover:bg-zinc-500/12"
                >
                  {t.fleet.bulkBoostAll}
                </button>
                <button
                  type="button"
                  onClick={() => {
                    setBulkOpen(false);
                    void onDispatchBulk({
                      actionType: "send_notice",
                      title: t.fleet.fromAdmin,
                      message: t.fleet.bulkNoticeAll,
                    });
                  }}
                  className="aegis-text-primary w-full rounded-xl px-3 py-2 text-left text-xs font-medium hover:bg-zinc-500/12"
                >
                  {t.fleet.bulkNoticeAll}
                </button>
              </div>
            )}
          </div>

          <button
            type="button"
            onClick={() => onToggleAutoRotate(!status.autoRotateJoinCode)}
            className={`inline-flex items-center gap-1.5 rounded-full px-3 py-1.5 text-[11px] font-semibold transition ${
              status.autoRotateJoinCode
                ? "bg-emerald-500/20 text-emerald-300"
                : "bg-white/10 text-zinc-300"
            }`}
          >
            <RefreshCw className="h-3 w-3" />
            {t.fleet.autoRotateLabel}
          </button>

          <button
            type="button"
            onClick={() => onTogglePreview(!status.previewMode)}
            className={`inline-flex items-center gap-1.5 rounded-full px-3.5 py-1.5 text-xs font-semibold transition ${
              status.previewMode
                ? "bg-amber-400 text-zinc-950"
                : "bg-white/12 text-zinc-200 hover:bg-white/20"
            }`}
          >
            <Eye className="h-3.5 w-3.5" />
            {t.fleet.previewToggle}
          </button>

          <button
            type="button"
            onClick={onStopServer}
            className="inline-flex items-center gap-1.5 rounded-full border border-rose-500/40 bg-rose-500/15 px-3.5 py-1.5 text-xs font-semibold text-rose-200 hover:bg-rose-500/25"
          >
            <Power className="h-3.5 w-3.5" />
            {t.fleet.stopServerBtn}
          </button>
        </div>
      </section>

      {/* Pending Admin Approval Gate Banner */}
      {status.pendingRequests && status.pendingRequests.length > 0 && (
        <section className="rounded-[22px] border border-amber-500/40 bg-amber-500/12 p-4">
          <div className="mb-2.5 flex items-center justify-between gap-2">
            <div>
              <h3 className="aegis-text-primary flex items-center gap-2 text-sm font-bold">
                <ShieldAlert className="h-4 w-4 text-amber-500" />
                {t.fleet.pendingTitle} ({status.pendingRequests.length})
              </h3>
              <p className="aegis-text-muted text-[11px]">{t.fleet.pendingSub}</p>
            </div>
          </div>
          <div className="space-y-2">
            {status.pendingRequests.map((req) => (
              <div
                key={req.requestId}
                className="aegis-subtle-surface flex flex-wrap items-center justify-between gap-3 rounded-2xl px-4 py-2.5 text-xs"
              >
                <div className="min-w-0">
                  <div className="flex flex-wrap items-center gap-2">
                    <span className="aegis-text-primary font-bold">{req.displayName}</span>
                    <span className="aegis-text-muted font-mono text-[10.5px]">{req.ipAddress}</span>
                    <span className="rounded-full bg-zinc-500/15 px-2 py-0.5 text-[10px] font-semibold aegis-text-secondary">
                      {req.isAdmin ? "Admin" : "Standard"}
                    </span>
                  </div>
                  <p className="aegis-text-muted mt-0.5 truncate text-[10.5px]">
                    {req.deviceModel} • {req.osName} • {req.requestedAt}
                  </p>
                </div>
                <div className="flex shrink-0 items-center gap-2">
                  <button
                    type="button"
                    onClick={() => onBlockClient(req.clientId, req.displayName)}
                    className="aegis-subtle-surface rounded-full px-3 py-1.5 text-[11px] font-semibold text-zinc-500 transition hover:bg-rose-500/15 hover:text-rose-500"
                  >
                    {t.fleet.blockBtn}
                  </button>
                  <button
                    type="button"
                    onClick={() => onRejectJoin(req.requestId)}
                    className="rounded-full border border-rose-500/35 bg-rose-500/12 px-3.5 py-1.5 text-[11px] font-semibold text-rose-500 transition hover:bg-rose-600 hover:text-white"
                  >
                    {t.fleet.rejectBtn}
                  </button>
                  <button
                    type="button"
                    onClick={() => onApproveJoin(req.requestId)}
                    className="inline-flex items-center gap-1 rounded-full bg-emerald-600 px-3.5 py-1.5 text-[11px] font-semibold text-white transition hover:bg-emerald-700"
                  >
                    <Check className="h-3.5 w-3.5" />
                    {t.fleet.approveBtn}
                  </button>
                </div>
              </div>
            ))}
          </div>
        </section>
      )}

      {/* Blocked / Cooldown PCs Strip */}
      {status.blockedClients && status.blockedClients.length > 0 && (
        <section className="aegis-card flex flex-wrap items-center justify-between gap-2 rounded-[20px] px-4 py-2.5 text-xs">
          <span className="aegis-text-secondary font-semibold">
            {t.fleet.blockedTitle} ({status.blockedClients.length}):
          </span>
          <div className="flex flex-wrap gap-1.5">
            {status.blockedClients.map((b) => (
              <span
                key={b.key}
                className="aegis-subtle-surface inline-flex items-center gap-1.5 rounded-full px-2.5 py-1 text-[11px]"
              >
                <span className="aegis-text-primary font-semibold">{b.label || b.key}</span>
                <button
                  type="button"
                  onClick={() => onUnblockClient(b.key)}
                  className="font-semibold text-emerald-600 hover:underline"
                >
                  {t.fleet.unblockBtn}
                </button>
              </span>
            ))}
          </div>
        </section>
      )}

      {/* Filter & Watchlist Strip */}
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div className="flex flex-wrap items-center gap-2">
          <div className="aegis-card flex items-center gap-2 rounded-full px-3.5 py-1.5">
            <Search className="aegis-text-muted h-3.5 w-3.5" />
            <input
              type="text"
              value={search}
              onChange={(e) => setSearch(e.target.value)}
              placeholder={t.fleet.searchPlaceholder}
              className="aegis-text-primary w-48 bg-transparent text-xs outline-none placeholder:text-zinc-400"
            />
          </div>

          <div className="aegis-card inline-flex flex-wrap items-center gap-1 rounded-full p-1 text-[11px] font-semibold">
            {(
              [
                { id: "all", label: t.fleet.filterAll },
                { id: "flagged", label: t.fleet.filterFlagged },
                { id: "highload", label: t.fleet.filterHighLoad },
                { id: "offline", label: t.fleet.filterOffline },
              ] as const
            ).map((f) => (
              <button
                key={f.id}
                type="button"
                onClick={() => setFilter(f.id)}
                className={`rounded-full px-3 py-1 transition ${
                  filter === f.id ? "bg-[#141416] text-white" : "aegis-text-secondary"
                }`}
              >
                {f.label}
              </button>
            ))}
          </div>
        </div>

        <div className="flex items-center gap-2">
          <span className="aegis-text-muted hidden text-[11px] lg:inline">
            {t.fleet.roleLockedClient}
          </span>
          <button
            type="button"
            onClick={() => setWatchlistOpen((o) => !o)}
            className="aegis-subtle-surface aegis-text-primary inline-flex items-center gap-1.5 rounded-full px-3.5 py-1.5 text-xs font-semibold"
          >
            <ShieldAlert className="h-3.5 w-3.5" />
            {t.fleet.watchlistBtn} ({status.watchlist.length})
          </button>
        </div>
      </div>

      {/* Watchlist Editor */}
      {watchlistOpen && (
        <section className="aegis-card flex flex-col gap-3 rounded-[20px] p-4">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <h3 className="aegis-text-primary text-xs font-bold">{t.fleet.watchlistTitle}</h3>
            <div className="flex items-center gap-1.5">
              <input
                type="text"
                value={newKeyword}
                onChange={(e) => setNewKeyword(e.target.value)}
                onKeyDown={(e) => e.key === "Enter" && addKeyword()}
                placeholder={t.fleet.watchlistPlaceholder}
                className="aegis-subtle-surface aegis-text-primary rounded-full px-3 py-1 text-xs outline-none"
              />
              <button
                type="button"
                onClick={addKeyword}
                className="inline-flex items-center gap-1 rounded-full bg-[#141416] px-3 py-1 text-xs font-semibold text-white"
              >
                <Plus className="h-3 w-3" />
                {t.fleet.addKeywordBtn}
              </button>
            </div>
          </div>
          <div className="flex flex-wrap gap-1.5">
            {status.watchlist.map((kw) => (
              <span
                key={kw}
                className="aegis-subtle-surface aegis-text-primary inline-flex items-center gap-1 rounded-full px-2.5 py-1 text-[11px] font-medium"
              >
                {kw}
                <button
                  type="button"
                  onClick={() => onUpdateWatchlist(status.watchlist.filter((x) => x !== kw))}
                  className="aegis-text-muted hover:text-rose-500"
                >
                  <X className="h-3 w-3" />
                </button>
              </span>
            ))}
          </div>
        </section>
      )}

      {/* Grid: 1 Card = 1 PC */}
      {filteredNodes.length === 0 ? (
        <div className="aegis-card flex min-h-[260px] flex-col items-center justify-center rounded-[24px] p-8 text-center">
          <Server className="aegis-text-muted h-8 w-8 opacity-60" />
          <h3 className="aegis-text-primary mt-3 text-sm font-bold">{t.fleet.noNodesTitle}</h3>
          <p className="aegis-text-muted mt-1 max-w-md text-xs leading-relaxed">
            {t.fleet.noNodesSub}
          </p>
        </div>
      ) : (
        <div className="grid grid-cols-1 gap-3.5 md:grid-cols-2 xl:grid-cols-3 2xl:grid-cols-4">
          {filteredNodes.map((node) => (
            <FleetNodeCard
              key={node.nodeId}
              node={node}
              onSelect={(n) => setSelectedNodeId(n.nodeId)}
            />
          ))}
        </div>
      )}

      {selectedNode && (
        <FleetNodeInspector
          node={selectedNode}
          logs={status.commandLogs}
          onClose={() => setSelectedNodeId(null)}
          onRemoveNode={onRemoveNode}
          onDispatchCommand={onDispatchCommand}
        />
      )}
    </div>
  );
}
