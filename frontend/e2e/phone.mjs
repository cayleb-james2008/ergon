// phone.mjs: a phone in one scan, in a real browser against the shipped binary and a scripted model.
// Pat opens Settings on a computer and shows the code; a second browser in phone mode opens the code's link, taps once and is
// signed in; the phone puts Ergon on its home screen and turns on alerts; the agent asks for a yes, the phone is woken with
// Ergon closed, shows the question, and a Yes from the alert answers it. Screenshots: .out/phone.
// Chrome has no push service in a test, so the one thing stood in for is the push itself: the browser is handed the empty wake-up
// a push service would deliver, and everything after that (the service worker, the sign-in cookie, the server) is real.
import { report } from "./fixture.mjs";
import { company } from "./company.mjs";
import { cookieOf, mobile as phoneIn, press, shown, wake } from "./phonekit.mjs";

const { BASE, stop, errs, checks, step, open, shot } = await company("phone");
const PAT = ["pat", "Pat-Password-2026!"];
const api = (path, init) => fetch(BASE + path.replace(/^\//, ""), init);
const IPHONE = "Mozilla/5.0 (iPhone; CPU iPhone OS 17_5 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/17.5 Mobile/15E148 Safari/604.1";
try {
  // Day one: the owner exists and Pat has a login.
  const setup = await api("/api/auth/setup", { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify({ username: "owner", password: "Owner-Password-2026!", display_name: "Olivia Owner" }) });
  const ownerCookie = setup.headers.get("set-cookie").split(";")[0];
  await api("/api/auth/users", { method: "POST", headers: { "content-type": "application/json", cookie: ownerCookie }, body: JSON.stringify({ username: PAT[0], password: PAT[1], role: "member", display_name: "Pat Lee" }) });

  // ---- The computer: show the code ----
  const { ctx: desk, p: d } = await open();
  let link = "";
  await step("on the computer, Settings shows one code for the phone and it opens Ergon at the company address", async () => {
    await d.goto(BASE);
    await d.waitForSelector("#auth-user", { timeout: 15000 });
    await d.fill("#auth-user", PAT[0]);
    await d.fill("#auth-pass", PAT[1]);
    await d.getByRole("button", { name: "Sign in", exact: true }).click();
    await d.waitForSelector("#today-view h1", { timeout: 15000 });
    await d.getByText("Settings", { exact: true }).first().click();
    const box = d.getByTestId("phone-code");
    await box.waitFor({ timeout: 8000 });
    await shot(d, "01-computer-before-code");
    await box.getByRole("button", { name: "Show code" }).click();
    await d.getByTestId("phone-qr").waitFor({ timeout: 8000 });
    link = await d.getByTestId("phone-qr").getAttribute("data-link");
    await shot(d, "02-computer-code");
    const words = await box.innerText();
    return { pass: link.startsWith(BASE) && /#invite=[\w-]{20,}$/.test(link) && /Works once, for 10 minutes/.test(words), detail: link.slice(0, 40) + " " + words.replace(/\n/g, " | ") };
  });

  // ---- The phone: scan, tap, in ----
  const mobile = (opts) => phoneIn(desk, errs, opts);
  const { ctx: phone, p: ph } = await mobile();
  await step("the phone scans the code: one tap and it is signed in as Pat, in under 30 seconds", async () => {
    const t0 = Date.now();
    await ph.goto(link);
    await ph.getByRole("button", { name: "Open Ergon" }).waitFor({ timeout: 15000 });
    const hello = await ph.locator("main").innerText();
    await shot(ph, "03-phone-scanned");
    await ph.getByRole("button", { name: "Open Ergon" }).click();
    await ph.getByRole("navigation", { name: "Places" }).waitFor({ timeout: 15000 });
    const secs = (Date.now() - t0) / 1000;
    const me = await ph.evaluate(() => fetch("/api/auth/me").then((r) => r.json()));
    await shot(ph, "04-phone-signed-in");
    return { pass: secs < 30 && me.user?.username === "pat" && /Welcome, Pat/.test(hello), detail: `${secs.toFixed(1)} s, ${me.user?.username}` };
  });

  await step("the code works once: the same link on another phone says it is used", async () => {
    const { ctx, p } = await mobile();
    await p.goto(link);
    await p.getByText(/already used or has run out/i).waitFor({ timeout: 10000 }).catch(() => {});
    const seen = await p.locator("body").innerText();
    await ctx.close();
    return { pass: !/Welcome, Pat/.test(seen) && /expired|already used|Sign in/i.test(seen), detail: seen.replace(/\n/g, " ").slice(0, 80) };
  });

  await step("the app can sit on the home screen: a manifest with icons, and a service worker Chrome accepts", async () => {
    const m = await ph.evaluate(async () => {
      const href = document.querySelector('link[rel="manifest"]')?.href;
      const man = href ? await fetch(href).then((r) => r.json()) : null;
      const icons = man ? await Promise.all(man.icons.map((i) => fetch(i.src).then((r) => r.ok))) : [];
      return { man, icons, apple: !!document.querySelector('link[rel="apple-touch-icon"]'), secure: isSecureContext };
    });
    return { pass: m.secure && m.man?.display === "standalone" && m.icons.length === 3 && m.icons.every(Boolean) && m.apple, detail: JSON.stringify({ d: m.man?.display, icons: m.icons, apple: m.apple }) };
  });

  await step("a slim banner on the phone offers alerts; one tap turns them on and the banner goes", async () => {
    const banner = ph.getByTestId("phone-banner");
    await banner.waitFor({ timeout: 8000 });
    await shot(ph, "05-phone-banner");
    const said = await banner.innerText();
    // The phone asks the person; here the answer is yes.
    await phone.grantPermissions(["notifications"], { origin: new URL(BASE).origin });
    await banner.getByRole("button", { name: "Turn on" }).click();
    await banner.waitFor({ state: "detached", timeout: 15000 });
    const subs = await ph.evaluate(() => fetch("/api/push/subscriptions").then((r) => r.json()));
    const sw = await ph.evaluate(async () => (await navigator.serviceWorker.ready).active?.scriptURL);
    await shot(ph, "06-phone-alerts-on");
    return { pass: /alert/i.test(said) && subs.subscriptions.some((s) => s.endpoint.includes("phone-1")) && sw.endsWith("/sw.js"), detail: `${said.replace(/\n/g, " ")} | ${subs.subscriptions.length} sub | ${sw}` };
  });

  // ---- The agent asks for a yes; the phone is closed ----
  let decision = "";
  await step("an agent run asks for a yes and the question is waiting on the server for the phone", async () => {
    await d.getByRole("button", { name: "Close" }).first().click().catch(() => d.keyboard.press("Escape"));
    await d.getByRole("button", { name: "Chat", exact: true }).first().click().catch(() => {});
    await d.waitForSelector("#composer-input", { timeout: 15000 });
    await d.locator("#composer-input").fill("Put together the quote for Harbor Dental, 12 task chairs");
    await d.locator("#composer-input").press("Enter");
    const cookie = await cookieOf(phone);
    let alerts = [];
    for (let i = 0; i < 40 && !alerts.length; i++) {
      await new Promise((r) => setTimeout(r, 500));
      alerts = (await api("/api/push/alerts", { headers: { cookie } }).then((r) => r.json())).alerts ?? [];
    }
    decision = alerts[0]?.decision ?? "";
    return { pass: alerts.length === 1 && /Harbor Dental the quote for 12 task chairs/.test(alerts[0].body) && !!decision, detail: JSON.stringify(alerts) };
  });

  await step("with Ergon closed, the push wakes the phone and it shows the question with Yes and Not now", async () => {
    await ph.close();
    await wake(phone, BASE);
    const list = await shown(phone);
    return { pass: list.length === 1 && list[0].decision === decision && list[0].actions.join() === "yes:Yes,no:Not now" && /Harbor Dental/.test(list[0].body), detail: JSON.stringify(list) };
  });

  await step("Yes on the alert answers the question, the same as in the app", async () => {
    await press(phone, "yes");
    const cookie = await cookieOf(phone);
    let status = "";
    for (let i = 0; i < 30 && status !== "approved"; i++) {
      await new Promise((r) => setTimeout(r, 300));
      const all = (await api("/api/decisions", { headers: { cookie } }).then((r) => r.json())).decisions ?? [];
      status = all.find((x) => x.id === decision)?.status ?? "";
    }
    const left = await phone.serviceWorkers()[0].evaluate(() => self.registration.getNotifications().then((n) => n.length));
    return { pass: status === "approved" && left === 0, detail: `decision ${status}, ${left} alerts left` };
  });

  await step("a phone that has signed out is woken with a plain 'something is waiting', never a question", async () => {
    await phone.clearCookies();
    const worker = phone.serviceWorkers()[0];
    await worker.evaluate(() => self.dispatchEvent(new PushEvent("push")));
    let bodies = [];
    for (let i = 0; i < 20 && !bodies.length; i++) {
      await new Promise((r) => setTimeout(r, 300));
      bodies = await worker.evaluate(() => self.registration.getNotifications().then((ns) => ns.map((n) => n.body)));
    }
    return { pass: bodies.length === 1 && /Something is waiting/.test(bodies[0]), detail: JSON.stringify(bodies) };
  });
  await phone.close();

  await step("an iPhone's browser tab is told to add Ergon to the Home Screen first (alerts need that on iOS)", async () => {
    const { ctx, p } = await mobile({ userAgent: IPHONE });
    const cookie = await cookieOf(d.context());
    const mint = await api("/api/auth/phone-link", { method: "POST", headers: { cookie, "content-type": "application/json" }, body: "{}" }).then((r) => r.json());
    await p.goto(`${BASE}#invite=${mint.token}`);
    await p.getByRole("button", { name: "Open Ergon" }).click();
    const banner = p.getByTestId("phone-banner");
    await banner.waitFor({ timeout: 10000 });
    const said = await banner.innerText();
    const buttons = await banner.getByRole("button").allInnerTexts();
    await shot(p, "07-iphone-banner");
    await ctx.close();
    return { pass: /Add to Home Screen/.test(said) && !buttons.includes("Turn on"), detail: said.replace(/\n/g, " ") + " | " + buttons.join(",") };
  });

  await step("the banner can be dismissed and stays away", async () => {
    const { ctx, p } = await mobile();
    const cookie = await cookieOf(d.context());
    const mint = await api("/api/auth/phone-link", { method: "POST", headers: { cookie, "content-type": "application/json" }, body: "{}" }).then((r) => r.json());
    await p.goto(`${BASE}#invite=${mint.token}`);
    await p.getByRole("button", { name: "Open Ergon" }).click();
    await p.getByTestId("phone-banner").getByRole("button", { name: "Dismiss" }).click();
    await p.reload();
    await p.getByRole("navigation", { name: "Places" }).waitFor({ timeout: 15000 });
    await p.waitForTimeout(500);
    const back = await p.getByTestId("phone-banner").count();
    await ctx.close();
    return { pass: back === 0, detail: `banner after reload: ${back}` };
  });

  await step("no page errors and no unexpected 4xx/5xx the whole time", async () => ({ pass: errs.length === 0, detail: errs.slice(0, 4).join(" | ") }));
  await desk.close();
} finally {
  await stop();
}
report("phone", checks);
