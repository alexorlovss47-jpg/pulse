import React from "react";
import ReactDOM from "react-dom/client";
import { getCurrentWindow } from "@tauri-apps/api/window";
import App from "./App";
import Popover from "./Popover";
import "./App.css";

/**
 * Какое окно открыто — определяем по метке окна Tauri.
 * `main` — полный дашборд, `popover` — компактный вид из меню-бара.
 */
const isPopover = getCurrentWindow().label === "popover";

ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
  <React.StrictMode>{isPopover ? <Popover /> : <App />}</React.StrictMode>,
);
