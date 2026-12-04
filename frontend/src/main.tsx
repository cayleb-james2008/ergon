import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { MotionConfig } from "motion/react";
import { installBrowserEngine } from "virtual:ergon-boot";
import "./index.css";
import { App } from "./App";

void installBrowserEngine().finally(() => {
  createRoot(document.getElementById("root")!).render(
    <StrictMode>
      <MotionConfig reducedMotion="user">
        <App />
      </MotionConfig>
    </StrictMode>
  );
});
