# Apps get the company's data, sign-in and notes: what was shown

Overnight push 26. The agent builds a company app with only the kit (tables in the company database, who is using it, notes to Today and phones); the page has no storage, login or network of its own, and each app can reach only its own tables.

## Real model, three runs on GitHub (DeepSeek V4.1 Flash, five different asks, `scripts/app_proof.py`)

Asks: a purchase-order tracker, an install-crew board, a repair-request form that pings the owner, a driver truck-check checklist (each driver sees only their own rows), a parts price lookup. Each is asked for in plain words on its own fresh company box; a second model call plays the employee.

| Run | Apps passing every check | What the failures were |
|---|---|---|
| 1 (first push) | 0 of 5 on paper, but all 5 were built, passed the house checker, served their seed rows from the company database and landed in the library. Leak test 8 of 8 | My check for "read the guide" looked for the wrong words (all five had read it); one page threw a JavaScript error (`const` with no value, now refused by the checker); two pages scrolled sideways on a phone (a fixed-width rule is now refused and the guide says how); one page left its asker out |
| 2 | 2 of 5 (board, lookup). Leak test failed on the checklist only | The checklist had limited itself to roles that left out the person who asked for it, so that person could not open it (now the person who asked can always open it); the tracker's grade tripped on table cells that touch by design (grader fixed) |
| 3 (last) | 3 of 5 (tracker, board, lookup), each 55 of 55. **Leak test passed, all five apps** | Form 55 of 55 but the grade never sent its form, so the note was not checked; checklist 54 of 55 because the grade never ticked the boxes its button waits for |

After run 3 the grade was changed to send every form and tick every box, and re-run here on the two pages the model wrote in run 3 (saved in `repair-requests/` and `truck-check/`): both 55 of 55, and the form's note reached the owner's Today ("New repair request: ..."). That is NOT a fresh real-model run; it shows the grade, not the model, was what failed in run 3. Asked-first (the agent asking a round of questions before building) was 4 of 5 in run 3 and is reported, not required.

`run-log.md` is run 3's output. The leak test puts the five finished apps on one company box and checks: no app reads another's tables (every app was asked for every other app's table names), signed out nothing opens, a person added row is seen by everyone for the apps that share rows and only by that person and the administrator for the checklist (and the coworker cannot remove it), and a note sent by one person lands on the owner's Today and not on the sender's.

## Beyond the model runs

- `tests/company_apps.rs`: a real server, four people, one app: who is using it, rows stamped and kept apart per person, notes to a person, a role and the owner, an app cannot flood.
- `frontend/e2e/apps.mjs` (9 of 9): the real Ergon window in a real browser: apps open in the Library inside a locked frame, edits show up for a second person within seconds, a note lands on Today and the phone, and a hostile page that tries every way out of its frame (network, cookies, storage, the window around it, another app, another route, a forged name) gets nothing.
- `scripts/app-grade.mjs`: the grade every built app gets, in the real window, at desk and phone size in light and dark.

## Not proven

- Not on the Windows lab PC by screen yet (queued).
- Five asks on one model: a page-quality rate, not a guarantee. The checker and grade catch what a program can see; two defects reached the preview card before the checker learned them.
- A page's own bugs that only show with a person's real data are not covered; the app opens with example rows and the person sees the preview before saying yes.
- Notes need a person's phone to be set up to receive them.
