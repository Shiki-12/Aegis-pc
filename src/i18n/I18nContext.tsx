import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useState,
  type ReactNode,
} from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { en } from "./en";
import { id } from "./id";
import type { AppLanguage, TranslationSchema } from "./types";

const STORAGE_LANG_KEY = "aegis.language.v1";

function isTauriEnv(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

function readInitialLang(): AppLanguage {
  if (typeof window === "undefined") return "en";
  try {
    const raw = window.localStorage.getItem(STORAGE_LANG_KEY);
    if (raw === "id") return "id";
    return "en";
  } catch {
    return "en";
  }
}

interface I18nContextValue {
  lang: AppLanguage;
  setLang: (next: AppLanguage) => Promise<void>;
  t: TranslationSchema;
  formatNumber: (n: number, opts?: Intl.NumberFormatOptions) => string;
  formatDateTime: (date: Date, opts?: Intl.DateTimeFormatOptions) => string;
}

const I18nContext = createContext<I18nContextValue>({
  lang: "en",
  setLang: async () => {},
  t: en,
  formatNumber: (n) => String(n),
  formatDateTime: (d) => d.toLocaleTimeString("en-US", { hour12: false }),
});

export function I18nProvider({ children }: { children: ReactNode }) {
  const [lang, setLangState] = useState<AppLanguage>(() => readInitialLang());

  useEffect(() => {
    document.documentElement.lang = lang === "en" ? "en-US" : "id-ID";
    document.title = lang === "en" ? "AegisPC — System Health" : "AegisPC — Monitor Sistem";
  }, [lang]);

  // Sync with Rust preferences.json & cross-window event `aegis://language-changed`
  useEffect(() => {
    if (!isTauriEnv()) return;
    let unlisten: UnlistenFn | null = null;
    void invoke<string>("get_app_language")
      .then((code) => {
        const next: AppLanguage = code === "id" ? "id" : "en";
        setLangState(next);
        window.localStorage.setItem(STORAGE_LANG_KEY, next);
      })
      .catch(() => {});

    void listen<string>("aegis://language-changed", (ev) => {
      const next: AppLanguage = ev.payload === "id" ? "id" : "en";
      setLangState(next);
      window.localStorage.setItem(STORAGE_LANG_KEY, next);
    })
      .then((fn) => {
        unlisten = fn;
      })
      .catch(() => {});

    return () => {
      if (unlisten) unlisten();
    };
  }, []);

  const setLang = useCallback(async (next: AppLanguage) => {
    setLangState(next);
    if (typeof window !== "undefined") {
      window.localStorage.setItem(STORAGE_LANG_KEY, next);
    }
    if (isTauriEnv()) {
      try {
        await invoke("set_app_language", { language: next });
      } catch (err) {
        console.error("[i18n] set_app_language failed:", err);
      }
    }
  }, []);

  const value = useMemo<I18nContextValue>(() => {
    const locale = lang === "en" ? "en-US" : "id-ID";
    return {
      lang,
      setLang,
      t: lang === "id" ? id : en,
      formatNumber: (n, opts) => new Intl.NumberFormat(locale, opts).format(n),
      formatDateTime: (d, opts) => new Intl.DateTimeFormat(locale, opts).format(d),
    };
  }, [lang, setLang]);

  return <I18nContext.Provider value={value}>{children}</I18nContext.Provider>;
}

export function useI18n(): I18nContextValue {
  return useContext(I18nContext);
}
