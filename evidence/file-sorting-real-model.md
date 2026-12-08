# Company files sort themselves: real model and real screens

Made-up company ("Oakline" style data), real server, real standing duty, real model through OpenCode Go (DeepSeek V4.1 Flash). Nothing here is real company data.

## What was run

`tests/filing_real_model.rs` (ignored by default, run by hand with a key file):

    ERGON_REAL_MODEL_KEY_FILE=<key file> cargo test --test filing_real_model -- --ignored --nocapture

It fills a fresh company box with 46 badly named files (`Copy of Book1.csv`, `scan-0007.txt`, `Payment_receipt_Oct.txt`, certificates, drawings, emails) and 8 old tables (`payroll-export`, `quotes-2022`, `po-history`, ...), plus one role-limited payroll file, then lets the filing duty do its work and compares every answer with the category a person would pick.

## Result (three runs, Dec 7, from the desktop)

- 53 of 53 scored items filed where a person would put them, in each of the three runs. The bar the test enforces is 88%.
- Nothing was left unfiled in any run.
- The role-limited payroll file was judged by its name alone (its words were never sent) and still landed under People & HR.
- 51 to 68 seconds to file all 54 items (ten items per model call).

## Failure behaviour (stub model, `tests/filing.rs`)

- Every new file or table gets its place by name at once, before the model is asked, so nothing waits under "Just added" while the model is busy; the model's answer then replaces it.
- Model down: everything is filed by name at once (under 8 calls for 25 files), and filed again by the model on a later pass.
- Garbled reply, or an answer in plain sentences instead of the list: that batch stays filed by name and is tried again, at most three times, then left.
- A file saved by an agent with a category named by the person goes straight under it.
- A person's own pick is never overwritten; "Let Ergon decide" hands the file back.
- Installers and members cannot move tables, and the `[import:...]` note about a table is only readable by people who manage clients.

## Removing a file is undoable

Removing a company file asks nothing. A toast offers Undo; for 30 days the file waits under "Recently removed" (collapsed, at the bottom of the Files screen) with a Put back button, and the agent can list (`list` with category "removed") and `restore` it. It comes back with its saver, who sees it and its category; if its name was used meanwhile it returns as "name (restored)". Only the saver and admins see or restore it. Proof: `tests/shared_files.rs` (routes and agent tool, role limits, name reuse) and `frontend/e2e/files.mjs` (no question asked, one-click undo, list starts closed, put back, sizes and contrast). Agent restore on a plain request with the real model is checked in the lab by-screen pass.

## By-screen (browser, `frontend/e2e/files.mjs`, 12 of 12 pass)

Desktop, phone and dark: groups appear without anyone choosing, a table reads as a table, the move menu marks the current category and works by keyboard, a long group shows twelve rows and "Show all 16" opens the rest, search finds by file name and by category name without a false "Nothing matches", all touch targets at least 44 px, no clipped text, no page errors. Screenshots are produced in `frontend/e2e/.out/files/`.

A first by-screen pass found the issues fixed in the second round (AI-down filing, move menu, groups closing, false "Nothing matches", import note leaking table names to installers and members, long names). A second pass (40 messy names at once, 39 of 39 right; AI cut off mid-run; installer and member accounts; two people moving one file; delete while sorting; phone and dark) found no high problems, one medium and seven low ones, all fixed afterwards: the move menu now shows all 12 categories and "Let Ergon decide" without scrolling, a slow or busy AI no longer leaves files under "Just added", an AI answer in sentences is given up on after three tries, long names show their ending on a phone, one "nothing found" box, the keyboard keeps its place after a move, saving a file from chat honours the category asked for, and the import answer no longer says everyone's agent can search a table.

## Not proven

- A Windows by-screen pass of the final build (the passes so far ran the same app in a Linux browser), and any real company's files (only made-up ones were used).
- Scanned PDFs and photos are filed by name and extension only, as no text is read from them.
