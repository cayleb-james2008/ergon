// phonekit.mjs: what the phone journeys share. A browser in phone mode, the wake-up a push service delivers, and what the
// phone then shows. Chrome has no push service in a test, so these stand in for exactly that and nothing after it.
export const cookieOf = async (ctx) => (await ctx.cookies()).map((c) => `${c.name}=${c.value}`).join("; ");

/** A new phone-sized browser. Its push manager hands over a subscription at a made-up push-service address. */
export async function mobile(desk, errs, opts = {}) {
  const ctx = await desk.browser().newContext({ viewport: { width: 390, height: 844 }, isMobile: true, hasTouch: true, ...opts });
  await ctx.addInitScript(() => {
    PushManager.prototype.getSubscription = async () => window.__sub || null;
    PushManager.prototype.subscribe = async function (o) {
      return (window.__sub = { endpoint: "https://push.example.test/send/phone-1", options: o, unsubscribe: async () => ((window.__sub = null), true) });
    };
  });
  const p = await ctx.newPage();
  p.on("pageerror", (e) => errs.push("pageerror " + e.message));
  p.on("response", (r) => { if (r.status() >= 400 && !(r.status() === 401 && r.url().includes("/api/"))) errs.push(`HTTP ${r.status()} ${r.url()}`); });
  return { ctx, p };
}

/** The empty push a push service delivers to a phone whose Ergon is closed. */
export async function wake(phone, base) {
  const page = await phone.newPage();
  const cdp = await phone.newCDPSession(page);
  await cdp.send("ServiceWorker.enable");
  const reg = await new Promise((res) => { cdp.on("ServiceWorker.workerRegistrationUpdated", (e) => e.registrations[0] && res(e.registrations[0])); setTimeout(() => res(null), 4000); });
  if (!reg) throw new Error("no service worker registered on the phone");
  await cdp.send("ServiceWorker.deliverPushMessage", { origin: new URL(base).origin, registrationId: reg.registrationId, data: "" });
  await page.close();
}

/** Every alert the phone is showing, once at least one is (or after `tries` looks). */
export async function shown(phone, tries = 30) {
  const worker = phone.serviceWorkers()[0];
  let out = [];
  for (let i = 0; i < tries && !out.length; i++) {
    await new Promise((r) => setTimeout(r, 300));
    out = await worker.evaluate(() => self.registration.getNotifications().then((ns) => ns.map((n) => ({ title: n.title, body: n.body, tag: n.tag, actions: n.actions.map((a) => a.action + ":" + a.title), decision: n.data?.decision }))));
  }
  return out;
}

/** Presses an action on the phone's first alert, as the person would on the lock screen. */
export const press = (phone, action) =>
  phone.serviceWorkers()[0].evaluate(async (a) => {
    const [note] = await self.registration.getNotifications();
    self.dispatchEvent(new NotificationEvent("notificationclick", { notification: note, action: a }));
  }, action);
