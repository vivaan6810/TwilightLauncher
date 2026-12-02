import { UpdatePrompt } from "./components/UpdatePrompt";
import React from "react";
import { MotionConfig } from "framer-motion";
import ReactDOM from "react-dom/client";
import App from "./App";
import "./index.css";

ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
  <React.StrictMode>
    <MotionConfig reducedMotion="user">
      <App />
      <UpdatePrompt />
    </MotionConfig>
  </React.StrictMode>
);
