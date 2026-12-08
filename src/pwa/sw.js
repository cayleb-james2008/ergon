// Wakes when Ergon pushes an alert, asks Ergon what is waiting (the push itself carries nothing private), and shows it.
// A "Yes" or "Not now" on a plain yes/no question answers it from the notification; everything else opens Ergon.
self.addEventListener("install", () => self.skipWaiting());
self.addEventListener("activate", (e) => e.waitUntil(self.clients.claim()));
self.addEventListener("push", (e) => e.waitUntil(show()));
self.addEventListener("notificationclick", (e) => {
  e.notification.close();
  const { decision } = e.notification.data || {};
  const answer = { yes: "approve", no: "deny" }[e.action];
  e.waitUntil(decision && answer ? reply(decision, answer) : open());
});

async function show() {
  let alerts = [];
  try {
    const r = await fetch("/api/push/alerts", { credentials: "same-origin", cache: "no-store" });
    if (r.ok) alerts = (await r.json()).alerts || [];
  } catch (_) {}
  // Every push must show something, and a signed-out phone can only say there is something.
  if (!alerts.length) alerts = [{ id: "ergon", title: "Ergon", body: "Something is waiting for you." }];
  await Promise.all(alerts.map((a) => self.registration.showNotification(a.title, {
    body: a.body, tag: a.id, icon: "/pwa/icon-192.png", data: { decision: a.decision || "" },
    actions: a.decision ? [{ action: "yes", title: "Yes" }, { action: "no", title: "Not now" }] : [],
  })));
}

async function reply(id, verb) {
  let said = "";
  try {
    const r = await fetch(`/api/decisions/${encodeURIComponent(id)}/${verb}`, { method: "POST", credentials: "same-origin", headers: { "content-type": "application/json" }, body: "{}" });
    if (!r.ok) said = "That did not go through. Open Ergon to answer it.";
  } catch (_) { said = "That did not go through. Open Ergon to answer it."; }
  if (said) await self.registration.showNotification("Ergon", { body: said, tag: "ergon-" + id, icon: "/pwa/icon-192.png" });
}

async function open() {
  const here = await self.clients.matchAll({ type: "window", includeUncontrolled: true });
  const win = here.find((c) => "focus" in c);
  return win ? win.focus() : self.clients.openWindow("/");
}
