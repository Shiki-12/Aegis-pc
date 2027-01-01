import { useRef, useState, type ChangeEvent } from "react";
import {
  ChevronDown,
  ChevronUp,
  Cloud,
  Download,
  LogOut,
  RefreshCw,
  ShieldCheck,
  Upload,
  User,
} from "lucide-react";
import { useI18n } from "../i18n/I18nContext";
import { GoogleLogoIcon } from "./GoogleLogoIcon";
import { aegisBridge } from "../services/aegisBridge";
import type { AccountStatus } from "../types/agent";

interface AccountSyncCardProps {
  account: AccountStatus;
  busy: boolean;
  onAccountChange: (next: AccountStatus) => void;
  onSignInGoogle: () => void;
  onSyncCloud: () => void;
  onSignOut: () => void;
  onExportProfile: () => void;
  onImportProfileContent: (json: string) => void;
}

export function AccountSyncCard({
  account,
  busy,
  onAccountChange,
  onSignInGoogle,
  onSyncCloud,
  onSignOut,
  onExportProfile,
  onImportProfileContent,
}: AccountSyncCardProps) {
  const { t } = useI18n();
  const [configOpen, setConfigOpen] = useState(false);
  const [clientId, setClientId] = useState("");
  const [clientSecret, setClientSecret] = useState("");
  const [notice, setNotice] = useState<string | null>(null);
  const fileRef = useRef<HTMLInputElement | null>(null);

  const handleSaveOAuth = async () => {
    setNotice(null);
    try {
      const next = await aegisBridge.saveGoogleOAuthConfig(clientId, clientSecret);
      onAccountChange(next);
      setNotice(t.account.configSaved);
      setClientSecret("");
    } catch (err) {
      setNotice(err instanceof Error ? err.message : String(err));
    }
  };

  const handleFileChange = (e: ChangeEvent<HTMLInputElement>) => {
    const file = e.target.files?.[0];
    if (!file) return;
    const reader = new FileReader();
    reader.onload = () => {
      if (typeof reader.result === "string") {
        onImportProfileContent(reader.result);
      }
    };
    reader.readAsText(file);
    e.target.value = "";
  };

  return (
    <section className="aegis-card space-y-3.5 rounded-[24px] p-5">
      <div className="flex flex-wrap items-start justify-between gap-3">
        <div className="flex items-center gap-3">
          {account.picture ? (
            <img
              src={account.picture}
              alt={account.name}
              className="h-11 w-11 shrink-0 rounded-2xl object-cover"
            />
          ) : (
            <div className="flex h-11 w-11 shrink-0 items-center justify-center rounded-2xl bg-[#141416] text-white">
              {account.signedIn ? <User className="h-5 w-5" /> : <Cloud className="h-5 w-5" />}
            </div>
          )}
          <div>
            <h3 className="aegis-text-primary text-sm font-semibold">{t.account.title}</h3>
            <p className="aegis-text-muted text-[11px]">{t.account.subtitle}</p>
          </div>
        </div>

        <span
          className={`rounded-full px-3 py-1 text-[11px] font-semibold ${
            account.signedIn
              ? "bg-emerald-500/15 text-emerald-600"
              : "aegis-subtle-surface aegis-text-secondary"
          }`}
        >
          {account.signedIn ? t.nav.synced : t.nav.localOnly}
        </span>
      </div>

      <div className="aegis-subtle-surface flex flex-wrap items-center justify-between gap-3 rounded-2xl px-4 py-3 text-xs">
        <div className="min-w-0">
          {account.signedIn ? (
            <>
              <p className="aegis-text-primary font-semibold">
                {t.account.connectedAs} {account.name}
              </p>
              <p className="aegis-text-muted text-[11px]">
                {account.email}
                {account.lastSyncedAt
                  ? ` • ${t.account.lastSynced} ${account.lastSyncedAt}`
                  : ""}
              </p>
            </>
          ) : (
            <p className="aegis-text-secondary">{t.account.localNote}</p>
          )}
        </div>

        <div className="flex flex-wrap items-center gap-2">
          {!account.signedIn ? (
            <button
              type="button"
              disabled={busy}
              onClick={onSignInGoogle}
              className="inline-flex items-center gap-1.5 rounded-full bg-[#141416] px-4 py-1.5 text-xs font-semibold text-white transition hover:bg-zinc-800 disabled:opacity-50"
            >
              <GoogleLogoIcon size={16} />
              {t.nav.signInGoogle}
            </button>
          ) : (
            <>
              <button
                type="button"
                disabled={busy}
                onClick={onSyncCloud}
                className="inline-flex items-center gap-1.5 rounded-full bg-[#141416] px-4 py-1.5 text-xs font-semibold text-white transition hover:bg-zinc-800 disabled:opacity-50"
              >
                <RefreshCw className={`h-3.5 w-3.5 ${busy ? "animate-spin" : ""}`} />
                {t.nav.syncNow}
              </button>
              <button
                type="button"
                disabled={busy}
                onClick={onSignOut}
                className="aegis-subtle-surface inline-flex items-center gap-1.5 rounded-full px-3.5 py-1.5 text-xs font-semibold text-rose-500 transition hover:bg-rose-500/12 disabled:opacity-50"
              >
                <LogOut className="h-3.5 w-3.5" />
                {t.nav.signOut}
              </button>
            </>
          )}
        </div>
      </div>

      {/* Offline Profile Export / Import */}
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div className="flex items-center gap-1.5 text-[11px] aegis-text-muted">
          <ShieldCheck className="h-3.5 w-3.5 text-emerald-500" />
          <span>{t.account.privacyNote}</span>
        </div>
        <div className="flex items-center gap-2">
          <input
            ref={fileRef}
            type="file"
            accept=".json,application/json"
            onChange={handleFileChange}
            className="hidden"
          />
          <button
            type="button"
            onClick={onExportProfile}
            className="aegis-subtle-surface aegis-text-primary inline-flex items-center gap-1.5 rounded-full px-3.5 py-1.5 text-[11px] font-semibold transition hover:opacity-85"
          >
            <Download className="h-3 w-3" />
            {t.nav.exportProfile}
          </button>
          <button
            type="button"
            onClick={() => fileRef.current?.click()}
            className="aegis-subtle-surface aegis-text-primary inline-flex items-center gap-1.5 rounded-full px-3.5 py-1.5 text-[11px] font-semibold transition hover:opacity-85"
          >
            <Upload className="h-3 w-3" />
            {t.nav.importProfile}
          </button>
        </div>
      </div>

      {/* Collapsible Advanced OAuth Config */}
      <div className="border-t border-zinc-500/12 pt-3">
        <button
          type="button"
          onClick={() => setConfigOpen((o) => !o)}
          className="aegis-subtle-surface aegis-text-primary flex w-full items-center justify-between rounded-2xl px-4 py-2 text-xs font-semibold"
        >
          <span>
            {t.account.oauthTitle}
            {account.configuredClientIdPreview ? ` (${account.configuredClientIdPreview})` : ""}
          </span>
          {configOpen ? <ChevronUp className="h-4 w-4" /> : <ChevronDown className="h-4 w-4" />}
        </button>

        {configOpen && (
          <div className="mt-2.5 space-y-2 rounded-2xl border border-zinc-500/15 bg-zinc-500/5 p-3">
            <p className="aegis-text-muted text-[11px]">{t.account.oauthHint}</p>
            <div className="grid grid-cols-1 gap-2 sm:grid-cols-2">
              <input
                type="text"
                value={clientId}
                onChange={(e) => setClientId(e.target.value)}
                placeholder={t.account.clientIdPlaceholder}
                className="aegis-subtle-surface aegis-text-primary rounded-xl px-3 py-2 font-mono text-xs outline-none"
              />
              <input
                type="password"
                value={clientSecret}
                onChange={(e) => setClientSecret(e.target.value)}
                placeholder={t.account.clientSecretPlaceholder}
                className="aegis-subtle-surface aegis-text-primary rounded-xl px-3 py-2 font-mono text-xs outline-none"
              />
            </div>
            <div className="flex justify-end">
              <button
                type="button"
                disabled={!clientId.trim()}
                onClick={() => void handleSaveOAuth()}
                className="rounded-full bg-[#141416] px-4 py-1.5 text-[11px] font-semibold text-white transition hover:bg-zinc-800 disabled:opacity-45"
              >
                {t.account.saveConfig}
              </button>
            </div>
          </div>
        )}
      </div>

      {notice && (
        <p className="aegis-text-secondary rounded-xl bg-zinc-500/10 px-3 py-2 text-[11px]">
          {notice}
        </p>
      )}
    </section>
  );
}
