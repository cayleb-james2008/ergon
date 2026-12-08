import { useEffect, useState } from "react";

/** Ergon's look for plain HTML tools agents build. Placed before the tool's own markup so its CSS still wins. */
const BASE_CSS = `:root{color-scheme:light dark;--ink:#1f1f1e;--ink2:#5f5e5a;--bg:#fff;--line:#e4e2dc;--fill:#f5f4f0;--pri:#1f1f1e;--onpri:#fff}
@media(prefers-color-scheme:dark){:root{--ink:#ececea;--ink2:#a3a29c;--bg:#1c1c1b;--line:#3a3a38;--fill:#262625;--pri:#ececea;--onpri:#1c1c1b}}
html{background:var(--bg)}
body{margin:0;padding:16px;font:15px/22px Geist,ui-sans-serif,system-ui,-apple-system,"Segoe UI",Roboto,sans-serif;color:var(--ink);background:var(--bg);-webkit-font-smoothing:antialiased}
h1,h2,h3{margin:0 0 8px;color:var(--ink);line-height:1.3}h1{font-size:24px;font-weight:500}h2{font-size:18px;font-weight:500}h3{font-size:16px;font-weight:500}
p{margin:0 0 12px}a{color:inherit}small{color:var(--ink2)}
button,input,select,textarea{font:inherit;color:var(--ink);box-sizing:border-box}
button{min-height:36px;padding:0 14px;border:1px solid var(--line);border-radius:10px;background:var(--bg);cursor:pointer}
button:hover{background:var(--fill)}button:disabled{opacity:.5;cursor:default}
button:only-of-type,button[type=submit]{background:var(--pri);border-color:var(--pri);color:var(--onpri)}
input,select{height:36px;padding:0 10px}textarea{padding:8px 10px;min-height:72px}
input:not([type=checkbox]):not([type=radio]),select,textarea{border:1px solid var(--line);border-radius:10px;background:var(--bg);max-width:100%}
:focus-visible{outline:2px solid var(--ink2);outline-offset:2px}
table{border-collapse:collapse;width:100%}th,td{padding:8px 10px;text-align:left;border-bottom:1px solid var(--line)}th{font-weight:500;color:var(--ink2)}
hr{border:0;border-top:1px solid var(--line)}`;

/**
 * Loads a tool's page and returns it with the base look added, for an iframe srcDoc.
 * Returns null when the page can't be read from here (then show it by address as before).
 */
/** Pages Ergon itself serves: they look right already and need its session, so they open as they are. Nothing else gets that trust. */
const OWN_PAGES = ["/api/desk/board/page", "/ergon/office-desk", "/api/site/preview/index.html"];
const ownPage = (url: string) => OWN_PAGES.includes(url) || url.startsWith("/api/company/apps/");

export function useStyledTool(url: string | undefined): { doc: string | null; ready: boolean } {
  const [st, setSt] = useState<{ url?: string; doc: string | null }>({ doc: null });
  useEffect(() => {
    if (!url || ownPage(url)) return;
    let live = true;
    fetch(url, { credentials: "omit" })
      .then((r) => (r.ok && /html/i.test(r.headers.get("content-type") ?? "") ? r.text() : null))
      .catch(() => null)
      .then((html) => {
        if (!live) return;
        const head = `<base href="${url.replace(/"/g, "&quot;")}"><style>${BASE_CSS}</style>`;
        setSt({ url, doc: html === null ? null : /<head[^>]*>/i.test(html) ? html.replace(/<head[^>]*>/i, (m) => m + head) : head + html });
      });
    return () => { live = false; };
  }, [url]);
  return url && ownPage(url) ? { doc: null, ready: true } : { doc: st.url === url ? st.doc : null, ready: st.url === url };
}
