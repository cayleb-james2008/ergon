/* Ergon app kit: the few helpers every company app uses. No framework, no innerHTML: text goes in as text. */
(function () {
  const NS = "http://www.w3.org/2000/svg";
  // Line icons, 24x24 grid (stroke set by house.css). Add a name here once and every app can use it.
  const ICONS = {
    inbox: "M22 12h-6l-2 3h-4l-2-3H2M5.5 5h13l3.5 7v6a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2v-6z",
    check: "M20 6 9 17l-5-5", "check-circle": "M22 11.1V12a10 10 0 1 1-5.9-9.1M22 4 12 14l-3-3",
    clock: "M12 6v6l4 2M22 12a10 10 0 1 1-20 0 10 10 0 0 1 20 0", circle: "M22 12a10 10 0 1 1-20 0 10 10 0 0 1 20 0",
    users: "M16 21v-2a4 4 0 0 0-4-4H6a4 4 0 0 0-4 4v2M13 7a4 4 0 1 1-8 0 4 4 0 0 1 8 0M22 21v-2a4 4 0 0 0-3-3.9M16 3.1a4 4 0 0 1 0 7.8",
    user: "M19 21v-2a4 4 0 0 0-4-4H9a4 4 0 0 0-4 4v2M16 7a4 4 0 1 1-8 0 4 4 0 0 1 8 0",
    package: "M16.5 9.4 7.5 4.2M21 16V8a2 2 0 0 0-1-1.7l-7-4a2 2 0 0 0-2 0l-7 4A2 2 0 0 0 3 8v8a2 2 0 0 0 1 1.7l7 4a2 2 0 0 0 2 0l7-4a2 2 0 0 0 1-1.7zM3.3 7 12 12l8.7-5M12 22V12",
    truck: "M14 18V6a2 2 0 0 0-2-2H4a2 2 0 0 0-2 2v11h3M15 18h-4M14 9h4l4 4v4h-3M9 18a2 2 0 1 1-4 0 2 2 0 0 1 4 0M20 18a2 2 0 1 1-4 0 2 2 0 0 1 4 0",
    warehouse: "M22 8.4V20H2V8.4a2 2 0 0 1 1.2-1.8l8-3.6a2 2 0 0 1 1.6 0l8 3.6A2 2 0 0 1 22 8.4M6 20v-8h12v8M6 16h12",
    grid: "M3 3h7v7H3zM14 3h7v7h-7zM14 14h7v7h-7zM3 14h7v7H3z", list: "M8 6h13M8 12h13M8 18h13M3 6h.01M3 12h.01M3 18h.01",
    plus: "M5 12h14M12 5v14", x: "M18 6 6 18M6 6l12 12", trash: "M3 6h18M19 6l-1 14a2 2 0 0 1-2 2H8a2 2 0 0 1-2-2L5 6M8 6V4a2 2 0 0 1 2-2h4a2 2 0 0 1 2 2v2",
    search: "M21 21l-4.3-4.3M19 11a8 8 0 1 1-16 0 8 8 0 0 1 16 0", pencil: "M17 3a2.8 2.8 0 0 1 4 4L7.5 20.5 2 22l1.5-5.5z",
    alert: "M10.3 3.9 1.8 18a2 2 0 0 0 1.7 3h17a2 2 0 0 0 1.7-3L13.7 3.9a2 2 0 0 0-3.4 0M12 9v4M12 17h.01",
    file: "M14.5 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V7.5zM14 2v6h6M8 13h8M8 17h8",
    calendar: "M8 2v4M16 2v4M3 10h18M5 4h14a2 2 0 0 1 2 2v14a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V6a2 2 0 0 1 2-2",
    phone: "M22 16.9v3a2 2 0 0 1-2.2 2 19.8 19.8 0 0 1-8.6-3.1 19.5 19.5 0 0 1-6-6A19.8 19.8 0 0 1 2.1 4.2 2 2 0 0 1 4.1 2h3a2 2 0 0 1 2 1.7c.1 1 .4 1.9.7 2.8a2 2 0 0 1-.5 2.1L8 9.9a16 16 0 0 0 6 6l1.3-1.3a2 2 0 0 1 2.1-.4c.9.3 1.8.6 2.8.7a2 2 0 0 1 1.7 2z",
    mail: "M4 4h16a2 2 0 0 1 2 2v12a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2V6a2 2 0 0 1 2-2M22 7l-10 6L2 7",
    dollar: "M12 2v20M17 5H9.5a3.5 3.5 0 0 0 0 7h5a3.5 3.5 0 0 1 0 7H6", wrench: "M14.7 6.3a1 1 0 0 0 0 1.4l1.6 1.6a1 1 0 0 0 1.4 0l3.8-3.8a6 6 0 0 1-7.9 7.9l-6.9 6.9a2.1 2.1 0 0 1-3-3l6.9-6.9a6 6 0 0 1 7.9-7.9z",
    building: "M6 22V4a2 2 0 0 1 2-2h8a2 2 0 0 1 2 2v18zM6 12H4a2 2 0 0 0-2 2v6a2 2 0 0 0 2 2h2M18 9h2a2 2 0 0 1 2 2v9a2 2 0 0 1-2 2h-2M10 6h4M10 10h4M10 14h4M10 18h4",
    pin: "M20 10c0 6-8 12-8 12S4 16 4 10a8 8 0 0 1 16 0M15 10a3 3 0 1 1-6 0 3 3 0 0 1 6 0",
    clipboard: "M9 2h6a1 1 0 0 1 1 1v2a1 1 0 0 1-1 1H9a1 1 0 0 1-1-1V3a1 1 0 0 1 1-1M16 4h2a2 2 0 0 1 2 2v14a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2V6a2 2 0 0 1 2-2h2M9 12h6M9 16h6",
    pulse: "M19 14c1.5-1.5 3-3.2 3-5.5A5.5 5.5 0 0 0 16.5 3c-1.8 0-3 .5-4.5 2-1.5-1.5-2.7-2-4.5-2A5.5 5.5 0 0 0 2 8.5c0 2.3 1.5 4 3 5.5l7 7zM3.2 12h4l1.5-3 3 6 1.8-3h4",
    pause: "M6 4h4v16H6zM14 4h4v16h-4z", arrow: "M5 12h14M12 5l7 7-7 7",
  };
  // el(tag, "class" or {attrs}, ...children). A plain object among the children is also attributes, so el("option", "", { value: "a" }, "A") works too.
  const el = (t, a, ...kids) => {
    const e = document.createElement(t), set = (o) => { for (const k in o) {
      if (k === "class") e.className = o[k]; else if (k.startsWith("on")) e[k] = o[k]; else if (o[k] === true) e.setAttribute(k, ""); else if (o[k] !== false && o[k] != null) e.setAttribute(k, o[k]);
    } };
    if (typeof a === "string") e.className = a; else if (a) set(a);
    for (const c of kids.flat()) {
      if (c && typeof c === "object" && !c.nodeType) set(c); else if (c != null && c !== false) e.append(c.nodeType ? c : document.createTextNode(String(c)));
    }
    return e;
  };
  const icon = (n) => { const s = document.createElementNS(NS, "svg"); s.setAttribute("viewBox", "0 0 24 24"); s.setAttribute("class", "i"); s.setAttribute("aria-hidden", "true");
    const p = document.createElementNS(NS, "path"); p.setAttribute("d", ICONS[n] || ICONS.circle); s.append(p); return s; };
  const chip = (text, tone, n) => el("span", { class: "chip", "data-tone": tone }, n != null ? el("b", null, n) : null, text);
  const empty = (ic, title, text) => el("div", "empty", icon(ic), el("b", null, title), text ? el("span", null, text) : null);
  const heading = (ic, text, count) => el("h2", null, icon(ic), text, count != null ? el("span", "count", count) : null);
  const say = (m) => { const n = document.getElementById("msg"); if (n) n.textContent = m || ""; };
  // The page runs locked in: no network, no cookies. Everything it keeps or asks goes to the Ergon window around it,
  // which adds who is asking and which app this is, so a page can only ever reach its own tables.
  let seq = 0, mine = null, bad = false;
  const waiting = new Map();
  addEventListener("message", (e) => {
    const m = e.data, w = m && waiting.get(m.id);
    if (e.source !== parent || !w || m.ergonApp !== 1) return;
    waiting.delete(m.id); m.ok ? w.ok(m.data) : w.no(new Error(m.error || "That did not work."));
  });
  const ask = (op, args) => new Promise((ok, no) => {
    if (parent === window) return no(new Error("Open this app inside Ergon."));
    const id = ++seq; waiting.set(id, { ok, no }); parent.postMessage({ ergonApp: 1, id, op, args }, "*");
    setTimeout(() => waiting.delete(id) && no(new Error("Ergon did not answer.")), 20000);
  });
  const fail = (e) => { say(e.message); bad = true; throw e; };
  const me = () => (mine ??= ask("me"));
  const people = () => ask("people").then((r) => r.people);
  const notify = (text, to) => ask("notify", { text, to: to || "" }).catch(fail);
  // table(name): the app's records, kept in the company database. Rows carry id, _by (who added it), _by_name, _at (when).
  const caches = {};
  const table = (name) => {
    const done = (r) => { window.Ergon.redraw && window.Ergon.redraw(true); return r; };
    return {
      async list() { const c = caches[name], r = await ask("list", { table: name, have: c && c.rev }); if (!r.same) caches[name] = { rev: r.rev, rows: r.rows }; return caches[name].rows; },
      add: (rows) => ask("add", { table: name, rows: [].concat(rows) }).then(done, fail),
      set: (id, fields) => ask("set", { table: name, id, fields }).then(done, fail),
      remove: (id) => ask("remove", { table: name, id }).then(done, fail),
    };
  };
  // mount(render, ["jobs", "lines"]): draws render({ me, jobs: [rows], lines: [rows] }) into #app now and again whenever anyone changes a table (others' edits show within a few seconds).
  async function mount(render, names = [], ms = 4000) {
    const app = document.getElementById("app"); let last = "";
    // Someone else's change never redraws under a half-typed field; the page's own writes always do.
    // Rows that came with the app are examples: say so on top, with one button that clears them.
    const page = (d) => {
      const ex = names.flatMap((n) => (d[n] || []).filter((r) => r._example).map((r) => [n, r.id]));
      const view = render(d);
      if (!ex.length) return view;
      const clear = el("button", { class: "btn", onclick: () => Promise.all(ex.map(([t, id]) => ask("remove", { table: t, id }))).then(() => window.Ergon.redraw(true), fail) }, icon("trash"), "Clear examples");
      return el("div", null, el("div", "examples", el("span", null, "These rows are examples, so you can see how it works. Clear them when you start with your own."), clear), view);
    };
    const draw = (d, own) => { const s = JSON.stringify(d); if (s === last) return; if (!own && app.contains(document.activeElement) && /^(INPUT|TEXTAREA|SELECT)$/.test(document.activeElement.tagName) && document.activeElement.value) return; last = s; app.replaceChildren(page(d)); };
    const tick = async (own) => {
      try { const d = { me: await me() }; await Promise.all(names.map(async (n) => { d[n] = await table(n).list(); })); draw(d, own === true); if (bad) { bad = false; say(""); } } catch (e) { say(e.message); bad = true; }
    };
    window.Ergon.redraw = tick; await tick(); setInterval(tick, ms);
  }
  window.Ergon = { el, icon, chip, empty, heading, say, me, people, table, notify, mount };
})();
