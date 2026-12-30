import { useRef, type ClipboardEvent, type KeyboardEvent } from "react";
import { formatMessage } from "../i18n/format";
import { useI18n } from "../i18n/I18nContext";

interface OtpCodeInputProps {
  value: string;
  onChange: (next: string) => void;
  disabled?: boolean;
}

export function OtpCodeInput({ value, onChange, disabled }: OtpCodeInputProps) {
  const { t } = useI18n();
  const refs = useRef<Array<HTMLInputElement | null>>([]);
  const digits = Array.from({ length: 6 }, (_, i) => value[i] ?? "");

  const updateAt = (index: number, raw: string) => {
    const clean = raw.replace(/\D/g, "");
    if (!clean) {
      const next = [...digits];
      next[index] = "";
      onChange(next.join(""));
      return;
    }

    const next = [...digits];
    let cursor = index;
    for (const ch of clean) {
      if (cursor >= 6) break;
      next[cursor] = ch;
      cursor += 1;
    }
    onChange(next.join(""));
    const focusIdx = Math.min(cursor, 5);
    refs.current[focusIdx]?.focus();
  };

  const handleKeyDown = (index: number, e: KeyboardEvent<HTMLInputElement>) => {
    if (e.key === "Backspace") {
      if (!digits[index] && index > 0) {
        const next = [...digits];
        next[index - 1] = "";
        onChange(next.join(""));
        refs.current[index - 1]?.focus();
        e.preventDefault();
      }
    } else if (e.key === "ArrowLeft" && index > 0) {
      refs.current[index - 1]?.focus();
      e.preventDefault();
    } else if (e.key === "ArrowRight" && index < 5) {
      refs.current[index + 1]?.focus();
      e.preventDefault();
    }
  };

  const handlePaste = (e: ClipboardEvent<HTMLInputElement>) => {
    const pasted = e.clipboardData.getData("text").replace(/\D/g, "").slice(0, 6);
    if (!pasted) return;
    e.preventDefault();
    onChange(pasted);
    refs.current[Math.min(pasted.length, 5)]?.focus();
  };

  return (
    <div className="flex items-center justify-center gap-2">
      {digits.map((digit, idx) => (
        <input
          key={idx}
          ref={(el) => {
            refs.current[idx] = el;
          }}
          type="text"
          inputMode="numeric"
          autoComplete="one-time-code"
          maxLength={6}
          disabled={disabled}
          value={digit}
          onChange={(e) => updateAt(idx, e.target.value)}
          onKeyDown={(e) => handleKeyDown(idx, e)}
          onPaste={handlePaste}
          aria-label={formatMessage(t.account.digitAria, { index: idx + 1 })}
          className="aegis-subtle-surface aegis-text-primary h-12 w-11 rounded-xl border border-zinc-500/25 text-center font-mono text-lg font-bold outline-none transition focus:border-zinc-300 focus:ring-2 focus:ring-zinc-400/35 disabled:opacity-45"
        />
      ))}
    </div>
  );
}
