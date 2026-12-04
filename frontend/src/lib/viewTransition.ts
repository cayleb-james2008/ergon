import { flushSync } from "react-dom";

/**
 * Wraps same-document view transitions with document.startViewTransition(),
 * respecting prefers-reduced-motion and shifting programmatic focus after completion.
 */
export function withViewTransition(update: () => void, focusTargetId?: string): void {
  if (typeof document === "undefined") {
    update();
    return;
  }

  const reduced =
    typeof window !== "undefined" &&
    window.matchMedia?.("(prefers-reduced-motion: reduce)").matches;

  const doc = document as Document & {
    startViewTransition?: (cb: () => void) => { finished: Promise<void> };
  };

  if (reduced || typeof doc.startViewTransition !== "function") {
    update();
    if (focusTargetId) {
      window.requestAnimationFrame(() => {
        document.getElementById(focusTargetId)?.focus({ preventScroll: true });
      });
    }
    return;
  }

  const transition = doc.startViewTransition(() => {
    flushSync(update);
  });
  if (focusTargetId) {
    transition.finished.finally(() => {
      document.getElementById(focusTargetId)?.focus({ preventScroll: true });
    });
  }
}
