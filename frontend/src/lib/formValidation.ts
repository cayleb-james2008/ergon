/**
 * Synchronizes native CSS :user-invalid with aria-invalid and aria-describedby
 * so errors appear and announce only after user interaction (modern-web-guidance).
 */
export function attachUserInvalidAriaSync(root: HTMLElement | null): () => void {
  if (!root || typeof document === "undefined") return () => {};

  const linkError = (el: HTMLElement, shown: boolean) => {
    const errorId = el.dataset.error;
    if (!errorId) return;
    const ids = (el.getAttribute("aria-describedby") || "")
      .split(/\s+/)
      .filter((id) => id && id !== errorId);
    if (shown) ids.push(errorId);
    if (ids.length) el.setAttribute("aria-describedby", ids.join(" "));
    else el.removeAttribute("aria-describedby");
  };

  const syncEl = (target: EventTarget | null) => {
    if (!(target instanceof HTMLInputElement || target instanceof HTMLTextAreaElement || target instanceof HTMLSelectElement)) {
      return;
    }
    let userInvalid = false;
    try {
      userInvalid = target.matches(":user-invalid");
    } catch {
      userInvalid = target.classList.contains("user-invalid-fallback");
    }
    target.setAttribute("aria-invalid", userInvalid ? "true" : "false");
    linkError(target, userInvalid);
  };

  root.querySelectorAll("input, select, textarea").forEach((el) => {
    if (!el.hasAttribute("aria-invalid")) el.setAttribute("aria-invalid", "false");
  });

  const onBlur = (e: FocusEvent) => syncEl(e.target);
  const onInput = (e: Event) => {
    if (e.target instanceof HTMLElement && e.target.getAttribute("aria-invalid") === "true") {
      syncEl(e.target);
    }
  };
  const onChange = (e: Event) => syncEl(e.target);
  const onInvalid = (e: Event) => {
    if (e.target instanceof HTMLElement) {
      e.target.classList.add("user-invalid-fallback");
      e.target.setAttribute("aria-invalid", "true");
      linkError(e.target, true);
    }
  };

  root.addEventListener("blur", onBlur, true);
  root.addEventListener("input", onInput);
  root.addEventListener("change", onChange, true);
  root.addEventListener("invalid", onInvalid, true);

  return () => {
    root.removeEventListener("blur", onBlur, true);
    root.removeEventListener("input", onInput);
    root.removeEventListener("change", onChange, true);
    root.removeEventListener("invalid", onInvalid, true);
  };
}
