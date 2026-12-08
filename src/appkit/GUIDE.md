# Building a company app (Ergon house style)

A company app is ONE html page that the whole company opens inside Ergon (right panel), with its records in company-database tables. You write the page; the house style and kit do the rest.

The tool is always `company_app`; the app's name goes in args.name (never call the app's name as a tool).

## Page skeleton (always start from this)
```
<!doctype html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><title>NAME</title>
<link rel="stylesheet" href="/api/company/appkit/house.css"><script src="/api/company/appkit/kit.js"></script></head>
<body><main class="page"><div class="head"><div><h1>NAME</h1><p class="sub">One sentence: what this shows and who changes it.</p></div><div class="tools">…buttons…</div></div>
<div id="app"></div><p id="msg" class="msg" role="status"></p></main><script>…</script></body></html>
```
`.page.narrow` = one 820px reading column (forms, portals). Plain `.page` = 1120px (boards, grids).

## Data, who is using it, notes: the kit does it (never build login, storage or messaging yourself)
The page runs locked in: no network, no cookies, no storage of its own. Ergon gives it everything through the kit.
- **Tables.** Records people add and change (jobs, requests, checklist ticks, price lines) live in company-database tables: `const jobs = table("jobs");` then `await jobs.add({ line: "A", title: "Pour", status: "open" })` (an array adds several), `await jobs.set(id, { status: "done" })` (null removes a field), `await jobs.remove(id)`. Each row comes back as `{ id, ...your fields, _by, _by_name, _at }`: `_by_name` is who added it, `_at` is when (milliseconds). Ids are made for you; never make your own. Plain words for `status` values from a fixed list, ISO dates (`2026-12-07`), numbers as numbers. Up to 5,000 rows per table, 20 tables.
- **Who is using it.** `const me = await Ergon.me()` gives `{ id, name, role, admin }`; `await Ergon.people()` gives everyone as `[{ id, name, role }]` (for "assigned to" lists). The first screen never asks anyone to sign in or type their name: they are already known.
- **Notes.** `await notify("Job 112 is on hold.", "pm")` puts a note on that person's Today and wakes their phone. The second argument is a person's `id`, a role (`admin`, `pm`, `ae`, `office`, `installer`, `member`: everyone with it) or left out for the app's owner (a role nobody holds yet simply reaches no one). One short plain sentence; send one only when someone has something to do or know (a request came in, a job went on hold, everything is done), never on every click.
- **Draw.** `Ergon.mount(render, ["jobs"])` draws `render(data)` into #app now and again whenever anyone changes those tables; `data` is `{ me, jobs: [rows] }`. `render` returns one element and never reads anything else. Writes redraw by themselves. A fixed list of places (lines, crews, days) is just a constant in your code and always shows, even with no rows.
- **Seed.** You MUST pass `seed` to build: `{ "jobs": [ {...}, {...} ] }`, one key per table, 6 to 15 example rows each so the first screen is full. Ergon marks these rows as examples with a "Clear examples" button, so never pass them off as real: use the names, vendors, tools and statuses the person told you; for anything they did not give, use plain generic labels ("Customer 1", "Pallet of tiles"), never an invented person name, and no dates or weekdays you made up (leave a date empty). Never leave the person's own name or a test name in it. The page must still work with empty tables.
- **Who sees what.** Ask the person (inside your questions) only if it matters: should everyone who opens it see everyone's rows (a board, a schedule, prices: leave `rows` out), or should each person see only what they added (a personal checklist, timesheets, requests: build with `rows: "own"`; administrators still see all)? Is it for some roles only (build with `roles: ["office", "pm"]`)? Say what you chose in your reply.

## Changing an app's records yourself
When the person asks you to correct or fill an existing app's rows: `company_app {"action": "rows", "name": "Job board", "table": "jobs", "add": [{...}], "set": [{"id": "...", "status": "done"}], "remove": ["id"]}`. To read them: `query_company_db` with table "apps" and query the app's name.

## Make it robust (the checks that failed most often)
- Every table you draw from is in the `mount` list; `data.jobs` is always an array, so `render` never needs to guard it.
- A row can hold a status, place or value you did not expect (another tool or person added it): look values up with a fallback (`(STATUS[r.status] || [])[1] || ""`) and show what the row says, never crash on it.
- On a phone (390px wide) nothing may be wider than the screen: no fixed width over 360px. A grid of crews by days or any wide table goes in `.tablewrap` (it scrolls inside its own box), or one `.box` per crew with its days listed inside. Put a label and its value on separate lines or with a gap, never run together.
- `const` always has a value where it is declared (`let rows;` for one you fill in later); one such slip blanks the whole page.
- Keep the main action visible on the first screen (check out, mark done, add): never behind a "Show all" toggle. Every list you show is a real list of rows.
- Header of a box that holds only a form still gets padding: put the form inside `.rows > .row` or use `.box > .form`.
- Add `aria-label` to every control that has no visible words (icons, selects without a label).
- Do not call `fetch`, `localStorage`, `postMessage` or open anything: the checker refuses them and they cannot work.

