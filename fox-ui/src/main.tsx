import React from "react";
import ReactDOM from "react-dom/client";
import App from "./App";
import "./styles.css";
import "@xyflow/react/dist/style.css";

// Apply stored (or OS-preferred) theme before first paint to avoid a
// dark flash when the user picked light. App keeps this in sync.
document.documentElement.dataset.theme =
  localStorage.getItem("fox.theme") ??
  (window.matchMedia("(prefers-color-scheme: light)").matches ? "light" : "dark");

ReactDOM.createRoot(document.getElementById("root")!).render(
  <React.StrictMode>
    <App />
  </React.StrictMode>,
);
