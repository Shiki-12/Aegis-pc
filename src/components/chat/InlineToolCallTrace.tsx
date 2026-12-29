import { useState } from "react";
import {
  Check,
  CheckCircle2,
  ChevronDown,
  ChevronRight,
  Copy,
  Loader2,
  Terminal,
  XCircle,
} from "lucide-react";
import { useI18n } from "../../i18n/I18nContext";
import type { ChatToolCallRecord } from "../../types/agent";

interface InlineToolCallTraceProps {
  calls: ChatToolCallRecord[];
  activeToolName?: string | null;
}

function parsePwshArgs(argsJson: string): { script: string; reason: string } | null {
  try {
    const parsed = JSON.parse(argsJson) as { script?: unknown; reason?: unknown };
    if (typeof parsed.script === "string" && parsed.script.trim()) {
      return {
        script: parsed.script,
        reason: typeof parsed.reason === "string" ? parsed.reason.trim() : "",
      };
    }
  } catch {
    return null;
  }
  return null;
}

function CopyScriptButton({ text }: { text: string }) {
  const { t } = useI18n();
  const [copied, setCopied] = useState(false);

  const handleCopy = () => {
    void navigator.clipboard?.writeText(text).then(() => {
      setCopied(true);
      window.setTimeout(() => setCopied(false), 1600);
    });
  };

  return (
    <button
      type="button"
      onClick={handleCopy}
      className="inline-flex items-center gap-1 rounded-md bg-white/10 px-2 py-0.5 text-[9.5px] font-semibold text-zinc-200 transition hover:bg-white/20"
    >
      {copied ? <Check className="h-2.5 w-2.5 text-emerald-400" /> : <Copy className="h-2.5 w-2.5" />}
      {copied ? t.chat.pwshCopied : t.chat.pwshCopy}
    </button>
  );
}

export function InlineToolCallTrace({ calls, activeToolName }: InlineToolCallTraceProps) {
  const { t } = useI18n();
  const [expanded, setExpanded] = useState(false);
  const [openScripts, setOpenScripts] = useState<Record<string, boolean>>({});

  if (calls.length === 0 && !activeToolName) return null;

  const totalMs = calls.reduce((acc, c) => acc + c.durationMs, 0);

  return (
    <div className="mb-2">
      <button
        type="button"
        onClick={() => setExpanded((v) => !v)}
        className="aegis-subtle-surface aegis-text-secondary inline-flex items-center gap-2 rounded-full px-3 py-1 text-[11px] font-medium transition hover:opacity-85"
      >
        {activeToolName ? (
          <>
            <Loader2 className="h-3 w-3 animate-spin text-sky-400" />
            <span>
              {t.chat.inspectingTool}{" "}
              <code className="font-mono font-semibold">
                {activeToolName === "run_readonly_pwsh" ? t.chat.pwshInspectLabel : activeToolName}
              </code>
              ...
            </span>
          </>
        ) : (
          <>
            <CheckCircle2 className="h-3 w-3 text-emerald-500" />
            <span className="tabular-nums">
              {t.chat.usedToolsPrefix} {calls.length}{" "}
              {calls.length === 1 ? t.chat.toolSingular : t.chat.toolPlural} • {totalMs} ms
            </span>
            {expanded ? (
              <ChevronDown className="h-3 w-3 opacity-70" />
            ) : (
              <ChevronRight className="h-3 w-3 opacity-70" />
            )}
          </>
        )}
      </button>

      {expanded && calls.length > 0 && (
        <div className="mt-2 space-y-1.5 rounded-2xl border border-zinc-500/15 bg-black/15 p-2.5">
          {calls.map((call, idx) => {
            const key = `${call.id}-${idx}`;
            const isPwsh = call.toolName === "run_readonly_pwsh";
            const pwshArgs = isPwsh ? parsePwshArgs(call.argsJson) : null;
            const scriptOpen = Boolean(openScripts[key]);

            return (
              <div
                key={key}
                className="aegis-subtle-surface rounded-xl px-3 py-2 text-[11px]"
              >
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <div className="flex min-w-0 flex-wrap items-center gap-1.5">
                    {call.success ? (
                      <CheckCircle2 className="h-3 w-3 shrink-0 text-emerald-500" />
                    ) : (
                      <XCircle className="h-3 w-3 shrink-0 text-rose-500" />
                    )}
                    {isPwsh ? (
                      <>
                        <Terminal className="aegis-text-primary h-3 w-3 shrink-0" />
                        <span className="aegis-text-primary font-semibold">
                          {t.chat.pwshInspectLabel}
                        </span>
                        {pwshArgs?.reason && (
                          <span className="aegis-text-secondary max-w-[280px] truncate">
                            — {pwshArgs.reason}
                          </span>
                        )}
                        <span className="rounded border border-sky-500/30 bg-sky-500/15 px-1.5 py-0.2 text-[9px] font-bold text-sky-400">
                          {t.chat.pwshReadOnlyBadge}
                        </span>
                      </>
                    ) : (
                      <>
                        <code className="aegis-text-primary font-mono font-semibold">
                          {call.toolName}
                        </code>
                        <span className="rounded bg-zinc-500/15 px-1.5 py-0.2 text-[9px] font-bold">
                          {call.tier}
                        </span>
                      </>
                    )}
                  </div>

                  <div className="flex shrink-0 items-center gap-2">
                    <span className="aegis-text-muted font-mono text-[10px] tabular-nums">
                      {call.durationMs} ms
                    </span>
                    {isPwsh && pwshArgs && (
                      <button
                        type="button"
                        onClick={() =>
                          setOpenScripts((prev) => ({ ...prev, [key]: !prev[key] }))
                        }
                        className="aegis-text-secondary inline-flex items-center gap-0.5 text-[10px] font-semibold hover:opacity-80"
                      >
                        {scriptOpen ? (
                          <ChevronDown className="h-3 w-3" />
                        ) : (
                          <ChevronRight className="h-3 w-3" />
                        )}
                        <span>PS</span>
                      </button>
                    )}
                  </div>
                </div>

                {isPwsh && pwshArgs && scriptOpen && (
                  <div className="mt-2 overflow-hidden rounded-lg border border-white/10 bg-[#111318]">
                    <div className="flex items-center justify-between border-b border-white/10 px-2.5 py-1">
                      <span className="text-[9.5px] font-semibold text-zinc-400">
                        {t.chat.pwshScriptPreview}
                      </span>
                      <CopyScriptButton text={pwshArgs.script} />
                    </div>
                    <pre className="max-h-44 overflow-auto p-2.5 font-mono text-[10px] leading-relaxed text-emerald-300">
                      {pwshArgs.script}
                    </pre>
                  </div>
                )}

                {call.outputSummary && (
                  <p className="aegis-text-secondary mt-1 truncate text-[10.5px]">
                    {isPwsh && scriptOpen ? `${t.chat.pwshOutputLabel}: ` : ""}
                    {call.outputSummary}
                  </p>
                )}
              </div>
            );
          })}
        </div>
      )}
    </div>
  );
}
