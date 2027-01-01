import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { ChevronLeft, ChevronRight, HelpCircle, X } from "lucide-react";
import { useI18n } from "../i18n/I18nContext";
import { isWindowsPlatform } from "../services/platform";
import type { ActiveView, PlatformInfo } from "../types/agent";
import { AegisLogo } from "./AegisLogo";

export type TourHighlightId = "overview" | "details" | "chat" | "plan" | "account";

interface TourStep {
  highlight: TourHighlightId;
  view: ActiveView;
  title: string;
  body: string;
}

interface OnboardingTourProps {
  open: boolean;
  platform: PlatformInfo;
  signedIn: boolean;
  onSkip: () => void;
  onComplete: () => void;
  onSignIn: () => void;
  onNavigate: (view: ActiveView) => void;
}

interface RectBox {
  top: number;
  left: number;
  width: number;
  height: number;
}

const CARD_WIDTH = 420;
const CARD_GAP = 14;
const VIEW_PAD = 12;

function clamp(value: number, min: number, max: number): number {
  return Math.min(max, Math.max(min, value));
}

export function OnboardingTour({
  open,
  platform,
  signedIn,
  onSkip,
  onComplete,
  onSignIn,
  onNavigate,
}: OnboardingTourProps) {
  const { t } = useI18n();
  const windowsPlatform = isWindowsPlatform(platform);
  const [stepIndex, setStepIndex] = useState(0);
  const [targetRect, setTargetRect] = useState<RectBox | null>(null);
  const [cardPos, setCardPos] = useState({ top: VIEW_PAD, left: VIEW_PAD });
  const cardRef = useRef<HTMLDivElement | null>(null);

  const steps: TourStep[] = useMemo(
    () => [
      {
        highlight: "overview",
        view: "health",
        title: t.tour.step1Title,
        body: t.tour.step1Body,
      },
      {
        highlight: "details",
        view: "details",
        title: t.tour.step2Title,
        body: t.tour.step2Body,
      },
      {
        highlight: "chat",
        view: "chat",
        title: t.tour.step3Title,
        body: t.tour.step3Body,
      },
      {
        highlight: "plan",
        view: "plan",
        title: t.tour.step4Title,
        body: windowsPlatform ? t.tour.step4Body : t.tour.step4BodyLinux,
      },
      {
        highlight: "account",
        view: "account",
        title: t.tour.step5Title,
        body: t.tour.step5Body,
      },
    ],
    [t, windowsPlatform],
  );

  const step = steps[stepIndex] ?? steps[0];
  const isLast = stepIndex === steps.length - 1;

  useEffect(() => {
    if (!open) {
      setStepIndex(0);
      return;
    }
    const onKey = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        event.preventDefault();
        onSkip();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [open, onSkip]);

  useEffect(() => {
    if (!open || !step) return;
    onNavigate(step.view);
  }, [open, onNavigate, step]);

  useLayoutEffect(() => {
    if (!open || !step) return;

    const measure = () => {
      const node = document.querySelector<HTMLElement>(`[data-tour="${step.highlight}"]`);
      if (node) {
        node.scrollIntoView({ block: "nearest", inline: "nearest" });
        const rect = node.getBoundingClientRect();
        setTargetRect({
          top: rect.top,
          left: rect.left,
          width: rect.width,
          height: rect.height,
        });
      } else {
        setTargetRect(null);
      }

      const card = cardRef.current;
      const cardHeight = card?.offsetHeight ?? 280;
      const cardWidth = Math.min(CARD_WIDTH, window.innerWidth - VIEW_PAD * 2);
      const highlight = node?.getBoundingClientRect();

      let top = (window.innerHeight - cardHeight) / 2;
      let left = (window.innerWidth - cardWidth) / 2;

      if (highlight) {
        const spaceRight = window.innerWidth - highlight.right;
        const spaceLeft = highlight.left;
        if (spaceRight >= cardWidth + CARD_GAP + VIEW_PAD) {
          left = highlight.right + CARD_GAP;
          top = highlight.top;
        } else if (spaceLeft >= cardWidth + CARD_GAP + VIEW_PAD) {
          left = highlight.left - cardWidth - CARD_GAP;
          top = highlight.top;
        } else if (window.innerHeight - highlight.bottom >= cardHeight + CARD_GAP + VIEW_PAD) {
          left = highlight.left;
          top = highlight.bottom + CARD_GAP;
        } else if (highlight.top >= cardHeight + CARD_GAP + VIEW_PAD) {
          left = highlight.left;
          top = highlight.top - cardHeight - CARD_GAP;
        }
      }

      setCardPos({
        top: clamp(top, VIEW_PAD, Math.max(VIEW_PAD, window.innerHeight - cardHeight - VIEW_PAD)),
        left: clamp(left, VIEW_PAD, Math.max(VIEW_PAD, window.innerWidth - cardWidth - VIEW_PAD)),
      });
    };

    measure();
    const frame = window.requestAnimationFrame(measure);
    window.addEventListener("resize", measure);
    window.addEventListener("scroll", measure, true);
    return () => {
      window.cancelAnimationFrame(frame);
      window.removeEventListener("resize", measure);
      window.removeEventListener("scroll", measure, true);
    };
  }, [open, step, stepIndex]);

  if (!open || !step) return null;

  const cardWidth = Math.min(CARD_WIDTH, typeof window === "undefined" ? CARD_WIDTH : window.innerWidth - VIEW_PAD * 2);

  return (
    <div className="fixed inset-0 z-[70]" role="dialog" aria-modal="true" aria-labelledby="aegis-tour-title">
      {!targetRect && <div className="absolute inset-0 bg-black/45" />}

      {targetRect && (
        <div
          className="pointer-events-none absolute rounded-2xl ring-2 ring-sky-400/90"
          style={{
            top: Math.max(4, targetRect.top - 4),
            left: Math.max(4, targetRect.left - 4),
            width: targetRect.width + 8,
            height: targetRect.height + 8,
            boxShadow: "0 0 0 9999px rgba(0, 0, 0, 0.45)",
          }}
        />
      )}

      <div
        ref={cardRef}
        className="aegis-sticky-glass absolute flex max-h-[min(88vh,560px)] flex-col overflow-hidden rounded-[26px] p-5 shadow-2xl"
        style={{
          top: cardPos.top,
          left: cardPos.left,
          width: cardWidth,
        }}
      >
        <div className="flex items-start justify-between gap-3">
          <div className="flex min-w-0 items-center gap-3">
            <AegisLogo size={40} className="shadow-sm" />
            <div className="min-w-0">
              <p className="aegis-text-muted text-[10px] font-bold tracking-wider uppercase">
                {t.tour.kicker}
              </p>
              <h2 id="aegis-tour-title" className="aegis-text-primary text-base font-bold tracking-tight">
                {step.title}
              </h2>
            </div>
          </div>
          <button
            type="button"
            onClick={onSkip}
            className="aegis-subtle-surface aegis-text-secondary inline-flex shrink-0 items-center gap-1 rounded-full px-2.5 py-1 text-[11px] font-semibold transition hover:opacity-85"
          >
            <X className="h-3 w-3" />
            {t.tour.skip}
          </button>
        </div>

        <p className="aegis-text-secondary aegis-scroll mt-3 min-h-0 flex-1 overflow-y-auto text-[12.5px] leading-relaxed">
          {step.body}
        </p>

        <div className="mt-4 flex items-center justify-between gap-2">
          <div className="flex items-center gap-1.5" aria-hidden="true">
            {steps.map((_, idx) => (
              <span
                key={idx}
                className={`h-1.5 rounded-full transition-all ${
                  idx === stepIndex ? "w-5 bg-[var(--text-primary)]" : "w-1.5 bg-zinc-500/35"
                }`}
              />
            ))}
          </div>
          <span className="aegis-text-muted text-[11px] font-semibold tabular-nums">
            {stepIndex + 1} / {steps.length}
          </span>
        </div>

        <div className="mt-3 flex flex-wrap items-center justify-between gap-2">
          <button
            type="button"
            disabled={stepIndex === 0}
            onClick={() => setStepIndex((idx) => Math.max(0, idx - 1))}
            className="aegis-subtle-surface aegis-text-primary inline-flex items-center gap-1 rounded-full px-3.5 py-1.5 text-xs font-semibold transition hover:opacity-85 disabled:opacity-35"
          >
            <ChevronLeft className="h-3.5 w-3.5" />
            {t.common.back}
          </button>

          {isLast ? (
            <div className="flex flex-wrap items-center justify-end gap-2">
              {!signedIn && (
                <button
                  type="button"
                  onClick={() => {
                    onComplete();
                    onSignIn();
                  }}
                  className="aegis-subtle-surface aegis-text-primary rounded-full px-3.5 py-1.5 text-xs font-semibold transition hover:opacity-85"
                >
                  {t.tour.signIn}
                </button>
              )}
              <button
                type="button"
                onClick={onComplete}
                className="inline-flex items-center gap-1 rounded-full bg-[#141416] px-4 py-1.5 text-xs font-semibold text-white transition hover:bg-zinc-800"
              >
                {t.tour.startUsing}
              </button>
            </div>
          ) : (
            <button
              type="button"
              onClick={() => setStepIndex((idx) => Math.min(steps.length - 1, idx + 1))}
              className="inline-flex items-center gap-1 rounded-full bg-[#141416] px-4 py-1.5 text-xs font-semibold text-white transition hover:bg-zinc-800"
            >
              {t.common.next}
              <ChevronRight className="h-3.5 w-3.5" />
            </button>
          )}
        </div>
      </div>
    </div>
  );
}

export function TourHelpButton({ onClick }: { onClick: () => void }) {
  const { t } = useI18n();
  return (
    <button
      type="button"
      onClick={onClick}
      title={t.tour.replayTooltip}
      aria-label={t.tour.replayTooltip}
      className="aegis-subtle-surface aegis-text-primary inline-flex h-8 w-8 items-center justify-center rounded-full transition hover:opacity-85"
    >
      <HelpCircle className="h-3.5 w-3.5" />
    </button>
  );
}
