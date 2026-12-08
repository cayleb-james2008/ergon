import { useCallback, useEffect, useState } from "react";
import { BellRing, X } from "lucide-react";
import { toast } from "sonner";
import { Button } from "@/components/ui/button";
import { call } from "@/lib/api";
import { useMediaQuery } from "@/lib/useMediaQuery";

type Install = Event & { prompt: () => Promise<void> };

const bytesOf = (b64: string) => Uint8Array.from(atob(b64.replace(/-/g, "+").replace(/_/g, "/")), (c) => c.charCodeAt(0));
const standalone = () => window.matchMedia("(display-mode: standalone)").matches || (navigator as { standalone?: boolean }).standalone === true;
const onIos = () => /iPad|iPhone|iPod/.test(navigator.userAgent) || (navigator.platform === "MacIntel" && navigator.maxTouchPoints > 1);
const canAlert = () => window.isSecureContext && "serviceWorker" in navigator && "PushManager" in window && "Notification" in window;

/** Gives this phone an alert subscription: the service worker, the person's key, and the browser's own endpoint, saved with Ergon. */
async function subscribe(): Promise<boolean> {
  const reg = await navigator.serviceWorker.register("/sw.js");
  await navigator.serviceWorker.ready;
  const key = await call<{ key: string }>("/api/push/key");
  if (!key.ok) return false;
  const want = bytesOf(key.data.key);
  let sub = await reg.pushManager.getSubscription();
  if (sub && !new Uint8Array(sub.options.applicationServerKey ?? new ArrayBuffer(0)).every((b, i) => b === want[i])) {
    await sub.unsubscribe();
    sub = null;
  }
  sub ??= await reg.pushManager.subscribe({ userVisibleOnly: true, applicationServerKey: want });
  const saved = await call("/api/push/subscribe", { method: "POST", body: { channel: "web_push", endpoint: sub.endpoint, label: onIos() ? "iPhone" : "Phone" } });
  return saved.ok;
}

/**
 * On a phone, once signed in: one slim line that puts Ergon on the home screen and turns on alerts, so a yes can be given from the
 * lock screen. It goes away when alerts are on, or when dismissed. Nothing here shows on a computer.
 */
export function PhoneBanner() {
  const phone = useMediaQuery("(max-width: 639px)");
  const [hidden, setHidden] = useState(() => localStorage.getItem("ergon-phone-banner") === "off");
  const [on, setOn] = useState(false);
  const [add, setAdd] = useState<Install | null>(null);

  useEffect(() => {
    const ask = (e: Event) => { e.preventDefault(); setAdd(e as Install); };
    window.addEventListener("beforeinstallprompt", ask);
    window.addEventListener("appinstalled", () => setAdd(null));
    return () => window.removeEventListener("beforeinstallprompt", ask);
  }, []);

  // Alerts already allowed: keep this phone's subscription current, quietly.
  useEffect(() => {
    if (phone && canAlert() && Notification.permission === "granted") void subscribe().then(setOn).catch(() => undefined);
  }, [phone]);

  const turnOn = useCallback(async () => {
    try {
      if ((await Notification.requestPermission()) !== "granted") return toast.error("Alerts are blocked for Ergon in this phone's settings.");
      if (await subscribe()) { setOn(true); toast.success("Alerts are on."); }
      else toast.error("Could not turn on alerts.");
    } catch { toast.error("This phone could not turn on alerts."); }
  }, []);

  const ios = onIos() && !standalone();
  if (!phone || hidden || on || (!ios && (!canAlert() || Notification.permission === "denied"))) return null;
  const dismiss = () => { localStorage.setItem("ergon-phone-banner", "off"); setHidden(true); };

  return (
    <div role="region" aria-label="Phone alerts" data-testid="phone-banner" className="flex shrink-0 items-center gap-3 border-b border-hairline bg-board px-4 py-2.5 sm:hidden">
      <BellRing className="size-[18px] shrink-0 text-icon" strokeWidth={1.75} aria-hidden="true" />
      <p className="min-w-0 flex-1 text-sm text-ink">
        {ios ? "To get alerts, tap Share, then Add to Home Screen." : "Get an alert when something needs your yes."}
      </p>
      {!ios && add && <Button size="sm" variant="outline" onClick={() => void add.prompt()}>Add to home</Button>}
      {!ios && <Button size="sm" onClick={() => void turnOn()}>Turn on</Button>}
      <Button size="icon-sm" variant="ghost" aria-label="Dismiss" onClick={dismiss}><X strokeWidth={1.75} aria-hidden="true" /></Button>
    </div>
  );
}