## Kit (window.Ergon)
The helpers are NOT global. Start your script with `const { el, icon, chip, empty, heading, say, table, notify, mount } = Ergon;` (only the ones you use) or write `Ergon.el(...)`. The checker refuses a page that calls one without this.
`el(tag, classOrAttrs, ...children)` builds elements (text is always text, never HTML). `icon(name)`: inbox check check-circle clock circle users user package truck warehouse grid list plus x trash search pencil alert file calendar phone mail dollar wrench building pin clipboard pulse pause arrow. `chip(text, tone, count)` tone = ok | warn | bad | info | "". `empty(icon, title, line)`. `heading(icon, text, count)`. `say(message)` writes to #msg.

## House classes (use these, write almost no CSS)
- Header: `.head` (h1 + `.sub`, `.tools` on the right). Section: `.section` with `heading()`.
- `.chips` row of live `chip()`s on top (for example 3 open, 1 on hold). Never big number cards showing zeros.
- A filter the person picks: `el("button", { class: "chip", "aria-pressed": String(on), onclick })`; the house style draws the picked one. Never a solid status color as a background (the checker refuses it).
- Boxed grid for places or groups of things (lines, bays, crews, stages): `.grid` of `section.box` each with `header` (h3 + icon + count chip), `.rows` of `.row`, optional `footer`. Add `.attn` to a box that needs someone.
- One divided list for rows of one kind: `ul.list` of `li`, each starting with a state icon, `.main` (b title + small detail) and `.end` (controls). Cards (`.card`) only where each has its own buttons.
- Tables only for 5+ columns of numbers: `.tablewrap > table`.
- Forms: `.field` (label + input), or `.form` for one inline add row. Primary action `button.primary` (one per screen), others `.btn`, small quiet `.btn.quiet.icon` with an aria-label.
- Empty state: `empty()` that says what will appear. Never a blank box.

## Keep it short
- The add form comes first: one per screen, at the top above the chips and lists so it is in view without scrolling on a phone (a select for the crew or day inside it), never one form per box or row. Give it a heading only through `heading(icon, text)` (every h2 has an icon; a bare `el("h2", ...)` fails the grade), or no heading and let the placeholders say it. Many empty boxes (days, lines) show one quiet line ("Nothing scheduled"), not a big empty state each; keep the big `empty()` for the whole screen.
- A week by crews is a `.grid` of day boxes (5 columns on a desk) or one box per crew with its days as rows. Whatever the shape, the phone view stays under about 4 screens tall (the grader allows 5) with the example data.

## Taste rules (the checker enforces the ones marked *)
1. Body 15px, nothing under 12px*. Titles 26, section 16 full-ink, icon beside every section heading.
2. Colors only through variables (`var(--ink)`, `var(--ok)`…); no hex, rgb or hsl in your CSS*. Fonts only the house font; no font-family*. Mono only for ids.
3. Plain words: "On hold", not "HOLD_STATUS". No developer words, no "dashboard", "pulse", "center stage".
4. Every input, select, textarea and icon-only button has an aria-label or label*. Focus outlines stay.
5. Never alert/confirm/prompt*, innerHTML*, eval*, external links or scripts*. Deleting something removes it only; it is already kept in history by the box.
6. Works at 390px wide (grid collapses to one column on its own) and in dark mode (colors from variables only).
7. One reading order: what needs me, what is running, what is done.
8. Show who and when only where it matters, and dates as dates (`toLocaleDateString(undefined,{month:"short",day:"numeric"})`), never a time of 12:00:00 AM. Row actions are bordered `.btn`s (status changes, check in); only small icon-only buttons are `.quiet`. A `.box` that is only a form puts the `.form` straight inside it.

## Build recipe (follow in order, don't skip)
1. Interview (the first build is refused until you have asked and they have answered: ask in your reply, once, then build when they answer): ask the person at most 3 plain questions (who uses it, what do they decide from it, what does today's tool/sheet look like). If they gave a sheet or file, read it first (import with `import_records` if it is company data).
2. Spec in 5 lines: purpose, the one question the first screen answers, records and fields, who edits what, what "done" looks like.
3. Tables: one per kind of record, with the fields each row has; write the seed. Decide who sees what.
4. Page: skeleton + patterns; chips on top, then the grid or list.
5. Check your page against the person's own words: every action they asked for (move, mark, add, filter) exists as a control, and the example data uses their real names. Then `company_app build` with name, description, html, seed (and `rows`/`roles` when it should be limited). The checker returns problems; fix every one and build again until `ok`.
6. Look at what you built: `company_app` build returns a preview link and a readable outline of the first screen; check it answers the person's question.
7. The person sees a "Would this help?" card with the preview; approve = it is shared in the company library.
8. After approval, update it only with `company_app build` again with the same name (version goes up).
