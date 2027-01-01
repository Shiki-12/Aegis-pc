import { useEffect, useState } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";

function readVisible(): boolean {
  if (typeof document === "undefined") return true;
  return document.visibilityState !== "hidden";
}

export function useUiVisible(): boolean {
  const [visible, setVisible] = useState(readVisible);

  useEffect(() => {
    const sync = () => setVisible(readVisible());
    document.addEventListener("visibilitychange", sync);
    window.addEventListener("focus", sync);
    window.addEventListener("blur", sync);
    window.addEventListener("pageshow", sync);
    window.addEventListener("pagehide", sync);

    let unlisten: (() => void) | undefined;
    if (typeof window !== "undefined" && "__TAURI_INTERNALS__" in window) {
      void getCurrentWindow()
        .onFocusChanged(({ payload }) => {
          if (!payload) {
            setVisible(readVisible());
            return;
          }
          setVisible(true);
        })
        .then((fn) => {
          unlisten = fn;
        })
        .catch(() => {});
    }

    return () => {
      document.removeEventListener("visibilitychange", sync);
      window.removeEventListener("focus", sync);
      window.removeEventListener("blur", sync);
      window.removeEventListener("pageshow", sync);
      window.removeEventListener("pagehide", sync);
      unlisten?.();
    };
  }, []);

  return visible;
}
