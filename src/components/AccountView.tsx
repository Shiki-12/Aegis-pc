import { useEffect, useRef, useState, type ChangeEvent, type FormEvent } from "react";
import {
  ArrowLeft,
  CheckCircle2,
  ChevronDown,
  ChevronUp,
  Cloud,
  Download,
  Eye,
  EyeOff,
  Laptop,
  Loader2,
  LogOut,
  Mail,
  RefreshCw,
  Server,
  ShieldCheck,
  Sparkles,
  Trash2,
  Upload,
  UserCircle,
} from "lucide-react";
import { formatMessage } from "../i18n/format";
import { useI18n } from "../i18n/I18nContext";
import { AegisLogo } from "./AegisLogo";
import { GoogleLogoIcon } from "./GoogleLogoIcon";
import { OtpCodeInput } from "./OtpCodeInput";
import { aegisBridge } from "../services/aegisBridge";
import { agentBridge } from "../services/agentBridge";
import { supportsCredentialStorage } from "../services/platform";
import type {
  AccountStatus,
  AiProviderConfigView,
  CloudDeviceInfo,
  CloudQuotaInfo,
  PlatformInfo,
} from "../types/agent";

interface AccountViewProps {
  account: AccountStatus;
  platform: PlatformInfo;
  busy: boolean;
  guestQuota: CloudQuotaInfo | null;
  onAccountChange: (next: AccountStatus) => void;
  onQuotaRefresh: () => void;
  onSignInGoogle: () => void;
  onCancelAccountAction: () => void;
  onSyncCloud: () => void;
  onSignOut: () => void;
  onExportProfile: () => void;
  onImportProfileContent: (json: string) => void;
  onToggleAutoSync: (enabled: boolean) => void;
  onOpenAiSettings: () => void;
}

type AuthScreen = "signin" | "register" | "verify_otp" | "forgot_email" | "forgot_confirm";

