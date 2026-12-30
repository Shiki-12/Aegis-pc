import { useState } from "react";
import { Check, Lock, X } from "lucide-react";
import { AegisLogo } from "./AegisLogo";
import { useI18n } from "../i18n/I18nContext";
import { isWindowsPlatform, supportsUacElevation } from "../services/platform";
import type { PlatformInfo } from "../types/agent";

interface OnboardingConsentModalProps {
  open: boolean;
  viewOnly?: boolean;
  platform?: PlatformInfo;
  onAccept?: (opts: { defaultAdmin: boolean; autoStart: boolean }) => void;
  onClose?: () => void;
}

export function OnboardingConsentModal({
  open,
  viewOnly = false,
  platform,
  onAccept,
  onClose,
}: OnboardingConsentModalProps) {
  const { lang, setLang, t } = useI18n();
  const windowsPlatform = platform ? isWindowsPlatform(platform) : true;
  const canElevate = platform ? supportsUacElevation(platform) : false;
  const [tosChecked, setTosChecked] = useState(viewOnly);
  const [defaultAdmin, setDefaultAdmin] = useState(true);
  const [autoStart, setAutoStart] = useState(true);
  const [activeDocTab, setActiveDocTab] = useState<"privacy" | "tos">("privacy");

  if (!open) return null;

  return (
    <div
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/40 p-4 backdrop-blur-sm"
      role="dialog"
      aria-modal="true"
      aria-labelledby="onboarding-title"
    >
      <div className="aegis-sticky-glass flex max-h-[90vh] w-full max-w-lg flex-col overflow-hidden rounded-[26px] p-6">
        <div className="flex items-start justify-between gap-3">
          <div className="flex items-center gap-3">
            <AegisLogo size={44} className="shadow-sm" />
            <div>
              <h2
                id="onboarding-title"
                className="aegis-text-primary text-lg font-bold tracking-tight"
              >
                {viewOnly ? t.onboarding.legalTitle : t.onboarding.welcomeTitle}
              </h2>
              <p className="aegis-text-muted text-xs">
                {viewOnly ? t.onboarding.legalSub : t.onboarding.welcomeSub}
              </p>
            </div>
          </div>

          <div className="flex shrink-0 items-center gap-1.5">
            {/* Compact EN | ID Switcher */}
            <div className="aegis-subtle-surface inline-flex items-center rounded-full p-0.5 text-[10px] font-bold">
              <button
                type="button"
                onClick={() => void setLang("en")}
                className={`rounded-full px-2 py-1 transition ${
                  lang === "en" ? "bg-[#141416] text-white" : "aegis-text-secondary"
                }`}
              >
                EN
              </button>
              <button
                type="button"
                onClick={() => void setLang("id")}
                className={`rounded-full px-2 py-1 transition ${
                  lang === "id" ? "bg-[#141416] text-white" : "aegis-text-secondary"
                }`}
              >
                ID
              </button>
            </div>

            {viewOnly && onClose && (
              <button
                type="button"
                onClick={onClose}
                aria-label={t.common.close}
                className="aegis-subtle-surface aegis-text-secondary inline-flex h-8 w-8 items-center justify-center rounded-full"
              >
                <X className="h-4 w-4" />
              </button>
            )}
          </div>
        </div>

        <div className="aegis-subtle-surface mt-4 grid grid-cols-2 gap-1 rounded-full p-1 text-xs font-semibold">
          <button
            type="button"
            onClick={() => setActiveDocTab("privacy")}
            className={`rounded-full py-1.5 transition ${
              activeDocTab === "privacy"
                ? "bg-[#141416] text-white"
                : "aegis-text-secondary"
            }`}
          >
            {t.onboarding.tabPrivacy}
          </button>
          <button
            type="button"
            onClick={() => setActiveDocTab("tos")}
            className={`rounded-full py-1.5 transition ${
              activeDocTab === "tos"
                ? "bg-[#141416] text-white"
                : "aegis-text-secondary"
            }`}
          >
            {t.onboarding.tabTos}
          </button>
        </div>

        <div className="aegis-subtle-surface aegis-scroll mt-3 max-h-40 overflow-y-auto rounded-2xl p-4 text-xs leading-relaxed aegis-text-secondary">
          {activeDocTab === "privacy" ? (
            <ul className="space-y-2">
              <li className="flex items-start gap-2">
                <Lock className="mt-0.5 h-3.5 w-3.5 shrink-0 aegis-text-primary" />
                <span>{t.onboarding.priv1}</span>
              </li>
              <li className="flex items-start gap-2">
                <Check className="mt-0.5 h-3.5 w-3.5 shrink-0 aegis-text-primary" />
                <span>{t.onboarding.priv2}</span>
              </li>
              <li className="flex items-start gap-2">
                <Check className="mt-0.5 h-3.5 w-3.5 shrink-0 aegis-text-primary" />
                <span>{t.onboarding.priv3}</span>
              </li>
              <li className="flex items-start gap-2">
                <Check className="mt-0.5 h-3.5 w-3.5 shrink-0 aegis-text-primary" />
                <span>{t.onboarding.priv4}</span>
              </li>
            </ul>
          ) : (
            <ul className="space-y-2">
              <li>• {t.onboarding.tos1}</li>
              <li>• {t.onboarding.tos2}</li>
              <li>• {t.onboarding.tos3}</li>
            </ul>
          )}
        </div>

        {!viewOnly && (
          <div className="mt-4 space-y-2.5 text-xs">
            <label className="flex cursor-pointer items-start gap-2.5">
              <input
                type="checkbox"
                checked={tosChecked}
                onChange={(e) => setTosChecked(e.target.checked)}
                className="mt-0.5 h-4 w-4 accent-[#141416]"
              />
              <span className="aegis-text-primary font-semibold">{t.onboarding.checkTos}</span>
            </label>

            {canElevate ? (
              <label className="aegis-subtle-surface flex cursor-pointer items-start gap-2.5 rounded-2xl px-3.5 py-2.5">
                <input
                  type="checkbox"
                  checked={defaultAdmin}
                  onChange={(e) => setDefaultAdmin(e.target.checked)}
                  className="mt-0.5 h-4 w-4 accent-[#141416]"
                />
                <div>
                  <p className="aegis-text-primary font-semibold">{t.onboarding.checkAdmin}</p>
                  <p className="aegis-text-muted text-[11px]">{t.onboarding.checkAdminHint}</p>
                </div>
              </label>
            ) : (
              <p className="aegis-subtle-surface rounded-2xl px-3.5 py-2.5 text-[11px] leading-relaxed aegis-text-muted">
                {t.platform.adminLinuxNote}
              </p>
            )}

            <label className="aegis-subtle-surface flex cursor-pointer items-start gap-2.5 rounded-2xl px-3.5 py-2.5">
              <input
                type="checkbox"
                checked={autoStart}
                onChange={(e) => setAutoStart(e.target.checked)}
                className="mt-0.5 h-4 w-4 accent-[#141416]"
              />
              <div>
                <p className="aegis-text-primary font-semibold">
                  {windowsPlatform ? t.onboarding.checkAutoStart : t.platform.autoStartTitle}
                </p>
                <p className="aegis-text-muted text-[11px]">
                  {windowsPlatform
                    ? t.onboarding.checkAutoStartHint
                    : t.platform.autoStartLinuxHint}
                </p>
              </div>
            </label>
          </div>
        )}

        <div className="mt-5 flex justify-end gap-2">
          {viewOnly ? (
            <button
              type="button"
              onClick={onClose}
              className="rounded-full bg-[#141416] px-5 py-2 text-xs font-semibold text-white hover:bg-zinc-800"
            >
              {t.common.close}
            </button>
          ) : (
            <button
              type="button"
              disabled={!tosChecked}
              onClick={() => onAccept?.({ defaultAdmin: canElevate && defaultAdmin, autoStart })}
              className="w-full rounded-full bg-[#141416] px-5 py-2.5 text-xs font-semibold text-white transition hover:bg-zinc-800 disabled:cursor-not-allowed disabled:opacity-40"
            >
              {t.onboarding.agreeContinue}
            </button>
          )}
        </div>
      </div>
    </div>
  );
}
