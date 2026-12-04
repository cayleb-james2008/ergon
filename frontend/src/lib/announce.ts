/**
 * Screen reader announcements using the native ariaNotify() API when available,
 * falling back to the polite live region #announcer in index.html.
 */
export function announce(message: string, priority: "normal" | "high" = "normal"): void {
  const clean = message.trim();
  if (!clean || typeof document === "undefined") return;

  const docWithNotify = document as Document & {
    ariaNotify?: (text: string, opts?: { priority?: "normal" | "high" }) => void;
  };
  if (typeof docWithNotify.ariaNotify === "function") {
    try {
      docWithNotify.ariaNotify(clean, { priority });
      return;
    } catch {
      // fall through to live region
    }
  }

  const el = document.getElementById("announcer");
  if (el) {
    el.textContent = "";
    window.requestAnimationFrame(() => {
      el.textContent = clean;
    });
  }
}
