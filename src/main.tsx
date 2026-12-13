import { LauncherStartup } from "./components/UpdatePrompt";
import React from "react";
import { MotionConfig } from "framer-motion";
import ReactDOM from "react-dom/client";
import App from "./App";
import "./index.css";

// Suppress the embedded browser navigation menu throughout the launcher.
document.addEventListener("contextmenu", event => event.preventDefault(), true);

ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
  <React.StrictMode>
    <MotionConfig reducedMotion="user">
      <LauncherStartup>{starting => <App starting={starting} />}</LauncherStartup>
    </MotionConfig>
  </React.StrictMode>
);
