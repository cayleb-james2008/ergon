# Building a company app (Ergon house style)

A company app is ONE html page that the whole company opens inside Ergon (right panel), with its data in one shared JSON document. You write the page; the house style and kit do the rest.

The tool is always `company_app`; the app's name goes in args.name (never call the app's name as a tool).

## Page skeleton (always start from this)
```
<!doctype html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><title>NAME</title>
<link rel="stylesheet" href="/api/company/appkit/house.css"><script src="/api/company/appkit/kit.js"></script></head>
<body><main class="page"><div class="head"><div><h1>NAME</h1><p class="sub">One sentence: what this shows and who changes it.</p></div><div class="tools">…buttons…</div></div>
<div id="app"></div><p id="msg" class="msg" role="status"></p></main><script>…</script></body></html>
```
`.page.narrow` = one 820px reading column (forms, portals). Plain `.page` = 1120px (boards, grids).

## Data (the "model")
- The whole app state is ONE JSON object, e.g. `{"lines":["A","B"],"jobs":[{"id":"…","line":"A","title":"…","status":"open"}]}`. Flat arrays of records with a string `id` (use `crypto.randomUUID()`), plain-word `status` values from a fixed list, ISO dates (`2026-12-07`). No nesting deeper than 2. Under ~500 KB.
- You MUST pass `seed` to build: example data (6 to 15 records) so the first screen is full. Use the real names, vendors, tools, customers and statuses the person told you; only invent a value they did not give, and keep it plainly generic. Never leave the person's own name or a test name in it. The page must still work with empty arrays.
- `Ergon.mount(render)` draws `render(data)` into #app now and again when anyone changes the data. `render` returns one element and never reads the network itself.
- `await Ergon.save(d => { d.jobs.push({...}); })` changes the LATEST data safely when two people edit at once (it re-applies your change). Then call `Ergon.redraw()`. Never save the whole old copy back.

## Make it robust (the checks that failed most often)
- The data can be missing a list. Start `render` and every `save` change with `d.items ??= [];` for each list you use. Never assume the seed had it.
- A grid of fixed places (crews, days, lines) is built from a list in your code and always shows, even with no records; only the records inside are empty.
- Keep the main action visible on the first screen (check out, mark done, add): never behind a "Show all" toggle. Every list you show is a real list of rows.
- Header of a box that holds only a form still gets padding: put the form inside `.rows > .row` or use `.box > .form`.
- Add `aria-label` to every control that has no visible words (icons, selects without a label).

## Kit (window.Ergon)
The helpers are NOT global. Start your script with `const { el, icon, chip, empty, heading, say, save, mount } = Ergon;` (only the ones you use) or write `Ergon.el(...)`. The checker refuses a page that calls one without this.
`el(tag, classOrAttrs, ...children)` builds elements (text is always text, never HTML). `icon(name)`: inbox check check-circle clock circle users user package truck warehouse grid list plus x trash search pencil alert file calendar phone mail dollar wrench building pin clipboard pulse pause arrow. `chip(text, tone, count)` tone = ok | warn | bad | info | "". `empty(icon, title, line)`. `heading(icon, text, count)`. `say(message)` writes to #msg.

## House classes (use these, write almost no CSS)
- Header: `.head` (h1 + `.sub`, `.tools` on the right). Section: `.section` with `heading()`.
- `.chips` row of live `chip()`s on top (for example 3 open, 1 on hold). Never big number cards showing zeros.
- Boxed grid for places or groups of things (lines, bays, crews, stages): `.grid` of `section.box` each with `header` (h3 + icon + count chip), `.rows` of `.row`, optional `footer`. Add `.attn` to a box that needs someone.
- One divided list for rows of one kind: `ul.list` of `li`, each starting with a state icon, `.main` (b title + small detail) and `.end` (controls). Cards (`.card`) only where each has its own buttons.
- Tables only for 5+ columns of numbers: `.tablewrap > table`.
- Forms: `.field` (label + input), or `.form` for one inline add row. Primary action `button.primary` (one per screen), others `.btn`, small quiet `.btn.quiet.icon` with an aria-label.
- Empty state: `empty()` that says what will appear. Never a blank box.

## Keep it short
- One add form per screen (a select for the crew or day inside it), never one form per box or row. Many empty boxes (days, lines) show one quiet line ("Nothing scheduled"), not a big empty state each; keep the big `empty()` for the whole screen.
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
3. Data model: the JSON shape above; write the seed.
4. Page: skeleton + patterns; chips on top, then the grid or list.
5. Check your page against the person's own words: every action they asked for (move, mark, add, filter) exists as a control, and the example data uses their real names. Then `company_app build` with name, description, html, seed. The checker returns problems; fix every one and build again until `ok`.
6. Look at what you built: `company_app` build returns a preview link and a readable outline of the first screen; check it answers the person's question.
7. The person sees a "Would this help?" card with the preview; approve = it is shared in the company library.
8. After approval, update it only with `company_app build` again with the same name (version goes up).
