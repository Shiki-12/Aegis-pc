import "@fontsource-variable/inter";
import "@fontsource-variable/jetbrains-mono";
import React from "react";
import ReactDOM from "react-dom/client";
import App from "./App";
import { I18nProvider } from "./i18n/I18nContext";
import { FloatingPillApp } from "./pill/FloatingPillApp";

const params = new URLSearchParams(window.location.search);
const isPillWindow = params.get("window") === "pill";

ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
  <React.StrictMode>
    <I18nProvider>{isPillWindow ? <FloatingPillApp /> : <App />}</I18nProvider>
  </React.StrictMode>,
);
