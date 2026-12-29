import { useState } from "react";
import {
  Check,
  CheckCircle2,
  ChevronDown,
  ChevronUp,
  Copy,
  Lock,
  Play,
  RotateCcw,
  ShieldAlert,
  Sparkles,
  Terminal,
  XCircle,
} from "lucide-react";
import { useI18n } from "../i18n/I18nContext";
import { AegisLogo } from "./AegisLogo";
import type { ActionPlan, AgentState, CloudQuotaInfo } from "../types/agent";
import { RiskBadge } from "./ui/StateBadge";

interface ActionPlanConsoleProps {
  agentState: AgentState;
  activePlan: ActionPlan | null;
  isSignedIn?: boolean;
  guestQuota?: CloudQuotaInfo | null;
  onOpenAccount?: () => void;
  onToggleItem: (itemId: string) => void;
  onApproveAndExecute: () => void;
  onRejectPlan: () => void;
  onRunDeepAudit: () => void;
  onOpenRollback: () => void;
  onReturnToMonitoring: () => void;
}

export function ActionPlanConsole({
  agentState,
  activePlan,
  isSignedIn = true,
  guestQuota = null,
  onOpenAccount,
  onToggleItem,
  onApproveAndExecute,
  onRejectPlan,
  onRunDeepAudit,
  onOpenRollback,
  onReturnToMonitoring,
}: ActionPlanConsoleProps) {
  const { lang, t } = useI18n();
  const [expandedTechIds, setExpandedTechIds] = useState<Record<string, boolean>>({});
  const [copiedId, setCopiedId] = useState<string | null>(null);

  const toggleTech = (id: string) => {
    setExpandedTechIds((prev) => ({ ...prev, [id]: !prev[id] }));
  };

  const handleCopyScript = (itemId: string, script: string) => {
    void navigator.clipboard?.writeText(script).then(() => {
      setCopiedId(itemId);
      window.setTimeout(() => setCopiedId((prev) => (prev === itemId ? null : prev)), 1600);
    });
  };

  const isInProgress =
    agentState === "TRIGGERED" ||
    agentState === "DIAGNOSING" ||
    agentState === "PLANNING" ||
    agentState === "SNAPSHOTTING" ||
    agentState === "EXECUTING" ||
    agentState === "VERIFYING";

  const showGuestCta = !isSignedIn && guestQuota && guestQuota.remainingToday <= 2 && onOpenAccount;

  if (!activePlan) {
    return (
      <div className="flex flex-col gap-3">
        {showGuestCta && (
          <div className="flex flex-wrap items-center justify-between gap-2 rounded-2xl border border-amber-500/30 bg-amber-500/12 px-4 py-2.5">
            <span className="aegis-text-primary text-[11.5px] font-medium">
              {t.account.guestLimitBarPrefix} ({guestQuota.remainingToday}/{guestQuota.dailyLimit}){" "}
              {t.account.guestLimitBarSuffix}
            </span>
            <button
              type="button"
              onClick={onOpenAccount}
              className="shrink-0 rounded-full bg-[#141416] px-3.5 py-1 text-[11px] font-semibold text-white transition hover:bg-zinc-800"
            >
              {t.account.signInVerifyBtn}
            </button>
          </div>
        )}
      <div className="aegis-card flex min-h-[380px] flex-col items-center justify-center rounded-[24px] p-8 text-center">
        {isInProgress ? (
          <div className="flex h-12 w-12 items-center justify-center rounded-2xl bg-[#141416] text-white">
            <Sparkles className="h-5 w-5 animate-pulse" />
          </div>
        ) : (
          <AegisLogo size={48} />
        )}
        <h2 className="aegis-text-primary mt-4 text-base font-bold">
          {isInProgress
            ? `${lang === "en" ? "Agent Working" : "Agen Sedang Bekerja"} (${agentState})`
            : t.plan.emptyTitle}
        </h2>
        <p className="aegis-text-muted mt-1.5 max-w-md text-xs leading-relaxed">
          {isInProgress ? t.trace.subtitle : t.plan.emptySub}
        </p>
        {!isInProgress && (
          <button
            type="button"
            onClick={onRunDeepAudit}
            className="mt-5 inline-flex items-center gap-2 rounded-full bg-[#141416] px-4 py-2 text-xs font-semibold text-white transition hover:bg-zinc-800"
          >
            <Play className="h-3.5 w-3.5" />
            {t.plan.runAudit}
          </button>
        )}
      </div>
      </div>
    );
  }

  const isGateLocked = agentState === "AWAITING_HUMAN_APPROVAL";
  const selectedCount = activePlan.items.filter((i) => i.selected).length;

  return (
    <div className="relative flex flex-col gap-5 pb-24">
      {isGateLocked && (
        <div className="flex flex-wrap items-center justify-between gap-3 rounded-[22px] border border-amber-500/35 bg-amber-500/14 px-5 py-3.5">
          <div className="flex items-center gap-3">
            <div className="flex h-9 w-9 shrink-0 items-center justify-center rounded-xl bg-amber-500/20 text-amber-600">
              <Lock className="h-4 w-4" />
            </div>
            <div>
              <p className="aegis-text-primary text-xs font-bold">
                {t.plan.hitlGateTitle} (AWAITING_HUMAN_APPROVAL)
              </p>
              <p className="aegis-text-secondary text-[11px]">
                {t.plan.hitlGateSub}
              </p>
            </div>
          </div>
          <span className="aegis-subtle-surface aegis-text-primary rounded-full px-3 py-1 text-[10px] font-bold">
            Token Gate Active
          </span>
        </div>
      )}

      {agentState === "COMPLETED" && activePlan.beforeAfter && (
        <section className="rounded-[24px] border border-emerald-500/30 bg-emerald-500/10 p-5">
          <div className="flex flex-wrap items-center justify-between gap-3">
            <div className="flex items-center gap-2.5">
              <CheckCircle2 className="h-5 w-5 text-emerald-600" />
              <div>
                <h2 className="aegis-text-primary text-sm font-bold">
                  {t.plan.beforeAfter}
                </h2>
                <p className="aegis-text-secondary text-xs">
                  {activePlan.beforeAfter.verificationNote}
                </p>
              </div>
            </div>
            <div className="flex flex-wrap items-center gap-2">
              <button
                type="button"
                onClick={onOpenRollback}
                className="aegis-subtle-surface aegis-text-primary inline-flex items-center gap-1.5 rounded-full px-3 py-1.5 text-xs font-semibold transition hover:opacity-85"
              >
                <RotateCcw className="h-3.5 w-3.5" />
                {t.plan.viewRollback}
              </button>
              <button
                type="button"
                onClick={onReturnToMonitoring}
                className="rounded-full bg-[#141416] px-3.5 py-1.5 text-xs font-semibold text-white hover:bg-zinc-800"
              >
                {t.plan.backToMonitoring}
              </button>
            </div>
          </div>

          <div className="mt-4 grid gap-3 sm:grid-cols-3">
            <div className="aegis-subtle-surface rounded-2xl p-3.5">
              <p className="aegis-text-muted text-[10px] font-semibold uppercase">{t.plan.ramUsageLabel}</p>
              <p className="aegis-text-primary mt-1 text-base font-bold tabular-nums">
                {activePlan.beforeAfter.ramBeforePercent}% → {activePlan.beforeAfter.ramAfterPercent}%
              </p>
              <p className="text-[11px] font-medium text-emerald-600 tabular-nums">
                {t.plan.freedPrefix} +{activePlan.beforeAfter.ramSavedGb} GB
              </p>
            </div>
            <div className="aegis-subtle-surface rounded-2xl p-3.5">
              <p className="aegis-text-muted text-[10px] font-semibold uppercase">{t.plan.driveSpaceLabel}</p>
              <p className="aegis-text-primary mt-1 text-base font-bold tabular-nums">
                {activePlan.beforeAfter.diskBeforeFreeGb} GB → {activePlan.beforeAfter.diskAfterFreeGb} GB
              </p>
              <p className="text-[11px] font-medium text-emerald-600 tabular-nums">
                {t.plan.reclaimedPrefix} +{activePlan.beforeAfter.diskSavedGb} GB
              </p>
            </div>
            <div className="aegis-subtle-surface rounded-2xl p-3.5">
              <p className="aegis-text-muted text-[10px] font-semibold uppercase">{t.plan.healthScoreLabel}</p>
              <p className="aegis-text-primary mt-1 text-base font-bold tabular-nums">
                {activePlan.beforeAfter.healthBefore} → {activePlan.beforeAfter.healthAfter}
              </p>
              <p className="text-[11px] font-medium text-emerald-600">{t.plan.verifiedLabel}</p>
            </div>
          </div>
        </section>
      )}

      {/* Obsidian Plain-Language Summary */}
      <section className="aegis-obsidian rounded-[24px] p-6">
        <div className="flex flex-wrap items-start justify-between gap-3">
          <div>
            <p className="text-[11px] font-semibold tracking-wider text-zinc-400 uppercase">
              Plain-Language Diagnosis
            </p>
            <h2 className="mt-1 text-base font-bold text-white">{activePlan.triggerTitle}</h2>
          </div>
          <span className="rounded-full bg-[#E4E4E7] px-3 py-1 text-xs font-bold text-[#141416]">
            {activePlan.totalEstimatedSavings}
          </span>
        </div>

        <div className="mt-4 grid gap-3 md:grid-cols-2">
          <div className="rounded-2xl bg-white/8 p-4">
            <p className="text-[10px] font-bold tracking-wider text-zinc-400 uppercase">
              {t.plan.whatHappened}
            </p>
            <p className="mt-1.5 text-xs leading-relaxed text-zinc-100">
              {activePlan.plainSummary}
            </p>
          </div>
          <div className="rounded-2xl bg-white/8 p-4">
            <p className="text-[10px] font-bold tracking-wider text-zinc-400 uppercase">
              {t.plan.rootCauseEvidence}
            </p>
            <p className="mt-1.5 text-xs leading-relaxed text-zinc-200">{activePlan.rootCause}</p>
          </div>
        </div>
      </section>

      {/* Granular Plan Items */}
      <section className="flex flex-col gap-3">
        <div className="flex items-center justify-between px-1">
          <h3 className="aegis-glass-label text-xs font-bold tracking-wider uppercase">
            {t.plan.structuredPlanPrefix} ({activePlan.items.length} {t.plan.stepsUnit})
          </h3>
          {activePlan.approvalToken && (
            <span className="aegis-text-muted font-mono text-[11px]">
              token: {activePlan.approvalToken}
            </span>
          )}
        </div>

        {activePlan.items.map((item) => {
          const techExpanded = Boolean(expandedTechIds[item.id]);
          const isPwshCmd = item.toolName === "run_pwsh_command";
          const pwshScript =
            isPwshCmd && typeof (item.toolArgs as { script?: unknown })?.script === "string"
              ? (item.toolArgs as { script: string }).script
              : "";
          return (
            <article
              key={item.id}
              className={`rounded-[22px] p-4 transition-all duration-200 ${
                item.selected ? "aegis-card" : "aegis-subtle-surface opacity-75"
              }`}
            >
              <div className="flex items-start gap-3.5">
                <button
                  type="button"
                  disabled={!isGateLocked}
                  onClick={() => onToggleItem(item.id)}
                  aria-label={`${t.plan.selectActionAria} ${item.title}`}
                  className={`mt-0.5 flex h-5 w-5 shrink-0 items-center justify-center rounded-md border transition ${
                    item.selected
                      ? "border-[#141416] bg-[#141416] text-white"
                      : "border-zinc-400 bg-white/80 text-transparent"
                  } disabled:cursor-not-allowed`}
                >
                  <Check className="h-3.5 w-3.5" />
                </button>

                <div className="min-w-0 flex-1 space-y-2">
                  <div className="flex flex-wrap items-center justify-between gap-2">
                    <div className="flex flex-wrap items-center gap-2">
                      <h4 className="aegis-text-primary text-sm font-bold">{item.title}</h4>
                      {isPwshCmd && (
                        <span className="inline-flex items-center gap-1 rounded-full border border-sky-500/30 bg-sky-500/15 px-2.5 py-0.5 text-[10px] font-bold text-sky-400">
                          <Terminal className="h-3 w-3" />
                          {t.chat.pwshCmdBadge}
                        </span>
                      )}
                    </div>
                    <div className="flex flex-wrap items-center gap-1.5">
                      <RiskBadge risk={item.riskLevel} />
                      <span className="aegis-subtle-surface aegis-text-secondary rounded-full px-2.5 py-0.5 text-[10px] font-semibold">
                        {item.reversibilityLabel}
                      </span>
                      {item.status !== "PENDING" && (
                        <span className="rounded-full bg-[#141416] px-2.5 py-0.5 text-[10px] font-bold text-white">
                          {item.status}
                        </span>
                      )}
                    </div>
                  </div>

                  <p className="aegis-text-secondary text-xs leading-relaxed">
                    <strong className="aegis-text-primary">{t.plan.whyRecommended}</strong>{" "}
                    {item.whyRecommended}
                  </p>

                  {/* Exact PowerShell script ALWAYS visible before user approves */}
                  {isPwshCmd && pwshScript && (
                    <div className="overflow-hidden rounded-2xl border border-white/10 bg-[#111318]">
                      <div className="flex items-center justify-between border-b border-white/10 px-3 py-1.5">
                        <span className="text-[10px] font-semibold text-zinc-400">
                          {t.chat.pwshScriptPreview}
                        </span>
                        <button
                          type="button"
                          onClick={() => handleCopyScript(item.id, pwshScript)}
                          className="inline-flex items-center gap-1 rounded-md bg-white/10 px-2.5 py-0.5 text-[10px] font-semibold text-zinc-200 transition hover:bg-white/20"
                        >
                          {copiedId === item.id ? (
                            <Check className="h-3 w-3 text-emerald-400" />
                          ) : (
                            <Copy className="h-3 w-3" />
                          )}
                          {copiedId === item.id ? t.chat.pwshCopied : t.chat.pwshCopy}
                        </button>
                      </div>
                      <pre className="max-h-48 overflow-auto p-3 font-mono text-[11px] leading-relaxed text-emerald-300">
                        {pwshScript}
                      </pre>
                    </div>
                  )}

                  <div className="flex flex-wrap items-center justify-between gap-2 pt-1">
                    <span className="aegis-subtle-surface aegis-text-primary rounded-full px-2.5 py-1 text-[11px] font-semibold">
                      {item.estimatedImpact}
                    </span>

                    {!isPwshCmd && (
                      <button
                        type="button"
                        onClick={() => toggleTech(item.id)}
                        className="aegis-text-secondary inline-flex items-center gap-1 text-[11px] font-semibold hover:opacity-80"
                      >
                        <Terminal className="h-3.5 w-3.5" />
                        {techExpanded ? t.plan.hideTechDetails : t.plan.viewTechDetails}
                        {techExpanded ? (
                          <ChevronUp className="h-3.5 w-3.5" />
                        ) : (
                          <ChevronDown className="h-3.5 w-3.5" />
                        )}
                      </button>
                    )}
                  </div>

                  {!isPwshCmd && techExpanded && (
                    <div className="mt-2 rounded-2xl bg-[#141416] p-3 font-mono text-[11px] text-zinc-200">
                      <p className="text-zinc-400">
                        Tier-2 Whitelisted Tool:{" "}
                        <span className="font-semibold text-white">{item.toolName}</span>
                      </p>
                      <pre className="mt-1 overflow-x-auto text-[11px] text-emerald-300">
                        {JSON.stringify(item.toolArgs, null, 2)}
                      </pre>
                    </div>
                  )}
                </div>
              </div>
            </article>
          );
        })}
      </section>

      {isGateLocked && (
        <div className="aegis-sticky-glass sticky bottom-0 z-20 flex flex-wrap items-center justify-between gap-3 rounded-[22px] px-5 py-3.5">
          <div className="flex items-center gap-3">
            <span className="inline-flex items-center gap-1.5 rounded-full border border-emerald-500/30 bg-emerald-500/12 px-2.5 py-1 text-[11px] font-semibold text-emerald-600">
              <ShieldAlert className="h-3.5 w-3.5" />
              Auto-Snapshot Ready
            </span>
            <span className="aegis-text-secondary text-xs font-medium tabular-nums">
              {selectedCount} / {activePlan.items.length}
            </span>
          </div>

          <div className="flex flex-wrap items-center gap-2">
            <button
              type="button"
              onClick={onRejectPlan}
              className="aegis-subtle-surface aegis-text-primary inline-flex items-center gap-1.5 rounded-full px-4 py-2 text-xs font-semibold transition hover:opacity-80"
            >
              <XCircle className="h-3.5 w-3.5" />
              {t.plan.reject}
            </button>
            <button
              type="button"
              disabled={selectedCount === 0}
              onClick={onApproveAndExecute}
              className="inline-flex items-center gap-1.5 rounded-full bg-[#141416] px-5 py-2 text-xs font-semibold text-white shadow-sm transition hover:bg-zinc-800 disabled:cursor-not-allowed disabled:opacity-40"
            >
              <CheckCircle2 className="h-3.5 w-3.5" />
              {t.plan.approveExecute}
            </button>
          </div>
        </div>
      )}
    </div>
  );
}
