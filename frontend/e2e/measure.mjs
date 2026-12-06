// measure.mjs — shared layout/contrast/target/text-clipping probe used by gate.mjs and ad-hoc probes.
// v0.51.0: two honest refinements over the v0.10 probe this replaced:
//   1. visually hidden (.sr-only) controls are not pointer targets, so they are not measured;
//   2. a form control wrapped in a <label> is measured against the label, which is the real target.
export const MEASURE = () => {
  const vis = (el) => {
    // Descendants of a closed native disclosure are not exposed, even if
    // Chromium retains their layout boxes for content-visibility.
    if (el.closest("details:not([open])") && !el.closest("summary")) return false;
    const r = el.getBoundingClientRect();
    const s = getComputedStyle(el);
    return r.width > 0 && r.height > 0 && s.visibility !== "hidden" && s.display !== "none";
  };
  const srOnly = (el) => el.classList.contains("sr-only") || !!el.closest(".sr-only");
  const targetBox = (el) => {
    const r = el.getBoundingClientRect();
    const lab = el.closest("label");
    if (!lab || lab === el) return { width: r.width, height: r.height };
    const lr = lab.getBoundingClientRect();
    const left = Math.min(r.left, lr.left);
    const top = Math.min(r.top, lr.top);
    return {
      width: Math.max(r.right, lr.right) - left,
      height: Math.max(r.bottom, lr.bottom) - top,
    };
  };
  const cv = document.createElement("canvas");
  cv.width = cv.height = 1;
  const cx = cv.getContext("2d", { willReadFrequently: true });
  const rgba = (c) => {
    cx.clearRect(0, 0, 1, 1);
    cx.fillStyle = "#000";
    cx.fillStyle = c;
    cx.fillRect(0, 0, 1, 1);
    const d = cx.getImageData(0, 0, 1, 1).data;
    return [d[0], d[1], d[2], d[3] / 255];
  };
  const lin = (v) => {
    v /= 255;
    return v <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4;
  };
  const L = ([r, g, bb]) => 0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(bb);
  const bgOf = (el) => {
    for (let e = el; e; e = e.parentElement) {
      const c = rgba(getComputedStyle(e).backgroundColor);
      if (c[3] > 0.5) return c.slice(0, 3);
    }
    return [255, 255, 255];
  };
  const inter = [...document.querySelectorAll('a[href],button,input,select,textarea,[role=button],summary,[tabindex]:not([tabindex="-1"])')].filter((e) => vis(e) && !srOnly(e));
  const name = (el) => (el.getAttribute("aria-label") || el.innerText || el.value || el.getAttribute("placeholder") || "").trim();
  const min = innerWidth < 768 ? 44 : 24;
  const small = inter
    .filter((e) => {
      const box = targetBox(e);
      return box.width < min || box.height < min;
    })
    .map((e) => {
      const box = targetBox(e);
      return `${e.tagName}:${name(e).slice(0, 30)}:${Math.round(box.width)}x${Math.round(box.height)}`;
    });
  const unnamed = inter
    .filter((e) => !name(e) && !(e.id && document.querySelector(`label[for="${e.id}"]`)))
    .map((e) => e.outerHTML.slice(0, 90));
  const low = [];
  let minFont = 99;
  let minRatio = 99;
  for (const el of document.querySelectorAll("body *")) {
    if (el.classList.contains("sr-only") || el.closest(".sr-only,[aria-hidden='true']")) continue;
    if (!vis(el) || ![...el.childNodes].some((n) => n.nodeType === 3 && n.textContent.trim())) continue;
    const fsPx = parseFloat(getComputedStyle(el).fontSize);
    minFont = Math.min(minFont, fsPx);
    const fg = rgba(getComputedStyle(el).color);
    const bg = bgOf(el);
    const a = fg[3];
    const mix = [0, 1, 2].map((i) => fg[i] * a + bg[i] * (1 - a));
    const l1 = L(mix), l2 = L(bg);
    const ratio = (Math.max(l1, l2) + 0.05) / (Math.min(l1, l2) + 0.05);
    minRatio = Math.min(minRatio, ratio);
    if (ratio < (fsPx >= 18.66 ? 3 : 4.5)) low.push(`${ratio.toFixed(2)}:${(el.innerText || "").trim().slice(0, 30)}`);
  }
  const textClipped = [];
  const walker = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
  for (let tn = walker.nextNode(); tn; tn = walker.nextNode()) {
    if (!tn.textContent || !tn.textContent.trim()) continue;
    const parent = tn.parentElement;
    if (!parent || !vis(parent) || parent.classList.contains("sr-only") || parent.closest(".sr-only,[aria-hidden='true'],svg,pre,code")) continue;
    const cs = getComputedStyle(parent);
    if (cs.textOverflow === "ellipsis" || cs.overflowX === "auto" || cs.overflowX === "scroll") continue;
    if (parent.closest(".overflow-x-auto,.overflow-auto")) continue;
    const range = document.createRange();
    range.selectNodeContents(tn);
    const rr = range.getBoundingClientRect();
    const pr = parent.getBoundingClientRect();
    // A 1px box is the visually-hidden screen reader pattern (Arc calls it srOnly), not clipped text.
    if (rr.width > 0 && pr.width > 1 && (rr.right > pr.right + 3 || rr.right > innerWidth + 1)) {
      textClipped.push(`${tn.textContent.trim().slice(0, 28)}:${Math.round(rr.right - pr.right)}px`);
    }
  }
  return {
    docOverflow: document.documentElement.scrollWidth - document.documentElement.clientWidth,
    interactive: inter.length,
    smallTargets: small.length,
    smallSample: small.slice(0, 20),
    unnamed: unnamed.slice(0, 4),
    lowContrast: low.length,
    lowSample: low.slice(0, 6),
    minRatio: Math.round(minRatio * 100) / 100,
    minFont,
    textClipped: textClipped.length,
    clipSample: textClipped.slice(0, 8),
  };
};
