import { useEffect, useState } from "react";
import {
  CheckCircle2,
  Eye,
  EyeOff,
  KeyRound,
  PlugZap,
  RefreshCw,
  Save,
  ShieldCheck,
  Sparkles,
  XCircle,
} from "lucide-react";
import { useI18n } from "../i18n/I18nContext";
import { agentBridge } from "../services/agentBridge";
import type { AiConnectionTestResult, AiProviderConfigView } from "../types/agent";

const PROVIDER_PRESETS = [
  {
    id: "xkiro",
    label: "Xkiro",
    baseUrl: "https://api.xkiro.com/v1/chat/completions",
    model: "qwen/qwen3.8-max:free",
  },
  {
    id: "openrouter",
    label: "OpenRouter",
    baseUrl: "https://openrouter.ai/api/v1/chat/completions",
    model: "qwen/qwen-2.5-72b-instruct:free",
  },
  {
    id: "groq",
    label: "Groq",
    baseUrl: "https://api.groq.com/openai/v1/chat/completions",
    model: "llama-3.3-70b-versatile",
  },
  {
    id: "openai",
    label: "OpenAI",
    baseUrl: "https://api.openai.com/v1/chat/completions",
    model: "gpt-4o-mini",
  },
];

export function AiProviderCard() {
  const { t } = useI18n();
  const [config, setConfig] = useState<AiProviderConfigView | null>(null);
  const [customEnabled, setCustomEnabled] = useState(false);
  const [baseUrl, setBaseUrl] = useState("https://api.xkiro.com/v1/chat/completions");
  const [model, setModel] = useState("qwen/qwen3.8-max:free");
  const [apiKeyInput, setApiKeyInput] = useState("");
  const [showKey, setShowKey] = useState(false);
  const [saving, setSaving] = useState(false);
  const [testing, setTesting] = useState(false);
  const [saveNote, setSaveNote] = useState<string | null>(null);
  const [testResult, setTestResult] = useState<AiConnectionTestResult | null>(null);
  const [fetchedModels, setFetchedModels] = useState<string[]>([]);
  const [fetchingModels, setFetchingModels] = useState(false);

  useEffect(() => {
    void agentBridge
      .getAiProviderConfig()
      .then((cfg) => {
        setConfig(cfg);
        setCustomEnabled(cfg.mode === "custom");
        setBaseUrl(cfg.storedBaseUrl || (cfg.mode === "custom" ? cfg.baseUrl : "https://api.openai.com/v1"));
        setModel(cfg.storedModel || (cfg.mode === "custom" ? cfg.model : "gpt-4o-mini"));
      })
      .catch(() => {});
  }, []);

  const persistMode = async (nextCustom: boolean) => {
    setCustomEnabled(nextCustom);
    setSaving(true);
    setSaveNote(null);
    try {
      const next = await agentBridge.saveAiProviderConfig(
        nextCustom ? "custom" : "managed",
        baseUrl,
        apiKeyInput.trim() ? apiKeyInput.trim() : null,
        model,
      );
      setConfig(next);
      if (nextCustom) setApiKeyInput("");
      setSaveNote(t.aiProvider.savedOk);
    } catch (err) {
      setSaveNote(err instanceof Error ? err.message : String(err));
    } finally {
      setSaving(false);
    }
  };

  const handleTest = async () => {
    setTesting(true);
    setTestResult(null);
    try {
      const res = await agentBridge.testAiConnection();
      setTestResult(res);
    } catch (err) {
      setTestResult({
        ok: false,
        latencyMs: 0,
        modelUsed: model,
        message: err instanceof Error ? err.message : String(err),
      });
    } finally {
      setTesting(false);
    }
  };

  const handleFetchModels = async () => {
    setFetchingModels(true);
    setSaveNote(null);
    try {
      const res = await agentBridge.fetchCustomAiModels(
        baseUrl,
        apiKeyInput.trim() ? apiKeyInput.trim() : null,
      );
      setFetchedModels(res.models);
      setSaveNote(res.ok ? t.aiProvider.modelsFetched : res.message || t.aiProvider.modelsFetchFailed);
    } catch (err) {
      setSaveNote(err instanceof Error ? err.message : t.aiProvider.modelsFetchFailed);
    } finally {
      setFetchingModels(false);
    }
  };

  const sourceBadge =
    config?.source === "aegis_cloud"
      ? t.aiProvider.managedActiveSub
      : config?.source === "env_direct"
        ? t.aiProvider.sourceEnv
        : config?.source === "user_config"
          ? `${t.aiProvider.sourceUser}${config?.model ? ` · ${config.model}` : ""}`
          : t.aiProvider.sourceNone;

  return (
    <section className="aegis-card space-y-4 rounded-[24px] p-5">
      <div className="flex flex-wrap items-start justify-between gap-3">
        <div className="flex items-center gap-2.5">
          <div className="flex h-9 w-9 shrink-0 items-center justify-center rounded-2xl bg-[#141416] text-white">
            <Sparkles className="h-4 w-4" />
          </div>
          <div>
            <h3 className="aegis-text-primary text-sm font-semibold">{t.aiProvider.title}</h3>
            <p className="aegis-text-muted text-[11px]">
              {!customEnabled ? t.aiProvider.managedActiveSub : t.aiProvider.subtitle}
            </p>
          </div>
        </div>
        <div className="flex items-center gap-2">
          <span
            className={`rounded-full px-2.5 py-1 text-[10px] font-bold ${
              config?.hasApiKey
                ? "bg-emerald-500/15 text-emerald-500"
                : "bg-amber-500/15 text-amber-500"
            }`}
          >
            {sourceBadge}
          </span>
          <button
            type="button"
            disabled={testing}
            onClick={() => void handleTest()}
            className="aegis-subtle-surface aegis-text-primary inline-flex items-center gap-1.5 rounded-full px-3 py-1 text-[11px] font-semibold transition hover:opacity-85 disabled:opacity-50"
          >
            {testing ? (
              <RefreshCw className="h-3 w-3 animate-spin" />
            ) : (
              <PlugZap className="h-3 w-3" />
            )}
            {t.aiProvider.testBtn}
          </button>
        </div>
      </div>

      {/* Optional BYOK Toggle */}
      <div className="aegis-subtle-surface flex items-center justify-between gap-3 rounded-2xl px-4 py-2.5">
        <div>
          <p className="aegis-text-primary text-xs font-semibold">{t.aiProvider.byokToggleTitle}</p>
          <p className="aegis-text-muted text-[11px]">{t.aiProvider.byokToggleSub}</p>
        </div>
        <button
          type="button"
          disabled={saving}
          onClick={() => void persistMode(!customEnabled)}
          className={`shrink-0 rounded-full px-3.5 py-1 text-[11px] font-semibold transition ${
            customEnabled
              ? "bg-[#141416] text-white"
              : "aegis-subtle-surface aegis-text-secondary"
          }`}
        >
          {customEnabled ? t.settings.onLabel : t.settings.offLabel}
        </button>
      </div>

      {customEnabled && (
        <div className="space-y-3 border-t border-zinc-500/12 pt-3">
          <div className="flex flex-wrap items-center gap-1.5">
            <span className="aegis-text-muted mr-1 text-[10px] font-semibold uppercase tracking-wider">
              {t.aiProvider.presetsLabel}:
            </span>
            {PROVIDER_PRESETS.map((p) => (
              <button
                key={p.id}
                type="button"
                onClick={() => {
                  setBaseUrl(p.baseUrl);
                  setModel(p.model);
                  setSaveNote(null);
                }}
                className={`rounded-full px-2.5 py-1 text-[11px] font-semibold transition ${
                  baseUrl === p.baseUrl
                    ? "bg-[#141416] text-white"
                    : "aegis-subtle-surface aegis-text-secondary hover:opacity-85"
                }`}
              >
                {p.label}
              </button>
            ))}
          </div>

          <div className="grid gap-3 sm:grid-cols-2">
            <label className="space-y-1 sm:col-span-2">
              <span className="aegis-text-secondary text-[11px] font-semibold">
                {t.aiProvider.baseUrlLabel}
              </span>
              <input
                type="text"
                value={baseUrl}
                onChange={(e) => setBaseUrl(e.target.value)}
                placeholder="https://api.xkiro.com/v1/chat/completions"
                className="aegis-subtle-surface aegis-text-primary w-full rounded-xl px-3 py-2 font-mono text-xs outline-none focus:ring-2 focus:ring-zinc-500/30"
              />
            </label>

            <label className="space-y-1">
              <span className="aegis-text-secondary flex items-center justify-between gap-2 text-[11px] font-semibold">
                <span>{t.aiProvider.modelLabel}</span>
                <button
                  type="button"
                  disabled={fetchingModels}
                  onClick={() => void handleFetchModels()}
                  className="aegis-subtle-surface aegis-text-secondary rounded-full px-2 py-0.5 text-[10px] font-semibold transition hover:opacity-85 disabled:opacity-50"
                >
                  {fetchingModels ? t.aiProvider.fetchingModels : t.aiProvider.fetchModelsBtn}
                </button>
              </span>
              <input
                type="text"
                list="aegis-byok-models"
                value={model}
                onChange={(e) => setModel(e.target.value)}
                placeholder="gpt-4o-mini"
                className="aegis-subtle-surface aegis-text-primary w-full rounded-xl px-3 py-2 font-mono text-xs outline-none focus:ring-2 focus:ring-zinc-500/30"
              />
              {fetchedModels.length > 0 && (
                <datalist id="aegis-byok-models">
                  {fetchedModels.map((id) => (
                    <option key={id} value={id} />
                  ))}
                </datalist>
              )}
            </label>

            <label className="space-y-1">
              <span className="aegis-text-secondary flex items-center gap-1.5 text-[11px] font-semibold">
                <KeyRound className="h-3 w-3" />
                {t.aiProvider.apiKeyLabel}
                {config?.apiKeyMasked && config.source === "user_config" && (
                  <span className="aegis-text-muted font-mono text-[10px]">
                    ({config.apiKeyMasked})
                  </span>
                )}
              </span>
              <div className="relative">
                <input
                  type={showKey ? "text" : "password"}
                  value={apiKeyInput}
                  onChange={(e) => setApiKeyInput(e.target.value)}
                  placeholder={
                    config?.source === "user_config" && config?.hasApiKey
                      ? t.aiProvider.apiKeyKeepPlaceholder
                      : t.aiProvider.apiKeyPlaceholder
                  }
                  className="aegis-subtle-surface aegis-text-primary w-full rounded-xl py-2 pl-3 pr-9 font-mono text-xs outline-none focus:ring-2 focus:ring-zinc-500/30"
                />
                <button
                  type="button"
                  onClick={() => setShowKey((s) => !s)}
                  className="aegis-text-muted absolute right-2 top-1/2 -translate-y-1/2 rounded-md p-1 hover:opacity-80"
                  aria-label={t.aiProvider.toggleKeyVisibility}
                >
                  {showKey ? <EyeOff className="h-3.5 w-3.5" /> : <Eye className="h-3.5 w-3.5" />}
                </button>
              </div>
            </label>
          </div>

          <div className="flex flex-wrap items-center justify-between gap-2 pt-1">
            <p className="aegis-text-muted flex items-center gap-1.5 text-[11px]">
              <ShieldCheck className="h-3.5 w-3.5 shrink-0 text-emerald-600" />
              <span>{t.aiProvider.privacyNote}</span>
            </p>
            <button
              type="button"
              disabled={saving}
              onClick={() => void persistMode(true)}
              className="inline-flex items-center gap-1.5 rounded-full bg-[#141416] px-4 py-1.5 text-xs font-semibold text-white transition hover:bg-zinc-800 disabled:opacity-50"
            >
              <Save className="h-3.5 w-3.5" />
              {t.aiProvider.saveBtn}
            </button>
          </div>
        </div>
      )}

      {saveNote && <p className="aegis-text-secondary text-[11px] font-medium">{saveNote}</p>}

      {testResult && (
        <div
          className={`flex items-start gap-2 rounded-2xl border px-3.5 py-2.5 text-xs ${
            testResult.ok
              ? "border-emerald-500/30 bg-emerald-500/10 text-emerald-500"
              : "border-rose-500/30 bg-rose-500/10 text-rose-500"
          }`}
        >
          {testResult.ok ? (
            <CheckCircle2 className="mt-0.5 h-4 w-4 shrink-0" />
          ) : (
            <XCircle className="mt-0.5 h-4 w-4 shrink-0" />
          )}
          <div className="min-w-0 flex-1">
            <p className="font-semibold">
              {testResult.ok
                ? `${testResult.latencyMs} ms • ${testResult.modelUsed}`
                : t.aiProvider.testFailed}
            </p>
            <p className="mt-0.5 break-words text-[11px] opacity-90">{testResult.message}</p>
          </div>
        </div>
      )}
    </section>
  );
}
