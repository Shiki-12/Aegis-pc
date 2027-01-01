import { useEffect, useState } from "react";
import { Laptop, Radar, Server } from "lucide-react";
import { useI18n } from "../i18n/I18nContext";
import { aegisBridge } from "../services/aegisBridge";
import type { DiscoveredFleetServer, FleetStatusSnapshot } from "../types/agent";
import { isAcceptedJoinCode, joinCodeDigits } from "../utils/joinCode";
import { FleetClientPanel } from "./fleet/FleetClientPanel";
import { FleetServerDashboard } from "./fleet/FleetServerDashboard";

interface FleetViewProps {
  status: FleetStatusSnapshot;
  onStatusChange: (next: FleetStatusSnapshot) => void;
  onRunFleetAiAdvisor?: () => void;
}

export function FleetView({ status, onStatusChange, onRunFleetAiAdvisor }: FleetViewProps) {
  const { t } = useI18n();
  const [serverNameInput, setServerNameInput] = useState("");
  const [clientNameInput, setClientNameInput] = useState("");
  const [manualMode, setManualMode] = useState(false);
  const [serverAddr, setServerAddr] = useState("");
  const [joinCode, setJoinCode] = useState("");
  const [discovered, setDiscovered] = useState<DiscoveredFleetServer[]>([]);
  const [scanning, setScanning] = useState(false);
  const [busy, setBusy] = useState(false);
  const [errMsg, setErrMsg] = useState<string | null>(null);

  useEffect(() => {
    if (status.role === "standalone") {
      setErrMsg(null);
    }
  }, [status.role]);

  const handleStartServer = async () => {
    setBusy(true);
    setErrMsg(null);
    try {
      const next = await aegisBridge.startFleetServer(serverNameInput.trim() || undefined);
      onStatusChange(next);
    } catch (err) {
      setErrMsg(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  const handleScanLan = async () => {
    setScanning(true);
    setErrMsg(null);
    try {
      const list = await aegisBridge.discoverFleetServers(2400);
      setDiscovered(list);
      if (list.length === 1) {
        setServerAddr(`${list[0].ip}:${list[0].port}`);
      }
    } catch (err) {
      setErrMsg(err instanceof Error ? err.message : String(err));
    } finally {
      setScanning(false);
    }
  };

  const handleConnect = async () => {
    setBusy(true);
    setErrMsg(null);
    try {
      const next = await aegisBridge.connectFleetClient(
        serverAddr.trim(),
        joinCodeDigits(joinCode),
        clientNameInput.trim() || undefined,
      );
      onStatusChange(next);
    } catch (err) {
      setErrMsg(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  if (status.role === "server") {
    return (
      <FleetServerDashboard
        status={status}
        onStopServer={() => void aegisBridge.stopFleetServer().then(onStatusChange)}
        onRegenerateJoinCode={() => void aegisBridge.regenerateFleetJoinCode().then(onStatusChange)}
        onTogglePreview={(en) => void aegisBridge.setFleetPreviewMode(en).then(onStatusChange)}
        onUpdateWatchlist={(kws) =>
          void aegisBridge.updateFleetWatchlist(kws).then(onStatusChange).catch((e) => setErrMsg(String(e)))
        }
        onRemoveNode={(id) => void aegisBridge.removeFleetNode(id).then(onStatusChange)}
        onApproveJoin={(reqId) =>
          void aegisBridge
            .approveFleetJoinRequest(reqId)
            .then(onStatusChange)
            .catch((e) => setErrMsg(String(e)))
        }
        onRejectJoin={(reqId) =>
          void aegisBridge
            .rejectFleetJoinRequest(reqId)
            .then(onStatusChange)
            .catch((e) => setErrMsg(String(e)))
        }
        onBlockClient={(key, label) =>
          void aegisBridge.blockFleetClient(key, label).then(onStatusChange)
        }
        onUnblockClient={(key) =>
          void aegisBridge.unblockFleetClient(key).then(onStatusChange)
        }
        onToggleAutoRotate={(enabled) =>
          void aegisBridge.setFleetAutoRotate(enabled).then(onStatusChange)
        }
        onRunFleetAiAdvisor={onRunFleetAiAdvisor}
        onDispatchCommand={async (payload) => {
          const next = await aegisBridge.dispatchFleetCommand(payload);
          onStatusChange(next);
        }}
        onDispatchBulk={async (payload) => {
          const next = await aegisBridge.dispatchFleetBulkCommand(payload);
          onStatusChange(next);
        }}
      />
    );
  }

  if (status.role === "client") {
    return (
      <FleetClientPanel
        status={status}
        onDisconnect={() => void aegisBridge.disconnectFleetClient().then(onStatusChange)}
      />
    );
  }

  // Standalone Role Chooser Lobby
  return (
    <div className="mx-auto flex max-w-4xl flex-col gap-5 pb-6">
      <div>
        <h2 className="aegis-glass-heading text-lg font-semibold tracking-tight">
          {t.fleet.title}
        </h2>
        <p className="aegis-glass-label text-xs">{t.fleet.subtitle}</p>
      </div>

      {errMsg && (
        <div className="rounded-2xl border border-rose-500/35 bg-rose-500/12 px-4 py-2.5 text-xs text-rose-500">
          {errMsg}
        </div>
      )}

      <div className="grid grid-cols-1 gap-4 md:grid-cols-2">
        {/* Server Card */}
        <section className="aegis-card flex flex-col justify-between gap-5 rounded-[24px] p-6">
          <div className="space-y-3">
            <div className="flex h-11 w-11 items-center justify-center rounded-2xl bg-[#141416] text-white">
              <Server className="h-5 w-5" />
            </div>
            <div>
              <h3 className="aegis-text-primary text-base font-bold">{t.fleet.hostTitle}</h3>
              <p className="aegis-text-muted mt-1 text-xs leading-relaxed">{t.fleet.hostSub}</p>
            </div>
            <input
              type="text"
              value={serverNameInput}
              onChange={(e) => setServerNameInput(e.target.value)}
              placeholder={t.fleet.serverNamePlaceholder}
              className="aegis-subtle-surface aegis-text-primary w-full rounded-2xl px-4 py-2.5 text-xs outline-none"
            />
          </div>

          <button
            type="button"
            disabled={busy}
            onClick={() => void handleStartServer()}
            className="w-full rounded-full bg-[#141416] px-5 py-2.5 text-xs font-semibold text-white transition hover:bg-zinc-800 disabled:opacity-45"
          >
            {t.fleet.startServerBtn}
          </button>
        </section>

        {/* Client Card */}
        <section className="aegis-card flex flex-col justify-between gap-4 rounded-[24px] p-6">
          <div className="space-y-3">
            <div className="flex items-center justify-between gap-2">
              <div className="aegis-subtle-surface aegis-text-primary flex h-11 w-11 items-center justify-center rounded-2xl">
                <Laptop className="h-5 w-5" />
              </div>
              <button
                type="button"
                disabled={scanning}
                onClick={() => void handleScanLan()}
                className="aegis-subtle-surface aegis-text-primary inline-flex items-center gap-1.5 rounded-full px-3.5 py-1.5 text-xs font-semibold disabled:opacity-50"
              >
                <Radar className={`h-3.5 w-3.5 ${scanning ? "animate-spin" : ""}`} />
                {scanning ? t.fleet.scanningLan : t.fleet.scanLanBtn}
              </button>
            </div>

            <div>
              <h3 className="aegis-text-primary text-base font-bold">{t.fleet.joinTitle}</h3>
              <p className="aegis-text-muted mt-1 text-xs leading-relaxed">{t.fleet.joinSub}</p>
            </div>

            {discovered.length > 0 && (
              <div className="space-y-1.5">
                {discovered.map((srv) => {
                  const addr = `${srv.ip}:${srv.port}`;
                  const active = serverAddr === addr;
                  return (
                    <button
                      key={srv.serverId}
                      type="button"
                      onClick={() => setServerAddr(addr)}
                      className={`flex w-full items-center justify-between rounded-2xl px-3.5 py-2 text-left text-xs transition ${
                        active
                          ? "bg-[#141416] text-white"
                          : "aegis-subtle-surface aegis-text-primary"
                      }`}
                    >
                      <span className="font-semibold">{srv.serverName}</span>
                      <span className="font-mono text-[10px] opacity-80">{addr}</span>
                    </button>
                  );
                })}
              </div>
            )}

            {discovered.length === 0 && !scanning && !manualMode && (
              <p className="aegis-text-muted text-[11px]">{t.fleet.noServersFound}</p>
            )}

            <button
              type="button"
              onClick={() => setManualMode((m) => !m)}
              className="aegis-text-secondary text-[11px] font-semibold hover:underline"
            >
              {t.fleet.manualIpToggle}
            </button>

            {(manualMode || serverAddr) && (
              <input
                type="text"
                value={serverAddr}
                onChange={(e) => setServerAddr(e.target.value)}
                placeholder={t.fleet.serverAddrPlaceholder}
                className="aegis-subtle-surface aegis-text-primary w-full rounded-2xl px-4 py-2 text-xs font-mono outline-none"
              />
            )}

            <div className="grid grid-cols-2 gap-2">
              <input
                type="text"
                value={joinCode}
                onChange={(e) => setJoinCode(e.target.value.replace(/[^\d\s-]/g, "").slice(0, 14))}
                inputMode="numeric"
                maxLength={14}
                autoComplete="one-time-code"
                placeholder={t.fleet.joinCodePlaceholder}
                className="aegis-subtle-surface aegis-text-primary w-full rounded-2xl px-3.5 py-2 text-xs font-mono outline-none"
              />
              <input
                type="text"
                value={clientNameInput}
                onChange={(e) => setClientNameInput(e.target.value)}
                placeholder={t.fleet.displayNamePlaceholder}
                className="aegis-subtle-surface aegis-text-primary w-full rounded-2xl px-3.5 py-2 text-xs outline-none"
              />
            </div>
          </div>

          <button
            type="button"
            disabled={busy || !serverAddr.trim() || !isAcceptedJoinCode(joinCode)}
            onClick={() => void handleConnect()}
            className="w-full rounded-full bg-[#141416] px-5 py-2.5 text-xs font-semibold text-white transition hover:bg-zinc-800 disabled:opacity-45"
          >
            {t.fleet.connectBtn}
          </button>
        </section>
      </div>
    </div>
  );
}
