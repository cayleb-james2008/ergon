import { useEffect, useRef, useState } from "react";
import { Smartphone } from "lucide-react";
import { toast } from "sonner";
import { encode } from "uqr";
import { Button } from "@/components/ui/button";
import { call } from "@/lib/api";

/** A QR code for a link. Dark on white with its own quiet border, so any phone camera reads it in light or dark theme. */
export function QrCode({ text, label }: { text: string; label: string }) {
  const { data, size } = encode(text, { ecc: "M", border: 0 });
  const quiet = 3;
  const path = data.flatMap((row, y) => row.map((on, x) => (on ? `M${x + quiet} ${y + quiet}h1v1h-1z` : ""))).join("");
  const side = size + quiet * 2;
  return (
    <svg role="img" aria-label={label} viewBox={`0 0 ${side} ${side}`} shapeRendering="crispEdges" className="size-44 rounded-lg bg-white" data-testid="phone-qr" data-link={text}>
      <path d={path} fill="#000" />
    </svg>
  );
}

/**
 * "Put Ergon on your phone": one code to scan. For a signed-in person the code signs their own phone in (once, within ten
 * minutes); on a computer with no accounts it is just the address to open.
 */
export function PhoneCode({ urls, signedIn }: { urls: string[]; signedIn: boolean }) {
  const [code, setCode] = useState<{ link: string; until: number } | null>(null);
  const [busy, setBusy] = useState(false);
  const shown = useRef<HTMLDivElement>(null);

  // The code opens inside a scrolling window: bring all of it into view, never leave its bottom cut off.
  useEffect(() => {
    if (code) shown.current?.scrollIntoView({ block: "nearest", behavior: "smooth" });
  }, [code]);

  // A code that is no longer good is taken off the screen, not left to fail at the phone.
  useEffect(() => {
    if (!code?.until) return;
    const t = setTimeout(() => setCode(null), Math.max(0, code.until - Date.now()));
    return () => clearTimeout(t);
  }, [code]);

  const show = async () => {
    const base = (urls[0] ?? window.location.origin).replace(/\/$/, "");
    if (!signedIn) return setCode({ link: base, until: 0 });
    setBusy(true);
    const r = await call<{ token: string | null; expires_at_ms: number; public_url?: string | null }>("/api/auth/phone-link", { method: "POST", body: {} });
    setBusy(false);
    if (!r.ok) return toast.error(r.error || "Could not make a code.");
    const at = (r.data.public_url || base).replace(/\/$/, "");
    setCode({ link: r.data.token ? `${at}/#invite=${r.data.token}` : at, until: r.data.token ? r.data.expires_at_ms : 0 });
  };

  // Already on a phone or tablet: the code is for another device, so nothing is offered here.
  if (window.matchMedia("(pointer: coarse)").matches) return null;
  return (
    <div className="flex flex-col gap-3 border-t border-hairline pt-3" data-testid="phone-code">
      <div className="flex items-center justify-between gap-3">
        <div className="flex min-w-0 flex-col gap-0.5">
          <h3 className="flex items-center gap-2 text-ui font-medium text-ink">
            <Smartphone className="size-[18px] text-icon" strokeWidth={1.75} aria-hidden="true" />
            Put Ergon on your phone
          </h3>
          <p className="text-sm text-ink-2">{code ? "Point your phone's camera at the code." : "Scan a code and Ergon opens on your phone, signed in."}</p>
        </div>
        <Button size="sm" variant={code ? "outline" : "default"} loading={busy} onClick={() => void show()}>
          {code ? "New code" : "Show code"}
        </Button>
      </div>
      {code && (
        <div ref={shown} className="flex flex-col items-center gap-2">
          <QrCode text={code.link} label="Code to scan with your phone's camera" />
          <p className="text-xs text-ink-2">{code.until ? "Works once, for 10 minutes." : <span className="break-all">{code.link}</span>}</p>
        </div>
      )}
      <details className="text-sm text-ink-2">
        <summary className="min-h-8 cursor-pointer font-medium text-ink">Phone can&rsquo;t open it?</summary>
        <ol className="mt-1 flex list-decimal flex-col gap-1 pl-5">
          <li>If your company uses a private network, install the Tailscale app on your phone and open it.</li>
          <li>Ask Ergon here: &ldquo;add my phone&rdquo;. It walks you through the rest.</li>
          <li>Press New code and scan again.</li>
        </ol>
      </details>
    </div>
  );
}
