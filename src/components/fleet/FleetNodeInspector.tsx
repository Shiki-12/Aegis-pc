import { useState } from "react";
import {
  ArrowDown,
  ArrowUp,
  Cpu,
  HardDrive,
  Lock,
  MessageSquare,
  Network,
  RefreshCw,
  ShieldAlert,
  Trash2,
  Wifi,
  X,
  Zap,
} from "lucide-react";
import { useI18n } from "../../i18n/I18nContext";
import type { FleetCommandLog, FleetNodeSnapshot } from "../../types/agent";

interface FleetNodeInspectorProps {
  node: FleetNodeSnapshot;
  logs: FleetCommandLog[];
  onClose: () => void;
  onRemoveNode: (nodeId: string) => void;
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
}

type InspectorTab = "processes" | "network" | "hardware" | "log";

export function FleetNodeInspector({
  node,
  logs,
  onClose,
  onRemoveNode,
  onDispatchCommand,
}: FleetNodeInspectorProps) {
  const { t } = useI18n();
  const [tab, setTab] = useState<InspectorTab>("processes");
  const [killTarget, setKillTarget] = useState<{
    processName: string;
    friendlyName: string;
    pids: number[];
  } | null>(null);
  const [reason, setReason] = useState<string>(t.fleet.reasonGame);
  const [noticeOpen, setNoticeOpen] = useState(false);
  const [noticeTitle, setNoticeTitle] = useState("");
  const [noticeBody, setNoticeBody] = useState("");
  const [busy, setBusy] = useState(false);

  const nodeLogs = logs.filter((l) => l.nodeId === node.nodeId);

  const runAction = async (payload: Parameters<FleetNodeInspectorProps["onDispatchCommand"]>[0]) => {
    setBusy(true);
    try {
      await onDispatchCommand(payload);
    } finally {
      setBusy(false);
    }
  };

  const quickReasons = [
    t.fleet.reasonGame,
    t.fleet.reasonHeavy,
    t.fleet.reasonBandwidth,
    t.fleet.reasonUnauthorized,
  ];

  const flagSet = new Set(
    node.flags.map((f) => f.processName.toLowerCase()).filter(Boolean),
  );

  return (
    <div
      className="fixed inset-0 z-50 flex justify-end bg-black/35 backdrop-blur-xs"
      onClick={onClose}
    >
      <aside
        className="aegis-sticky-glass flex h-full w-full max-w-xl flex-col overflow-hidden p-5"
        onClick={(e) => e.stopPropagation()}
      >
        {/* Header */}
        <div className="flex items-start justify-between gap-3 border-b border-zinc-500/15 pb-3.5">
          <div className="min-w-0">
            <div className="flex items-center gap-2">
              <span
                className={`h-2.5 w-2.5 rounded-full ${
                  node.status === "ONLINE" ? "bg-emerald-500" : "bg-zinc-400"
                }`}
              />
              <h2 className="aegis-text-primary truncate text-base font-bold">
                {node.displayName}
              </h2>
              <span className="aegis-subtle-surface aegis-text-secondary rounded-full px-2 py-0.5 text-[10px] font-semibold">
                {node.isAdmin ? "Admin" : "Standard"}
              </span>
            </div>
            <p className="aegis-text-muted mt-0.5 font-mono text-[11px]">
              {node.ipAddress} • {node.hardware.osName} • {node.lastSeenAt}
            </p>
          </div>

          <div className="flex shrink-0 items-center gap-1.5">
            <button
              type="button"
              onClick={() => {
                onRemoveNode(node.nodeId);
                onClose();
              }}
              className="aegis-subtle-surface rounded-full px-2.5 py-1.5 text-[11px] font-semibold text-rose-500 transition hover:bg-rose-500/12"
            >
              {t.fleet.removeNodeBtn}
            </button>
            <button
              type="button"
              onClick={onClose}
              aria-label={t.common.close}
              className="aegis-subtle-surface aegis-text-secondary inline-flex h-8 w-8 items-center justify-center rounded-full"
            >
              <X className="h-4 w-4" />
            </button>
          </div>
        </div>

        {/* Quick Actions Strip */}
        <div className="flex flex-wrap gap-1.5 border-b border-zinc-500/12 py-3">
          <button
            type="button"
            disabled={busy || node.status !== "ONLINE"}
            onClick={() =>
              void runAction({
                targetNodeId: node.nodeId,
                actionType: "focus_boost",
                reason: t.fleet.reasonHeavy,
              })
            }
            className="aegis-subtle-surface aegis-text-primary inline-flex items-center gap-1.5 rounded-full px-3 py-1.5 text-[11px] font-semibold disabled:opacity-40"
          >
            <Zap className="h-3.5 w-3.5 text-amber-500" />
            {t.fleet.quickBoost}
          </button>
          <button
            type="button"
            disabled={busy || node.status !== "ONLINE"}
            onClick={() =>
              void runAction({ targetNodeId: node.nodeId, actionType: "flush_dns" })
            }
            className="aegis-subtle-surface aegis-text-primary inline-flex items-center gap-1.5 rounded-full px-3 py-1.5 text-[11px] font-semibold disabled:opacity-40"
          >
            <RefreshCw className="h-3.5 w-3.5" />
            {t.fleet.quickDns}
          </button>
          <button
            type="button"
            disabled={busy || node.status !== "ONLINE"}
            onClick={() =>
              void runAction({ targetNodeId: node.nodeId, actionType: "clean_temp_safe" })
            }
            className="aegis-subtle-surface aegis-text-primary inline-flex items-center gap-1.5 rounded-full px-3 py-1.5 text-[11px] font-semibold disabled:opacity-40"
          >
            <Trash2 className="h-3.5 w-3.5" />
            {t.fleet.quickClean}
          </button>
          <button
            type="button"
            disabled={busy || node.status !== "ONLINE"}
            onClick={() => setNoticeOpen((o) => !o)}
            className="aegis-subtle-surface aegis-text-primary inline-flex items-center gap-1.5 rounded-full px-3 py-1.5 text-[11px] font-semibold disabled:opacity-40"
          >
            <MessageSquare className="h-3.5 w-3.5" />
            {t.fleet.quickNotice}
          </button>
          <button
            type="button"
            disabled={busy || node.status !== "ONLINE"}
            onClick={() =>
              void runAction({
                targetNodeId: node.nodeId,
                actionType: "lock_pc",
                reason: t.fleet.quickLock,
              })
            }
            className="inline-flex items-center gap-1.5 rounded-full border border-rose-500/35 bg-rose-500/12 px-3 py-1.5 text-[11px] font-semibold text-rose-500 disabled:opacity-40"
          >
            <Lock className="h-3.5 w-3.5" />
            {t.fleet.quickLock}
          </button>
        </div>

        {/* Inline Send Notice Form */}
        {noticeOpen && (
          <div className="aegis-subtle-surface mt-3 flex flex-col gap-2 rounded-2xl p-3">
            <input
              type="text"
              value={noticeTitle}
              onChange={(e) => setNoticeTitle(e.target.value)}
              placeholder={t.fleet.noticeTitlePlaceholder}
              className="aegis-text-primary w-full rounded-xl bg-white/10 px-3 py-1.5 text-xs outline-none"
            />
            <textarea
              rows={2}
              value={noticeBody}
              onChange={(e) => setNoticeBody(e.target.value)}
              placeholder={t.fleet.noticeBodyPlaceholder}
              className="aegis-text-primary w-full rounded-xl bg-white/10 px-3 py-1.5 text-xs outline-none"
            />
            <div className="flex justify-end gap-2">
              <button
                type="button"
                onClick={() => setNoticeOpen(false)}
                className="aegis-text-secondary rounded-full px-3 py-1 text-[11px] font-semibold"
              >
                {t.common.cancel}
              </button>
              <button
                type="button"
                disabled={busy || !noticeBody.trim()}
                onClick={() => {
                  void runAction({
                    targetNodeId: node.nodeId,
                    actionType: "send_notice",
                    title: noticeTitle.trim() || t.fleet.fromAdmin,
                    message: noticeBody.trim(),
                    reason: noticeBody.trim(),
                  }).then(() => {
                    setNoticeOpen(false);
                    setNoticeTitle("");
                    setNoticeBody("");
                  });
                }}
                className="rounded-full bg-[#141416] px-3.5 py-1 text-[11px] font-semibold text-white disabled:opacity-40"
              >
                {t.fleet.sendNoticeBtn}
              </button>
            </div>
          </div>
        )}

        {/* Inline End Task Reason Dialog */}
        {killTarget && (
          <div className="mt-3 rounded-2xl border border-rose-500/35 bg-rose-500/10 p-3.5">
            <div className="flex items-start gap-2">
              <ShieldAlert className="mt-0.5 h-4 w-4 shrink-0 text-rose-500" />
              <div className="min-w-0 flex-1">
                <p className="aegis-text-primary text-xs font-bold">
                  {t.fleet.endTaskTitle} {node.displayName}: {killTarget.friendlyName}
                </p>
                <p className="aegis-text-muted mt-0.5 text-[11px]">{t.fleet.reasonLabel}</p>
                <div className="mt-2 flex flex-wrap gap-1.5">
                  {quickReasons.map((r) => (
                    <button
                      key={r}
                      type="button"
                      onClick={() => setReason(r)}
                      className={`rounded-full px-2.5 py-1 text-[10px] font-semibold transition ${
                        reason === r
                          ? "bg-[#141416] text-white"
                          : "aegis-subtle-surface aegis-text-secondary"
                      }`}
                    >
                      {r}
                    </button>
                  ))}
                </div>
                <input
                  type="text"
                  value={reason}
                  onChange={(e) => setReason(e.target.value)}
                  placeholder={t.fleet.reasonCustomPlaceholder}
                  className="aegis-subtle-surface aegis-text-primary mt-2 w-full rounded-xl px-3 py-1.5 text-xs outline-none"
                />
                <div className="mt-2.5 flex justify-end gap-2">
                  <button
                    type="button"
                    onClick={() => setKillTarget(null)}
                    className="aegis-text-secondary rounded-full px-3 py-1 text-[11px] font-semibold"
                  >
                    {t.common.cancel}
                  </button>
                  <button
                    type="button"
                    disabled={busy}
                    onClick={() => {
                      const target = killTarget;
                      setKillTarget(null);
                      void runAction({
                        targetNodeId: node.nodeId,
                        actionType: "terminate_app",
                        processName: target.processName,
                        friendlyName: target.friendlyName,
                        pids: target.pids,
                        reason: reason.trim() || t.fleet.reasonUnauthorized,
                      });
                    }}
                    className="rounded-full bg-rose-600 px-3.5 py-1 text-[11px] font-bold text-white hover:bg-rose-700 disabled:opacity-45"
                  >
                    {t.fleet.sendCommandBtn}
                  </button>
                </div>
              </div>
            </div>
          </div>
        )}

        {/* Sub-Tabs */}
        <div className="aegis-subtle-surface mt-3 grid grid-cols-4 gap-1 rounded-full p-1 text-[11px] font-semibold">
          {(
            [
              { id: "processes", label: t.fleet.tabProcesses },
              { id: "network", label: t.fleet.tabNetwork },
              { id: "hardware", label: t.fleet.tabHardware },
              { id: "log", label: t.fleet.tabLog },
            ] as const
          ).map((item) => (
            <button
              key={item.id}
              type="button"
              onClick={() => setTab(item.id)}
              className={`truncate rounded-full px-2 py-1.5 transition ${
                tab === item.id ? "bg-[#141416] text-white" : "aegis-text-secondary"
              }`}
            >
              {item.label}
            </button>
          ))}
        </div>

        {/* Body */}
        <div className="aegis-scroll mt-3 min-h-0 flex-1 space-y-2 overflow-y-auto pr-1">
          {tab === "processes" &&
            (node.topHeavyApps.length === 0 ? (
              <p className="aegis-text-muted py-10 text-center text-xs">{t.fleet.emptyProcesses}</p>
            ) : (
              node.topHeavyApps.map((app) => {
                const flagged = flagSet.has(app.processName.toLowerCase());
                return (
                  <div
                    key={`${app.processName}-${app.friendlyName}`}
                    className={`aegis-subtle-surface flex items-center justify-between gap-3 rounded-2xl px-3.5 py-2.5 text-xs ${
                      flagged ? "ring-1 ring-rose-500/40" : ""
                    }`}
                  >
                    <div className="min-w-0">
                      <div className="flex items-center gap-1.5">
                        <span className="aegis-text-primary truncate font-semibold">
                          {app.friendlyName}
                        </span>
                        {flagged && (
                          <span className="rounded-full bg-rose-500/15 px-1.5 py-0.5 text-[9px] font-bold text-rose-500">
                            {t.fleet.flaggedBadge}
                          </span>
                        )}
                      </div>
                      <p className="aegis-text-muted truncate font-mono text-[10px]">
                        {app.processName} • {app.totalRamMb.toFixed(0)} MB •{" "}
                        {app.totalCpuPercent.toFixed(1)}% CPU
                      </p>
                    </div>
                    {app.isProtected ? (
                      <span className="aegis-text-muted inline-flex shrink-0 items-center gap-1 rounded-full bg-zinc-500/10 px-2.5 py-1 text-[10px] font-semibold">
                        <Lock className="h-3 w-3" />
                        {t.common.protected}
                      </span>
                    ) : (
                      <button
                        type="button"
                        disabled={node.status !== "ONLINE"}
                        onClick={() =>
                          setKillTarget({
                            processName: app.processName,
                            friendlyName: app.friendlyName,
                            pids: app.pids,
                          })
                        }
                        className="shrink-0 rounded-full border border-rose-500/35 bg-rose-500/12 px-3 py-1 text-[11px] font-bold text-rose-500 transition hover:bg-rose-600 hover:text-white disabled:opacity-40"
                      >
                        {t.fleet.endTaskBtn}
                      </button>
                    )}
                  </div>
                );
              })
            ))}

          {tab === "network" &&
            (node.topNetworkApps.length === 0 ? (
              <p className="aegis-text-muted py-10 text-center text-xs">{t.fleet.emptyNetApps}</p>
            ) : (
              node.topNetworkApps.map((net) => (
                <div
                  key={`${net.processName}-${net.friendlyName}`}
                  className="aegis-subtle-surface flex items-center justify-between gap-3 rounded-2xl px-3.5 py-2.5 text-xs"
                >
                  <div className="min-w-0">
                    <p className="aegis-text-primary truncate font-semibold">{net.friendlyName}</p>
                    <p className="aegis-text-muted flex items-center gap-2 text-[10.5px] tabular-nums">
                      <span className="inline-flex items-center gap-0.5 text-emerald-500">
                        <ArrowDown className="h-3 w-3" />
                        {net.downloadMbps.toFixed(1)} Mbps
                      </span>
                      <span className="inline-flex items-center gap-0.5 text-sky-500">
                        <ArrowUp className="h-3 w-3" />
                        {net.uploadMbps.toFixed(1)} Mbps
                      </span>
                      <span>• {net.sessionTotalMb.toFixed(1)} MB</span>
                    </p>
                  </div>
                  {!net.isProtected && node.status === "ONLINE" && (
                    <button
                      type="button"
                      onClick={() =>
                        setKillTarget({
                          processName: net.processName,
                          friendlyName: net.friendlyName,
                          pids: net.pids,
                        })
                      }
                      className="shrink-0 rounded-full border border-rose-500/35 bg-rose-500/12 px-3 py-1 text-[11px] font-bold text-rose-500 transition hover:bg-rose-600 hover:text-white"
                    >
                      {t.fleet.endTaskBtn}
                    </button>
                  )}
                </div>
              ))
            ))}

          {tab === "hardware" && (
            <div className="space-y-2.5 text-xs">
              <div className="aegis-subtle-surface grid grid-cols-1 gap-2.5 rounded-2xl p-3.5 sm:grid-cols-2">
                <div>
                  <p className="aegis-text-muted text-[10px]">{t.fleet.deviceLabel}</p>
                  <p className="aegis-text-primary font-semibold">
                    {node.hardware.manufacturer} {node.hardware.model}
                  </p>
                </div>
                <div>
                  <p className="aegis-text-muted text-[10px]">{t.fleet.osLabel}</p>
                  <p className="aegis-text-primary font-semibold">
                    {node.hardware.osName} ({node.hardware.osBuild}
                    {node.hardware.architecture ? ` • ${node.hardware.architecture}` : ""})
                  </p>
                </div>
                <div className="sm:col-span-2">
                  <p className="aegis-text-muted flex items-center gap-1 text-[10px]">
                    <Cpu className="h-3 w-3" />
                    CPU
                  </p>
                  <p className="aegis-text-primary font-semibold">
                    {node.hardware.cpuModel} ({node.hardware.cpuPhysicalCores}C /{" "}
                    {node.hardware.cpuLogicalCores}T)
                  </p>
                </div>
                <div>
                  <p className="aegis-text-muted text-[10px]">{t.fleet.memoryLabel}</p>
                  <p className="aegis-text-primary font-semibold">
                    {node.hardware.ramSummary}
                    {node.hardware.ramSlotsUsed
                      ? ` • ${node.hardware.ramSlotsUsed} ${t.fleet.slotsSuffix}`
                      : ""}
                  </p>
                </div>
                <div>
                  <p className="aegis-text-muted text-[10px]">{t.fleet.gpuLabel}</p>
                  <p className="aegis-text-primary font-semibold">
                    {node.hardware.gpuName}
                    {node.hardware.gpuVramGb ? ` (${node.hardware.gpuVramGb} GB)` : ""}
                  </p>
                </div>
                {node.hardware.motherboard && (
                  <div>
                    <p className="aegis-text-muted text-[10px]">{t.fleet.motherboardLabel}</p>
                    <p className="aegis-text-primary truncate font-semibold">
                      {node.hardware.motherboard}
                    </p>
                  </div>
                )}
                {node.hardware.biosVersion && (
                  <div>
                    <p className="aegis-text-muted text-[10px]">{t.fleet.biosLabel}</p>
                    <p className="aegis-text-primary font-mono font-semibold">
                      {node.hardware.biosVersion}
                    </p>
                  </div>
                )}
                <div>
                  <p className="aegis-text-muted text-[10px]">{t.fleet.ipLabel}</p>
                  <p className="aegis-text-primary font-mono font-semibold">{node.ipAddress}</p>
                </div>
                <div>
                  <p className="aegis-text-muted text-[10px]">{t.fleet.gatewayLabel}</p>
                  <p className="aegis-text-primary font-mono font-semibold">
                    {node.hardware.defaultGateway || "—"}
                  </p>
                </div>
              </div>

              <div className="aegis-subtle-surface rounded-2xl p-3.5">
                <p className="aegis-text-primary mb-2 flex items-center gap-1.5 font-bold">
                  <Network className="h-3.5 w-3.5" />
                  {t.fleet.adaptersTitle}
                </p>
                {!node.hardware.networkAdapters || node.hardware.networkAdapters.length === 0 ? (
                  <p className="aegis-text-muted text-[11px]">{t.fleet.noAdapters}</p>
                ) : (
                  <div className="space-y-2">
                    {node.hardware.networkAdapters.map((ad, idx) => (
                      <div
                        key={`${ad.name}-${ad.macAddress ?? idx}`}
                        className="rounded-xl border border-zinc-500/15 bg-zinc-500/5 px-3 py-2 text-[11px]"
                      >
                        <div className="flex items-center justify-between gap-2">
                          <span className="aegis-text-primary inline-flex min-w-0 items-center gap-1.5 font-semibold">
                            {ad.kind === "Wi-Fi" ? (
                              <Wifi className="h-3.5 w-3.5 shrink-0 text-sky-500" />
                            ) : (
                              <Network className="h-3.5 w-3.5 shrink-0 text-emerald-500" />
                            )}
                            <span className="truncate">{ad.name}</span>
                            <span className="aegis-text-muted shrink-0 rounded-full bg-zinc-500/15 px-1.5 py-0.5 text-[9.5px] font-semibold">
                              {ad.kind}
                            </span>
                          </span>
                          {ad.linkSpeedMbps && (
                            <span className="shrink-0 font-mono text-[10px] font-semibold text-emerald-500 tabular-nums">
                              {ad.linkSpeedMbps >= 1000
                                ? `${(ad.linkSpeedMbps / 1000).toFixed(ad.linkSpeedMbps % 1000 === 0 ? 0 : 1)} Gbps`
                                : `${ad.linkSpeedMbps} Mbps`}
                            </span>
                          )}
                        </div>
                        {ad.description && ad.description !== ad.name && (
                          <p className="aegis-text-muted mt-0.5 truncate text-[10px]">
                            {ad.description}
                          </p>
                        )}
                        <div className="aegis-text-secondary mt-1 flex flex-wrap gap-x-3 gap-y-0.5 font-mono text-[10px]">
                          {ad.ipv4 && <span>IP: {ad.ipv4}</span>}
                          {ad.subnetMask && (
                            <span>
                              {t.fleet.subnetLabel}: {ad.subnetMask}
                            </span>
                          )}
                          {ad.macAddress && (
                            <span>
                              {t.fleet.macLabel}: {ad.macAddress}
                            </span>
                          )}
                          {ad.gateway && <span>GW: {ad.gateway}</span>}
                          {ad.dnsServers && ad.dnsServers.length > 0 && (
                            <span>
                              {t.fleet.dnsLabel}: {ad.dnsServers.slice(0, 2).join(", ")}
                            </span>
                          )}
                        </div>
                      </div>
                    ))}
                  </div>
                )}
              </div>

              <div className="aegis-subtle-surface rounded-2xl p-3.5">
                <p className="aegis-text-primary mb-2 flex items-center gap-1.5 font-bold">
                  <HardDrive className="h-3.5 w-3.5" />
                  {t.fleet.storageTitle}
                </p>
                <div className="space-y-2">
                  {node.hardware.storageDrives.map((d) => {
                    const usedPct =
                      d.totalGb > 0
                        ? Math.min(100, Math.max(2, Math.round(((d.totalGb - d.freeGb) / d.totalGb) * 100)))
                        : 0;
                    return (
                      <div key={`${d.mount}-${d.model}`} className="space-y-1 text-[11px]">
                        <div className="flex items-center justify-between gap-2">
                          <span className="aegis-text-primary truncate font-medium">
                            {d.mount} {d.model} ({d.kind})
                          </span>
                          <span className="aegis-text-muted shrink-0 tabular-nums">
                            {d.freeGb.toFixed(0)} / {d.totalGb.toFixed(0)} GB
                          </span>
                        </div>
                        <div className="h-1.5 w-full overflow-hidden rounded-full bg-zinc-500/18">
                          <div
                            className={`h-full rounded-full ${
                              usedPct >= 90 ? "bg-rose-500" : usedPct >= 75 ? "bg-amber-500" : "bg-emerald-500"
                            }`}
                            style={{ width: `${usedPct}%` }}
                          />
                        </div>
                      </div>
                    );
                  })}
                </div>
              </div>
            </div>
          )}

          {tab === "log" &&
            (nodeLogs.length === 0 ? (
              <p className="aegis-text-muted py-10 text-center text-xs">{t.fleet.noLogs}</p>
            ) : (
              nodeLogs.map((entry) => (
                <div key={entry.id} className="aegis-subtle-surface rounded-2xl p-3 text-xs">
                  <div className="flex items-center justify-between gap-2">
                    <span className="aegis-text-primary font-bold">{entry.targetLabel}</span>
                    <span className="aegis-text-muted font-mono text-[10px]">{entry.createdAt}</span>
                  </div>
                  <p className="aegis-text-secondary mt-0.5 text-[11px]">{entry.resultMessage}</p>
                  {entry.reason && (
                    <p className="aegis-text-muted mt-0.5 text-[10px]">{entry.reason}</p>
                  )}
                </div>
              ))
            ))}
        </div>
      </aside>
    </div>
  );
}
