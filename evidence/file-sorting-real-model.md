# Company files sort themselves: real model and real screens

Made-up company ("Oakline" style data), real server, real standing duty, real model through OpenCode Go (DeepSeek V4.1 Flash). Nothing here is RHL data.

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

- Model down: everything is filed by name at once (under 8 calls for 25 files), and filed again by the model on a later pass.
- Garbled reply: that batch is filed by name and tried again, at most three times, then left.
- A person's own pick is never overwritten; "Let Ergon decide" hands the file back.
- Installers and members cannot move tables, and the `[import:...]` note about a table is only readable by people who manage clients.

## By-screen (browser, `frontend/e2e/files.mjs`, 12 of 12 pass)

Desktop, phone and dark: groups appear without anyone choosing, a table reads as a table, the move menu marks the current category and works by keyboard, a long group shows twelve rows and "Show all 16" opens the rest, search finds by file name and by category name without a false "Nothing matches", all touch targets at least 44 px, no clipped text, no page errors. Screenshots are produced in `frontend/e2e/.out/files/`.

A first pass by a person-like session on the lab Windows PC found the issues that are now fixed (a second pass on the lab PC follows the fixes).

## Not proven

- A Windows by-screen pass of the final build, and any real company's files (only made-up ones were used).
- Scanned PDFs and photos are filed by name and extension only, as no text is read from them.
