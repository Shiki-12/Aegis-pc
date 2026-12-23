import type { en } from "./en";

export type AppLanguage = "en" | "id";

// Widen literal string leaves to `string` so `id.ts` satisfies the exact same key shape.
type DeepString<T> = {
  [K in keyof T]: T[K] extends string ? string : DeepString<T[K]>;
};

export type TranslationSchema = DeepString<typeof en>;
