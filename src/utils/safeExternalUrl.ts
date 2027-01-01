import { openUrl } from "@tauri-apps/plugin-opener";

export function isSafeExternalUrl(raw: string): boolean {
  try {
    const parsed = new URL(raw.trim());
    return parsed.protocol === "http:" || parsed.protocol === "https:";
  } catch {
    return false;
  }
}

export async function openSafeExternalUrl(raw: string): Promise<boolean> {
  const url = raw.trim();
  if (!isSafeExternalUrl(url)) return false;

  if (typeof window !== "undefined" && "__TAURI_INTERNALS__" in window) {
    try {
      await openUrl(url);
      return true;
    } catch {
      // Fall through to the browser opener when the plugin is unavailable.
    }
  }

  if (typeof window !== "undefined") {
    window.open(url, "_blank", "noopener,noreferrer");
    return true;
  }

  return false;
}