export function AccountView({
  account,
  platform,
  busy,
  guestQuota,
  onAccountChange,
  onQuotaRefresh,
  onSignInGoogle,
  onCancelAccountAction,
  onSyncCloud,
  onSignOut,
  onExportProfile,
  onImportProfileContent,
  onToggleAutoSync,
  onOpenAiSettings,
}: AccountViewProps) {
  const { t } = useI18n();
  const credentialStorageSupported = supportsCredentialStorage(platform.capabilities, account);
  const credentialMessage =
    account.credentialStorageMessage ||
    platform.capabilities.credentialStorageMessage ||
    t.platform.credentialUnavailableBody;
  const [aiCfg, setAiCfg] = useState<AiProviderConfigView | null>(null);
  const [devices, setDevices] = useState<CloudDeviceInfo[]>([]);
  const [endpointOpen, setEndpointOpen] = useState(false);
  const [cloudUrlInput, setCloudUrlInput] = useState(account.cloudUrl || "");
  const [serverNote, setServerNote] = useState<string | null>(null);
  const [savingUrl, setSavingUrl] = useState(false);
  const fileRef = useRef<HTMLInputElement | null>(null);

  // Email + Password + OTP auth states
  const [screen, setScreen] = useState<AuthScreen>("signin");
  const [nameInput, setNameInput] = useState("");
  const [emailInput, setEmailInput] = useState("");
  const [passwordInput, setPasswordInput] = useState("");
  const [newPasswordInput, setNewPasswordInput] = useState("");
  const [showPassword, setShowPassword] = useState(false);
  const [otpCode, setOtpCode] = useState("");
  const [otpEmail, setOtpEmail] = useState("");
  const [cooldownSecs, setCooldownSecs] = useState(0);
  const [authBusy, setAuthBusy] = useState(false);
  const [authError, setAuthError] = useState<string | null>(null);
  const [authSuccess, setAuthSuccess] = useState<string | null>(null);
  const [deleteConfirmOpen, setDeleteConfirmOpen] = useState(false);
  const [deletingAccount, setDeletingAccount] = useState(false);

  useEffect(() => {
    setCloudUrlInput(account.cloudUrl || "");
  }, [account.cloudUrl]);

  useEffect(() => {
    void agentBridge
      .getAiProviderConfig()
      .then(setAiCfg)
      .catch(() => {});
  }, []);

  useEffect(() => {
    if (!account.signedIn || account.provider !== "aegis_cloud") {
      setDevices([]);
      return;
    }
    void aegisBridge
      .getCloudDevices()
      .then(setDevices)
      .catch(() => setDevices([]));
  }, [account.signedIn, account.provider, account.lastSyncedAt]);

  useEffect(() => {
    if (cooldownSecs <= 0) return;
    const timer = window.setInterval(() => {
      setCooldownSecs((prev) => (prev > 0 ? prev - 1 : 0));
    }, 1000);
    return () => window.clearInterval(timer);
  }, [cooldownSecs]);

  const handleSaveCloudUrl = async () => {
    setSavingUrl(true);
    setServerNote(null);
    try {
      const next = await aegisBridge.saveCloudServerUrl(cloudUrlInput);
      onAccountChange(next);
      onQuotaRefresh();
      setServerNote(t.account.serverSaved);
    } catch (err) {
      setServerNote(err instanceof Error ? err.message : String(err));
    } finally {
      setSavingUrl(false);
    }
  };

  const handleRemoveDevice = async (deviceId: string) => {
    try {
      const ok = await aegisBridge.removeCloudDevice(deviceId);
      if (ok) {
        setDevices((prev) => prev.filter((d) => d.id !== deviceId));
      }
    } catch {
      // Quietly ignore
    }
  };

  const handleConfirmDeleteAccount = async () => {
    setDeletingAccount(true);
    setAuthError(null);
    try {
      const next = await aegisBridge.deleteCloudAccount();
      setDeleteConfirmOpen(false);
      onAccountChange(next);
      onQuotaRefresh();
      setAuthSuccess(t.account.accountDeletedNote);
    } catch (err) {
      setAuthError(cleanErrMsg(err));
    } finally {
      setDeletingAccount(false);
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

  const cleanErrMsg = (err: unknown): string => {
    const raw = err instanceof Error ? err.message : String(err);
    const colonIdx = raw.indexOf(": ");
    if (colonIdx > 0 && raw.slice(0, colonIdx).match(/^[A-Z0-9_]+$/)) {
      return raw.slice(colonIdx + 2);
    }
    return raw;
  };

  const handleEmailSignIn = async (e: FormEvent) => {
    e.preventDefault();
    setAuthError(null);
    setAuthSuccess(null);
    setAuthBusy(true);
    try {
      const next = await aegisBridge.signInWithEmail(emailInput.trim(), passwordInput);
      onAccountChange(next);
      onQuotaRefresh();
      setPasswordInput("");
    } catch (err) {
      const raw = err instanceof Error ? err.message : String(err);
      if (raw.startsWith("EMAIL_NOT_VERIFIED|")) {
        const parts = raw.split("|");
        const wait = Number(parts[1]) || 60;
        setOtpEmail(emailInput.trim().toLowerCase());
        setOtpCode("");
        setCooldownSecs(wait);
        setScreen("verify_otp");
        setAuthError(parts.slice(2).join("|") || null);
      } else {
        setAuthError(cleanErrMsg(err));
      }
    } finally {
      setAuthBusy(false);
    }
  };

  const handleRegister = async (e: FormEvent) => {
    e.preventDefault();
    setAuthError(null);
    setAuthSuccess(null);
    setAuthBusy(true);
    try {
      const res = await aegisBridge.registerWithEmail(
        nameInput.trim(),
        emailInput.trim(),
        passwordInput,
      );
      setOtpEmail(res.email || emailInput.trim().toLowerCase());
      setOtpCode("");
      setCooldownSecs(res.cooldownSecs ?? 60);
      setScreen("verify_otp");
    } catch (err) {
      setAuthError(cleanErrMsg(err));
    } finally {
      setAuthBusy(false);
    }
  };

  const handleVerifyOtp = async (e: FormEvent) => {
    e.preventDefault();
    if (otpCode.length !== 6) return;
    setAuthError(null);
    setAuthBusy(true);
    try {
      const next = await aegisBridge.verifyEmailOtp(otpEmail, otpCode);
      onAccountChange(next);
      onQuotaRefresh();
      setOtpCode("");
      setPasswordInput("");
      setScreen("signin");
    } catch (err) {
      setAuthError(cleanErrMsg(err));
    } finally {
      setAuthBusy(false);
    }
  };

  const handleResendOtp = async (purpose: "verify_email" | "reset_password") => {
    if (cooldownSecs > 0 || !otpEmail) return;
    setAuthError(null);
    setAuthBusy(true);
    try {
      const res = await aegisBridge.resendEmailOtp(otpEmail, purpose);
      setCooldownSecs(res.cooldownSecs ?? 60);
    } catch (err) {
      setAuthError(cleanErrMsg(err));
    } finally {
      setAuthBusy(false);
    }
  };

  const handleForgotEmail = async (e: FormEvent) => {
    e.preventDefault();
    setAuthError(null);
    setAuthSuccess(null);
    setAuthBusy(true);
    try {
      const res = await aegisBridge.requestPasswordReset(emailInput.trim());
      setOtpEmail(res.email || emailInput.trim().toLowerCase());
      setOtpCode("");
      setNewPasswordInput("");
      setCooldownSecs(res.cooldownSecs ?? 60);
      setScreen("forgot_confirm");
    } catch (err) {
      setAuthError(cleanErrMsg(err));
    } finally {
      setAuthBusy(false);
    }
  };

  const handleResetConfirm = async (e: FormEvent) => {
    e.preventDefault();
    if (otpCode.length !== 6) return;
    setAuthError(null);
    setAuthBusy(true);
    try {
      await aegisBridge.confirmPasswordReset(otpEmail, otpCode, newPasswordInput);
      setOtpCode("");
      setNewPasswordInput("");
      setScreen("signin");
      setAuthSuccess(t.account.resetSuccessNote);
    } catch (err) {
      setAuthError(cleanErrMsg(err));
    } finally {
      setAuthBusy(false);
    }
  };

  const quota = account.signedIn ? account.quota : guestQuota;
  const quotaPct =
    quota && quota.dailyLimit > 0
      ? Math.min(100, Math.round((quota.usedToday / quota.dailyLimit) * 100))
      : 0;

  const isManaged = aiCfg?.mode !== "custom";
  const aiModeLabel = isManaged ? t.account.managedAiLabel : t.account.customAiLabel;

  const providerLabel =
    account.authProvider === "both"
      ? t.account.providerBoth
      : account.authProvider === "email"
        ? t.account.providerEmail
        : t.account.providerGoogle;

  const guestRemaining = guestQuota?.remainingToday ?? 5;
  const guestDaily = guestQuota?.dailyLimit ?? 5;

  return (
    <div className="mx-auto flex max-w-3xl flex-col gap-5 pb-6">
      <div>
        <h2 className="aegis-glass-heading text-lg font-semibold tracking-tight">
          {t.account.pageTitle}
        </h2>
        <p className="aegis-glass-label text-xs">{t.account.subtitle}</p>
      </div>

      {/* 1. Profile OR Dual Auth Card (Google OAuth + Email/Password/OTP) */}
      {account.signedIn ? (
        <section className="aegis-card space-y-4 rounded-[24px] p-5">
          <div className="flex flex-wrap items-center justify-between gap-4">
            <div className="flex min-w-0 items-center gap-3.5">
              {account.picture ? (
                <img
                  src={account.picture}
                  alt={account.name}
                  className="h-14 w-14 shrink-0 rounded-2xl object-cover"
                />
              ) : (
                <div className="flex h-14 w-14 shrink-0 items-center justify-center rounded-2xl bg-[#141416] text-white">
                  <UserCircle className="h-7 w-7" />
                </div>
              )}
              <div className="min-w-0">
                <div className="flex flex-wrap items-center gap-2">
                  <h3 className="aegis-text-primary truncate text-base font-bold">
                    {account.name}
                  </h3>
                  <span className="inline-flex items-center gap-1 rounded-full bg-emerald-500/15 px-2.5 py-0.5 text-[10px] font-bold text-emerald-500">
                    <ShieldCheck className="h-3 w-3" />
                    {t.account.verifiedBadge}
                  </span>
                  <span className="aegis-subtle-surface aegis-text-secondary rounded-full px-2 py-0.5 text-[10px] font-semibold">
                    {providerLabel}
                  </span>
                </div>
                <p className="aegis-text-muted mt-0.5 truncate text-xs">{account.email}</p>
              </div>
            </div>

            <button
              type="button"
              disabled={busy || deletingAccount}
              onClick={onSignOut}
              className="aegis-subtle-surface aegis-text-primary inline-flex items-center gap-1.5 rounded-full px-4 py-2 text-xs font-semibold transition hover:opacity-85 disabled:opacity-50"
            >
              <LogOut className="h-3.5 w-3.5" />
              {t.nav.signOut}
            </button>
          </div>

          {account.provider === "aegis_cloud" && (
            <div className="border-t border-zinc-500/12 pt-3">
              {authError && (
                <div className="mb-2.5 rounded-xl border border-rose-500/30 bg-rose-500/12 px-3 py-1.5 text-xs font-medium text-rose-500">
                  {authError}
                </div>
              )}
              {!deleteConfirmOpen ? (
                <div className="flex justify-end">
                  <button
                    type="button"
                    disabled={busy}
                    onClick={() => {
                      setAuthError(null);
                      setDeleteConfirmOpen(true);
                    }}
                    className="inline-flex items-center gap-1.5 rounded-full px-3 py-1 text-[11px] font-semibold text-rose-500 transition hover:bg-rose-500/12 disabled:opacity-50"
                  >
                    <Trash2 className="h-3 w-3" />
                    {t.account.deleteAccountBtn}
                  </button>
                </div>
              ) : (
                <div className="space-y-2.5 rounded-2xl border border-rose-500/30 bg-rose-500/10 p-3.5">
                  <p className="text-xs font-bold text-rose-500">
                    {t.account.deleteAccountConfirmTitle}
                  </p>
                  <p className="aegis-text-secondary text-[11px] leading-relaxed">
                    {t.account.deleteAccountConfirmBody}
                  </p>
                  <div className="flex flex-wrap items-center justify-end gap-2">
                    <button
                      type="button"
                      disabled={deletingAccount}
                      onClick={() => setDeleteConfirmOpen(false)}
                      className="aegis-subtle-surface aegis-text-primary rounded-full px-3.5 py-1.5 text-xs font-semibold transition hover:opacity-85"
                    >
                      {t.common.cancel}
                    </button>
                    <button
                      type="button"
                      disabled={deletingAccount}
                      onClick={() => void handleConfirmDeleteAccount()}
                      className="inline-flex items-center gap-1.5 rounded-full bg-rose-600 px-3.5 py-1.5 text-xs font-semibold text-white transition hover:bg-rose-500 disabled:opacity-50"
                    >
                      {deletingAccount && <Loader2 className="h-3 w-3 animate-spin" />}
                      {t.account.deleteAccountConfirmBtn}
                    </button>
                  </div>
                </div>
              )}
            </div>
          )}
        </section>
      ) : (
        <section className="aegis-card space-y-4 rounded-[24px] p-5">
          {/* Guest Quota Info Banner */}
          <div className="aegis-subtle-surface flex flex-wrap items-center gap-3 rounded-2xl border border-amber-500/25 bg-amber-500/8 px-4 py-2.5">
            <AegisLogo size={28} />
            <p className="aegis-text-secondary min-w-0 flex-1 text-[11.5px] leading-snug">
              <strong className="aegis-text-primary">{t.account.guestBannerPrefix}</strong>{" "}
              <span className="font-mono font-bold text-amber-500">
                {guestRemaining} / {guestDaily}
              </span>{" "}
              {t.account.guestBannerMid} <strong className="aegis-text-primary">45</strong>{" "}
              {t.account.guestBannerSuffix}
            </p>
          </div>

          {authSuccess && (
            <div className="flex items-center gap-2 rounded-xl border border-emerald-500/30 bg-emerald-500/12 px-3.5 py-2 text-xs font-medium text-emerald-500">
              <CheckCircle2 className="h-4 w-4 shrink-0" />
              <span>{authSuccess}</span>
            </div>
          )}

          {authError && (
            <div className="rounded-xl border border-rose-500/30 bg-rose-500/12 px-3.5 py-2 text-xs font-medium text-rose-500">
              {authError}
            </div>
          )}

          {!credentialStorageSupported && (
            <div className="rounded-2xl border border-amber-500/35 bg-amber-500/10 px-4 py-3 text-xs">
              <p className="aegis-text-primary font-bold">{t.platform.credentialUnavailableTitle}</p>
              <p className="aegis-text-secondary mt-1 text-[11.5px] leading-relaxed">
                {credentialMessage}
              </p>
              <p className="aegis-text-muted mt-1 text-[11px] leading-relaxed">
                {t.account.localNote}
              </p>
            </div>
          )}

          {credentialStorageSupported && screen === "verify_otp" && (
            <form onSubmit={(e) => void handleVerifyOtp(e)} className="space-y-4">
              <div className="flex items-center justify-between">
                <button
                  type="button"
                  onClick={() => {
                    setScreen("signin");
                    setAuthError(null);
                  }}
                  className="aegis-text-secondary inline-flex items-center gap-1 text-xs font-semibold hover:opacity-80"
                >
                  <ArrowLeft className="h-3.5 w-3.5" />
                  {t.common.back}
                </button>
                <span className="aegis-text-primary inline-flex items-center gap-1.5 text-xs font-bold">
                  <Mail className="h-3.5 w-3.5" />
                  {t.account.verifyTitle}
                </span>
              </div>

              <p className="aegis-text-secondary text-center text-xs leading-relaxed">
                {t.account.verifyIntroPrefix}{" "}
                <strong className="aegis-text-primary">{otpEmail}</strong>.{" "}
                {t.account.verifyIntroSuffix}
              </p>

              <OtpCodeInput value={otpCode} onChange={setOtpCode} disabled={authBusy} />

              <button
                type="submit"
                disabled={authBusy || otpCode.length !== 6}
                className="flex w-full items-center justify-center gap-2 rounded-full bg-[#141416] px-4 py-2.5 text-xs font-semibold text-white transition hover:bg-zinc-800 disabled:opacity-45"
              >
                {authBusy && <Loader2 className="h-3.5 w-3.5 animate-spin" />}
                {t.account.verifyUnlockBtn}
              </button>

              <div className="text-center">
                <button
                  type="button"
                  disabled={authBusy || cooldownSecs > 0}
                  onClick={() => void handleResendOtp("verify_email")}
                  className="aegis-text-secondary text-xs font-semibold transition hover:opacity-80 disabled:opacity-50"
                >
                  {cooldownSecs > 0
                    ? `${t.account.resendInPrefix} ${cooldownSecs}s`
                    : t.account.resendCodeBtn}
                </button>
              </div>
            </form>
          )}

          {/* Forgot Password — Step 1: Enter Email */}
          {credentialStorageSupported && screen === "forgot_email" && (
            <form onSubmit={(e) => void handleForgotEmail(e)} className="space-y-3.5">
              <div className="flex items-center justify-between">
                <button
                  type="button"
                  onClick={() => {
                    setScreen("signin");
                    setAuthError(null);
                  }}
                  className="aegis-text-secondary inline-flex items-center gap-1 text-xs font-semibold hover:opacity-80"
                >
                  <ArrowLeft className="h-3.5 w-3.5" />
                  {t.common.back}
                </button>
                <span className="aegis-text-primary text-xs font-bold">{t.account.forgotTitle}</span>
              </div>

              <p className="aegis-text-muted text-xs">{t.account.forgotIntro}</p>

              <input
                type="email"
                required
                value={emailInput}
                onChange={(e) => setEmailInput(e.target.value)}
                placeholder={t.account.emailPlaceholder}
                className="aegis-subtle-surface aegis-text-primary w-full rounded-xl px-3.5 py-2.5 text-xs outline-none focus:ring-2 focus:ring-zinc-500/30"
              />

              <button
                type="submit"
                disabled={authBusy || !emailInput.trim()}
                className="flex w-full items-center justify-center gap-2 rounded-full bg-[#141416] px-4 py-2.5 text-xs font-semibold text-white transition hover:bg-zinc-800 disabled:opacity-45"
              >
                {authBusy && <Loader2 className="h-3.5 w-3.5 animate-spin" />}
                {t.account.sendResetCodeBtn}
              </button>
            </form>
          )}

          {/* Forgot Password — Step 2: 6-digit OTP + New Password */}
          {credentialStorageSupported && screen === "forgot_confirm" && (
            <form onSubmit={(e) => void handleResetConfirm(e)} className="space-y-3.5">
              <div className="flex items-center justify-between">
                <button
                  type="button"
                  onClick={() => {
                    setScreen("signin");
                    setAuthError(null);
                  }}
                  className="aegis-text-secondary inline-flex items-center gap-1 text-xs font-semibold hover:opacity-80"
                >
                  <ArrowLeft className="h-3.5 w-3.5" />
                  {t.common.back}
                </button>
                <span className="aegis-text-primary text-xs font-bold">{t.account.forgotTitle}</span>
              </div>

              <p className="aegis-text-secondary text-center text-xs">
                {t.account.resetConfirmIntroPrefix}{" "}
                <strong className="aegis-text-primary">{otpEmail}</strong>.
              </p>

              <OtpCodeInput value={otpCode} onChange={setOtpCode} disabled={authBusy} />

              <div className="relative">
                <input
                  type={showPassword ? "text" : "password"}
                  required
                  minLength={8}
                  value={newPasswordInput}
                  onChange={(e) => setNewPasswordInput(e.target.value)}
                  placeholder={t.account.newPasswordLabel}
                  className="aegis-subtle-surface aegis-text-primary w-full rounded-xl px-3.5 py-2.5 pr-10 text-xs outline-none focus:ring-2 focus:ring-zinc-500/30"
                />
                <button
                  type="button"
                  onClick={() => setShowPassword((v) => !v)}
                  className="aegis-text-muted absolute top-1/2 right-3 -translate-y-1/2"
                >
                  {showPassword ? <EyeOff className="h-3.5 w-3.5" /> : <Eye className="h-3.5 w-3.5" />}
                </button>
              </div>

              <button
                type="submit"
                disabled={authBusy || otpCode.length !== 6 || newPasswordInput.length < 8}
                className="flex w-full items-center justify-center gap-2 rounded-full bg-[#141416] px-4 py-2.5 text-xs font-semibold text-white transition hover:bg-zinc-800 disabled:opacity-45"
              >
                {authBusy && <Loader2 className="h-3.5 w-3.5 animate-spin" />}
                {t.account.resetPasswordBtn}
              </button>

              <div className="text-center">
                <button
                  type="button"
                  disabled={authBusy || cooldownSecs > 0}
                  onClick={() => void handleResendOtp("reset_password")}
                  className="aegis-text-secondary text-xs font-semibold transition hover:opacity-80 disabled:opacity-50"
                >
                  {cooldownSecs > 0
                    ? `${t.account.resendInPrefix} ${cooldownSecs}s`
                    : t.account.resendCodeBtn}
                </button>
              </div>
            </form>
          )}

          {/* Default Dual Auth Screen (Google OAuth + Sign In / Create Account Tabs) */}
          {credentialStorageSupported && (screen === "signin" || screen === "register") && (
            <>
              <div className="flex items-center gap-2">
                <button
                  type="button"
                  disabled={busy || authBusy || !credentialStorageSupported}
                  onClick={onSignInGoogle}
                  className="flex flex-1 items-center justify-center gap-2 rounded-full bg-[#141416] px-4 py-2.5 text-xs font-semibold text-white transition hover:bg-zinc-800 disabled:opacity-50"
                >
                  {busy ? (
                    <Loader2 className="h-3.5 w-3.5 animate-spin" />
                  ) : (
                    <GoogleLogoIcon size={18} />
                  )}
                  {t.account.continueGoogle}
                </button>
                {busy && (
                  <button
                    type="button"
                    onClick={onCancelAccountAction}
                    className="shrink-0 rounded-full border border-rose-500/30 bg-rose-500/12 px-4 py-2.5 text-xs font-semibold text-rose-500 transition hover:bg-rose-500/20"
                  >
                    {t.account.cancelSync}
                  </button>
                )}
              </div>

              <div className="flex items-center gap-3">
                <span className="h-px flex-1 bg-zinc-500/20" />
                <span className="aegis-text-muted text-[10.5px] font-medium">
                  {t.account.orContinueEmail}
                </span>
                <span className="h-px flex-1 bg-zinc-500/20" />
              </div>

              {/* Segmented Toggle */}
              <div className="aegis-subtle-surface grid grid-cols-2 gap-1 rounded-full p-1">
                <button
                  type="button"
                  onClick={() => {
                    setScreen("signin");
                    setAuthError(null);
                    setAuthSuccess(null);
                  }}
                  className={`rounded-full py-1.5 text-xs font-semibold transition ${
                    screen === "signin"
                      ? "bg-[#141416] text-white"
                      : "aegis-text-secondary hover:opacity-85"
                  }`}
                >
                  {t.account.tabSignIn}
                </button>
                <button
                  type="button"
                  onClick={() => {
                    setScreen("register");
                    setAuthError(null);
                    setAuthSuccess(null);
                  }}
                  className={`rounded-full py-1.5 text-xs font-semibold transition ${
                    screen === "register"
                      ? "bg-[#141416] text-white"
                      : "aegis-text-secondary hover:opacity-85"
                  }`}
                >
                  {t.account.tabCreateAccount}
                </button>
              </div>

              {screen === "signin" ? (
                <form onSubmit={(e) => void handleEmailSignIn(e)} className="space-y-2.5">
                  <input
                    type="email"
                    required
                    value={emailInput}
                    onChange={(e) => setEmailInput(e.target.value)}
                    placeholder={t.account.emailPlaceholder}
                    className="aegis-subtle-surface aegis-text-primary w-full rounded-xl px-3.5 py-2.5 text-xs outline-none focus:ring-2 focus:ring-zinc-500/30"
                  />
                  <div className="relative">
                    <input
                      type={showPassword ? "text" : "password"}
                      required
                      value={passwordInput}
                      onChange={(e) => setPasswordInput(e.target.value)}
                      placeholder={t.account.passwordLabel}
                      className="aegis-subtle-surface aegis-text-primary w-full rounded-xl px-3.5 py-2.5 pr-10 text-xs outline-none focus:ring-2 focus:ring-zinc-500/30"
                    />
                    <button
                      type="button"
                      onClick={() => setShowPassword((v) => !v)}
                      className="aegis-text-muted absolute top-1/2 right-3 -translate-y-1/2"
                    >
                      {showPassword ? <EyeOff className="h-3.5 w-3.5" /> : <Eye className="h-3.5 w-3.5" />}
                    </button>
                  </div>
                  <div className="flex justify-end">
                    <button
                      type="button"
                      onClick={() => {
                        setScreen("forgot_email");
                        setAuthError(null);
                      }}
                      className="aegis-text-secondary text-[11px] font-semibold hover:opacity-80"
                    >
                      {t.account.forgotLink}
                    </button>
                  </div>
                  <button
                    type="submit"
                    disabled={authBusy || !emailInput.trim() || !passwordInput}
                    className="aegis-subtle-surface aegis-text-primary flex w-full items-center justify-center gap-2 rounded-full border border-zinc-500/25 px-4 py-2.5 text-xs font-semibold transition hover:opacity-85 disabled:opacity-45"
                  >
                    {authBusy && <Loader2 className="h-3.5 w-3.5 animate-spin" />}
                    {t.account.signInBtn}
                  </button>
                </form>
              ) : (
                <form onSubmit={(e) => void handleRegister(e)} className="space-y-2.5">
                  <input
                    type="text"
                    required
                    minLength={2}
                    maxLength={60}
                    value={nameInput}
                    onChange={(e) => setNameInput(e.target.value)}
                    placeholder={t.account.fullNamePlaceholder}
                    className="aegis-subtle-surface aegis-text-primary w-full rounded-xl px-3.5 py-2.5 text-xs outline-none focus:ring-2 focus:ring-zinc-500/30"
                  />
                  <input
                    type="email"
                    required
                    value={emailInput}
                    onChange={(e) => setEmailInput(e.target.value)}
                    placeholder={t.account.emailPlaceholder}
                    className="aegis-subtle-surface aegis-text-primary w-full rounded-xl px-3.5 py-2.5 text-xs outline-none focus:ring-2 focus:ring-zinc-500/30"
                  />
                  <div className="relative">
                    <input
                      type={showPassword ? "text" : "password"}
                      required
                      minLength={8}
                      maxLength={128}
                      value={passwordInput}
                      onChange={(e) => setPasswordInput(e.target.value)}
                      placeholder={t.account.passwordPlaceholder}
                      className="aegis-subtle-surface aegis-text-primary w-full rounded-xl px-3.5 py-2.5 pr-10 text-xs outline-none focus:ring-2 focus:ring-zinc-500/30"
                    />
                    <button
                      type="button"
                      onClick={() => setShowPassword((v) => !v)}
                      className="aegis-text-muted absolute top-1/2 right-3 -translate-y-1/2"
                    >
                      {showPassword ? <EyeOff className="h-3.5 w-3.5" /> : <Eye className="h-3.5 w-3.5" />}
                    </button>
                  </div>
                  <p
                    className={`px-1 text-[10.5px] font-medium ${
                      passwordInput.length >= 8 ? "text-emerald-500" : "aegis-text-muted"
                    }`}
                  >
                    {t.account.passwordRuleOk}
                  </p>
                  <button
                    type="submit"
                    disabled={
                      authBusy ||
                      nameInput.trim().length < 2 ||
                      !emailInput.trim() ||
                      passwordInput.length < 8
                    }
                    className="aegis-subtle-surface aegis-text-primary flex w-full items-center justify-center gap-2 rounded-full border border-zinc-500/25 px-4 py-2.5 text-xs font-semibold transition hover:opacity-85 disabled:opacity-45"
                  >
                    {authBusy && <Loader2 className="h-3.5 w-3.5 animate-spin" />}
                    {t.account.createAccountBtn}
                  </button>
                </form>
              )}
            </>
          )}
        </section>
      )}

      {/* 2. Cloud Sync & Offline Backup Card */}
      <section className="aegis-card space-y-4 rounded-[24px] p-5">
        <div className="flex flex-wrap items-center justify-between gap-3">
          <div className="flex items-center gap-2.5">
            <Cloud className="aegis-text-primary h-4 w-4" />
            <div>
              <h3 className="aegis-text-primary text-sm font-semibold">{t.account.syncTitle}</h3>
              <p className="aegis-text-muted text-[11px]">
                {account.signedIn
                  ? `${t.account.lastSynced} ${account.lastSyncedAt || "—"} • ${formatMessage(
                      t.account.revisionBadge,
                      { value: account.syncRevision ?? 0 },
                    )}`
                  : t.account.syncOfflineHint}
              </p>
            </div>
          </div>

          {account.signedIn && credentialStorageSupported && (
            <button
              type="button"
              disabled={busy}
              onClick={onSyncCloud}
              className="inline-flex items-center gap-1.5 rounded-full bg-[#141416] px-3.5 py-1.5 text-xs font-semibold text-white transition hover:bg-zinc-800 disabled:opacity-50"
            >
              <RefreshCw className={`h-3.5 w-3.5 ${busy ? "animate-spin" : ""}`} />
              {t.nav.syncNow}
            </button>
          )}
        </div>

        <div className="aegis-subtle-surface flex items-center justify-between gap-3 rounded-2xl px-4 py-2.5">
          <div>
            <p className="aegis-text-primary text-xs font-semibold">{t.account.autoSyncTitle}</p>
            <p className="aegis-text-muted text-[11px]">
              {credentialStorageSupported
                ? t.account.privacyNote
                : t.platform.credentialSignInDisabled}
            </p>
          </div>
          <button
            type="button"
            disabled={!credentialStorageSupported}
            onClick={() => onToggleAutoSync(!(account.autoSync ?? true))}
            className={`shrink-0 rounded-full px-3.5 py-1 text-[11px] font-semibold transition disabled:cursor-not-allowed disabled:opacity-40 ${
              account.autoSync ?? true
                ? "bg-[#141416] text-white"
                : "aegis-subtle-surface aegis-text-secondary"
            }`}
          >
            {account.autoSync ?? true ? t.settings.onLabel : t.settings.offLabel}
          </button>
        </div>

        <div className="flex flex-wrap items-center justify-between gap-3 border-t border-zinc-500/12 pt-3">
          <p className="aegis-text-secondary text-xs font-semibold">{t.account.backupTitle}</p>
          <div className="flex flex-wrap items-center gap-2">
            <input
              ref={fileRef}
              type="file"
              accept=".json,application/json"
              className="hidden"
              onChange={handleFileChange}
            />
            <button
              type="button"
              disabled={busy}
              onClick={onExportProfile}
              className="aegis-subtle-surface aegis-text-primary inline-flex items-center gap-1.5 rounded-full px-3.5 py-1.5 text-xs font-semibold transition hover:opacity-85 disabled:opacity-50"
            >
              <Download className="h-3.5 w-3.5" />
              {t.nav.exportProfile}
            </button>
            <button
              type="button"
              disabled={busy}
              onClick={() => fileRef.current?.click()}
              className="aegis-subtle-surface aegis-text-primary inline-flex items-center gap-1.5 rounded-full px-3.5 py-1.5 text-xs font-semibold transition hover:opacity-85 disabled:opacity-50"
            >
              <Upload className="h-3.5 w-3.5" />
              {t.nav.importProfile}
            </button>
          </div>
        </div>
      </section>

      {/* 3. Aegis Cloud AI Status Card */}
      <section className="aegis-card space-y-3.5 rounded-[24px] p-5">
        <div className="flex flex-wrap items-center justify-between gap-3">
          <div className="flex items-center gap-2.5">
            <Sparkles className="aegis-text-primary h-4 w-4" />
            <div>
              <h3 className="aegis-text-primary text-sm font-semibold">{t.account.aiCardTitle}</h3>
              <p className="aegis-text-muted text-[11px]">
                {aiModeLabel} •{" "}
                <span className="font-mono">
                  {aiCfg?.source === "user_config"
                    ? aiCfg.model
                    : aiCfg?.model || "aegis-auto"}
                </span>
              </p>
            </div>
          </div>
          <button
            type="button"
            onClick={onOpenAiSettings}
            className="aegis-subtle-surface aegis-text-primary rounded-full px-3.5 py-1.5 text-xs font-semibold transition hover:opacity-85"
          >
            {t.account.configureAiBtn}
          </button>
        </div>

        {quota ? (
          <div className="aegis-subtle-surface space-y-2 rounded-2xl p-3.5">
            <div className="flex items-center justify-between text-xs tabular-nums">
              <span className="aegis-text-secondary font-medium">{t.account.dailyQuotaLabel}</span>
              <span className="aegis-text-primary font-mono font-bold">
                {quota.usedToday} / {quota.dailyLimit} {t.account.quotaUsedSuffix}
              </span>
            </div>
            <div className="h-2 w-full overflow-hidden rounded-full bg-zinc-500/20">
              <div
                className={`h-full rounded-full transition-all ${
                  quotaPct >= 85 ? "bg-amber-500" : "bg-emerald-500"
                }`}
                style={{ width: `${Math.max(4, quotaPct)}%` }}
              />
            </div>
          </div>
        ) : (
          <p className="aegis-text-muted text-xs">{t.account.quotaLocalNote}</p>
        )}
      </section>

      {/* 4. Connected Devices & Server Endpoint Card */}
      <section className="aegis-card space-y-3.5 rounded-[24px] p-5">
        <div className="flex items-center gap-2.5">
          <Laptop className="aegis-text-primary h-4 w-4" />
          <div>
            <h3 className="aegis-text-primary text-sm font-semibold">{t.account.devicesTitle}</h3>
            <p className="aegis-text-muted font-mono text-[10.5px]">
              ID: {account.deviceId ? account.deviceId.slice(0, 13) : "local"}
            </p>
          </div>
        </div>

        {devices.length > 0 ? (
          <div className="space-y-2">
            {devices.map((dev) => (
              <div
                key={dev.id}
                className="aegis-subtle-surface flex items-center justify-between gap-3 rounded-2xl px-3.5 py-2.5"
              >
                <div className="min-w-0">
                  <p className="aegis-text-primary truncate text-xs font-semibold">
                    {dev.deviceName}
                  </p>
                  <p className="aegis-text-muted truncate text-[10.5px]">
                    {dev.osVersion} • v{dev.appVersion}
                  </p>
                </div>
                <button
                  type="button"
                  onClick={() => void handleRemoveDevice(dev.id)}
                  className="rounded-full p-1.5 text-rose-500 transition hover:bg-rose-500/12"
                  title={t.account.removeDevice}
                >
                  <Trash2 className="h-3.5 w-3.5" />
                </button>
              </div>
            ))}
          </div>
        ) : (
          <p className="aegis-text-muted text-xs">{t.account.noDevicesNote}</p>
        )}

        {/* Collapsible Server Endpoint (AWS t3.micro) */}
        <div className="border-t border-zinc-500/12 pt-3">
          <button
            type="button"
            onClick={() => setEndpointOpen((o) => !o)}
            className="aegis-text-secondary flex w-full items-center justify-between text-xs font-semibold"
          >
            <span className="inline-flex items-center gap-1.5">
              <Server className="h-3.5 w-3.5" />
              {t.account.serverEndpointTitle}
            </span>
            {endpointOpen ? (
              <ChevronUp className="h-3.5 w-3.5" />
            ) : (
              <ChevronDown className="h-3.5 w-3.5" />
            )}
          </button>

          {endpointOpen && (
            <div className="mt-3 space-y-2.5">
              <p className="aegis-text-muted text-[11px]">{t.account.serverEndpointHint}</p>
              <div className="flex flex-wrap items-center gap-2">
                <input
                  type="text"
                  value={cloudUrlInput}
                  onChange={(e) => setCloudUrlInput(e.target.value)}
                  placeholder="https://api.aegispc.web.id"
                  className="aegis-subtle-surface aegis-text-primary min-w-0 flex-1 rounded-xl px-3 py-2 font-mono text-xs outline-none focus:ring-2 focus:ring-zinc-500/30"
                />
                <button
                  type="button"
                  disabled={savingUrl}
                  onClick={() => void handleSaveCloudUrl()}
                  className="rounded-full bg-[#141416] px-4 py-2 text-xs font-semibold text-white transition hover:bg-zinc-800 disabled:opacity-50"
                >
                  {t.account.saveConfig}
                </button>
              </div>
              {serverNote && <p className="aegis-text-secondary text-[11px]">{serverNote}</p>}
            </div>
          )}
        </div>
      </section>
    </div>
  );
}
