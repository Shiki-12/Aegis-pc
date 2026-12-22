import React from "react";
import ReactDOM from "react-dom/client";
import App from "./App";
import { FloatingPillApp } from "./pill/FloatingPillApp";

const params = new URLSearchParams(window.location.search);
const isPillWindow = params.get("window") === "pill";

ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
  <React.StrictMode>{isPillWindow ? <FloatingPillApp /> : <App />}</React.StrictMode>,
);
