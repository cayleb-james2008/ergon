# Claims audit: what we say, and what shows it is true

Written 2026-12-06. This checks the claims made to the pilot customer (the pitch slideshow and the meeting reference page) and the product's own docs against evidence you can open. The older row-by-row ledger in `CLAIMS.md` (repo root) stays as the engineering record. This file is the plain-language cross-check, and it cites those rows.

**Proven** means a test or a recorded run on this code shows it, and it is named. **Partly** means it works, but the proof uses a stand-in (a fake Outlook, a scripted model, a virtual machine) or covers only part of the claim, and the limit is stated. **Not proven** means no evidence yet. Nothing is removed from this list because it is hard: a gap is closed by building and proving it, or it stays listed with the reason.

Tests named below were run on the current tree (see the end of the file for the run). Nothing here was run against a real company account, a real office PC, or a hosted server.

## What each claim stands on

| # | Claim | Status | Evidence | Limit, in plain words |
|---|---|---|---|---|
| 1 | Every employee has a personal teammate with private memory | **Proven** | `tests/e2e.rs`, `BAR-C3` (multi-person isolation), `evidence/simulation/multi-employee-week.md` | Tested with a stand-in model for isolation; real-model use is in claim 20 |
| 2 | Approve or deny from a phone screen | **Proven** | `COMP-G8`, `COMP-G10`, `tests/asked_actions.rs`, `tests/proactive_offers_push.rs` | Phone layout checked in a headless browser, not on a physical phone |
| 3 | Gets better over time: learns a quality bar, replays past cases, rolls back | **Proven** | `tests/self_improvement.rs`, `tests/quality_bar.rs`, `evidence/vision-3d-*`, `evidence/vision-3e-*` | |
| 3b | Anything it learns about itself is proposed, tested, approved, staged and undoable | **Proven (scripted), shown once with a real model** | `tests/improve_loop.rs` (14 tests), `tests/improve_routes.rs`, `tests/improve_demo.rs`, `evidence/self-improvement/` | The scripted run proves the machinery. One real-model run (hy4-flash, demo invoices, 127 calls, 14 held-back cases, 3 repeats) took held-back checks from 81.0% (spread 1.0 point) to 85.7% (spread 0.0) with no regressions, after the model wrote the rewrite itself (`evidence/self-improvement/real-model/`). It is one rewrite on one kind of draft with made-up data: a modest, repeatable gain, not proof it holds for every prompt. A second real-model run (350 calls, 3 repeats, `evidence/self-improvement/real-model/layers-run-log.md`) covered two more layers and bad changes. **Subagent instructions:** a written fix took held-back checks from 93.1% (spread 1.0) to 100.0% (spread 0.0), 0 regressions, status ready; the model's own count-only rewrite did not pass replay (-4.2 points, so it was not offered). **Tool descriptions:** no change passed with this model: the model's rewrite and a written fix both failed replay, and the 3-repeat spread (6 to 16 points) is as large as any gain, so nothing is claimed for this layer beyond the machinery being wired (adopted wording now reaches tool and subagent prompts). **Bad changes turned down:** a one-word-reply editor (held-back 89.6% to 79.2%, 15 regressions) and a drop-all-numbers editor (89.6% to 54.2%, 28 regressions) both failed replay and cannot be approved The rewritten wording still leaves a blank (`[payment instructions]`); the new blank check scores that and a draft with a blank is never held (below) |
| 4 | Builds its own tools; "Would this help?" with approve or deny | **Proven** | `tests/tool_builder.rs`, `COMP-G3`, `COMP-G5` | |
| 4b | Learns a new task from scratch, by asking questions or from a screen recording (including one another Ergon agent made of itself), tries the tool on the person's own files before the yes, and a correction changes the tool | **Proven (scripted), shown once with a real model** | `tests/teach_any_task.rs`, `tests/baseline_library.rs::learn_example_tool_runs_as_shown`, `scripts/teach_proof.py`, `evidence/teach/agent-made/`, `evidence/teach/real-model-run8/` | One real-model run (hy4-flash, round 8 of 8) passed all six checks on four tasks: weekly sales report, vendor follow-ups, order entry learned from a recording, late deliveries learned from a recording another Ergon desk made of itself. Rounds 4 to 7 passed 0, 0, 1 and 2 of them, and each failure was fixed. It is one passing run on made-up data with a stand-in employee, not proof it passes every time |
| 5 | Company database and shared memory with privacy scopes | **Proven** | `tests/company_db_memory.rs`, `evidence/vision-3a-*` | The database is Ergon's own store, not a SQL server (see claim 28) |
| 6 | Self-hosted on one box; backup and restore on Linux and a Windows 11 VM | **Proven (VM)** | `MVP-08`, `tests/backup_restore.rs`, `evidence/deploy/windows-vm-readiness.md` | A virtual machine, not a real office PC |
| 7 | One-command server install with automatic HTTPS | **Partly** | `docs/VPS-INSTALL.md`; owned and proven by the Windows/install work, not this one | Proven on a local container; a real server and a domain need the customer's accounts |
| 8 | Security basics: 8 of 8 attack probes blocked | **Proven** | `evals/results/report.md` row 3, `tests/tripwire.rs`, `tests/desk_security.rs` | Probes are our own; this is not an outside penetration test |
| 9 | Measured speedups of 2.8x and 5.5x | **Proven on test data** | `evals/results/report.md`, ledger `MVP-04b` (6.68 s vs 18.69 s; 2.27 s vs 12.38 s) | Test data and a different model; not the customer's work |
| 10 | Estimates: exact prices, held for approval | **Proven (demo data)** | `tests/desk_demo.rs`, `src/desk/estimating.rs` | The price book, the $25,000 limit and the margin floor are stand-ins until the customer supplies theirs |
| 11 | Mail routing to the right person | **Proven (stand-in mail)** | `tests/desk_demo.rs`, `tests/desk_inbox.rs` | |
| 12 | Reads new mail from each person's own Outlook, routes it, drafts the quote, sends nothing | **Proven** | `tests/desk_inbox.rs`: the real Ergon code path from the Microsoft sign-in to a held draft, against a loopback Microsoft Graph at the outside edge (only GET requests reach it; the mail counter stays at zero) | **Waiting on the customer:** their IT approves Ergon once in Microsoft 365, then one mailbox is tried first |
| 13 | Reads the calendar for meeting prep | **Proven** | `tests/duties_followups.rs::meeting_prep_card_*` (real code path, loopback calendar at the edge) | **Waiting on the customer:** same approval as 12 |
| 14 | IT desk: weekly access review, fake-email hold, joiner/leaver changes | **Partly** | `tests/it_duties.rs`, `tests/it_joiner_leaver.rs` | Fake mail service; backups and updates are watched by the box watch, whose proof is in claim 6 |
| 15 | Morning brief per employee | **Proven** | `tests/duties_followups.rs::overdue_invoices_*` (one per person per day, skipped when empty) | The older "morning brief" (`COMP-G7`) is the on-demand list; this one posts by itself |
| 16 | Chases unpaid invoices and quiet quotes without sending anything unapproved | **Proven** | `tests/duties_followups.rs` (drafts held; the mail counter stays 0; no repeat; second reminder only after the next stage) | Reminder wording without a model is a plain template. With a model the wording can improve through the loop (3b) |
| 17 | Contract clause checker, PO reconciliation, inbox triage, new hire guide | **Proven (built-in workflows)** | `MVP-01`, `evidence/existing/workflows-docs-studio.log` | Run on sample documents |
| 18 | Warehouse board, install collision catcher | **Proven (demo data)** | `evidence/desk/`, `src/desk/orders.rs` tests | Made-up data |
| 19 | Two-step sign-in | **Proven** | `tests/two_step.rs`, the code check in `src/two_step.rs` against the published RFC 6238 test values | Authenticator-app codes. No QR code yet (the key is typed in). Single sign-on through the company's own provider is a separate path, still not set up for the customer |
| 20 | Real model answers through the customer's model | **Proven (live, 5 Dec)** | Meeting reference record; `tests/live_llm_e2e.rs` | Not re-run in this audit |
| 21 | Company apps open inside the Ergon window | **Proven** | `frontend/e2e/workday.mjs`, the step "the owner shares the estimating app and Marcus opens it inside his Library page, where it works": the real server and the real browser, a real web app on its own address, Open, then a click inside the app gives its answer; plus `tests/hosted_apps_v048.rs` (backend, frame rules) | |
| 22 | Windows pairing works | **Proven (VM)** | `evidence/deploy/windows-vm-readiness.md` | **Waiting on the customer:** a real office PC to try it on |
| 23 | Windows installer shows a blue warning (unsigned) | **Disclosed, by decision** | `SIGN-01` declined 2026-11-27 | **Waiting on the customer:** a signing certificate is money and their call, only if their IT blocks the installer |
| 24 | Dollar figures are estimates, not accounting | **Disclosed** | Labelled "modeled" in the app and in `docs/VALUE-ALIGNMENT.md` | |
| 25 | Hours-saved figures (26 hours a week at $45) | **Not proven, by design** | They are assumptions to confirm in week one | Only the customer's own times can turn these into measurements |
| 3c | Ergon notices friction by itself and files fixes about itself: yes or no on every kind of card, repeated requests, tool errors, slow steps, help requests, cards left a week; an agent's `suggest_improvement` bug report; a prompt people keep turning down becomes a proposal | **Proven** | `tests/improve_signals.rs` (8 tests), `tests/duties_followups.rs` (blank and edit tests), `tests/improve_demo.rs::recorded_friction_*`, `evidence/self-improvement/friction-run-log.md` | No request text is stored (checked in the test). A tool error inside a real agent run is tested; the 15-second slow-step rule is tested as a rule (not by waiting 15 s in a real run), and Stop pressed on a live run is tested and leaves one signal. A person can change a held message on Today before saying yes: what they saved is what is sent, and only how much changed is recorded. Stop is recorded as a "retry" on chat. A model draft containing a blank (`[Your Name]`, `{{x}}`, `TODO`) is replaced by the plain template and noted; edits with blanks are refused. Automatic proposals are ON by default (an administrator can turn them off on the Company page); nothing is used without an administrator's yes, then a trial with a fifth of people, auto-undo if worse, and one-step undo |
| 26 | The weekly "Ergon got better this week" report | **Proven** | `tests/improve_loop.rs::the_weekly_page_*`, `tests/improve_routes.rs`, screenshot in `evidence/self-improvement/` | Time saved is always labelled modeled |
| 27 | Learning across companies without leaking | **Partly** | `tests/improve_loop.rs::only_clean_patterns_leave_*` | There is one company; the receiving side was only exercised against a stand-in |
| 28 | A real SQL database for apps agents build | **Proven** | `tests/coolify_site.rs`: an agent asks for a Postgres database, the card waits, one yes sends one authenticated create call to Coolify (stand-in Coolify at the edge) | **Waiting on the customer:** their Coolify server and its key; the database itself lives on their server |
| 29 | Ergon deploys and updates company apps and the website itself | **Proven** | `tests/coolify_site.rs`: an agent asks for a deploy, nothing reaches Coolify until a yes, then exactly one authenticated deploy call. Setup recipe: `docs/COOLIFY.md` | **Waiting on the customer:** their Coolify server and its key |
| 30 | Agents edit the website, published after approval | **Proven** | `tests/coolify_site.rs` (`src/site.rs`): the agent edits pages in a real git folder, one card lists the changed pages, a no changes nothing, a yes pushes to a real bare repository and triggers one deploy; the same card cannot publish twice | **Waiting on the customer:** their site repository and Coolify |
| 31 | Own computer control (run programs, see the screen), with a Stop button | **Proven (VM)** | `evidence/deploy/windows-vm-readiness.md` | **Waiting on the customer:** a real office PC |
| 32 | Works when the internet is down; small local model | **Partly** | `tests/llm_resilience.rs`, `evidence/existing/live-ollama-llm-recovery.log` | Quality is lower with the small model |
| 33 | Our software is MIT-licensed, no lock-in | **Proven** | `LICENSE` | |
| 34 | Cost of about $165 a month to start | **Not proven** | Plan prices from the provider; no invoice exists yet | Depends on what the customer buys. Re-check before saying it |
| 35 | The provider keeps the customer's requests 0 days; no training on them | **Not proven by us** | Provider's published terms, read on 5 Dec | Terms change; re-read before the meeting |

## The honest gaps on the meeting page, one by one

| Item on the page | Where it stands now | Waiting on the customer |
|---|---|---|
| Estimate and mail demos use demo data | **Proven** on demo data through the real code paths (claims 10, 11, 12) | Their real price lists, limits and times, and a real mailbox |
| Outlook | **Proven** against a loopback Microsoft at the edge (claims 12, 13) | Their IT approves Ergon once in Microsoft 365 |
| Apps open in their own page | **Proven** in a real browser (claim 21) | Nothing |
| Windows pairing, computer control | **Proven (VM)** (claims 22, 31) | A real office PC |
| Unsigned installer, blue warning | Disclosed, by decision (claim 23) | A signing certificate (money), only if their IT blocks it |
| Two-step sign-in | **Proven** (claim 19) | Nothing |
| Dollar figures are estimates | Stays labelled "modeled" | Their own rates and times |
| Website concept not in the deployment plan | Unchanged | Their say |
| Ergon deploys and updates apps and the website | **Proven** (claims 29, 30) | Their Coolify server and key |
| A real database for agent-built apps | **Proven** (claim 28) | Their Coolify server and key |

## Where the pitch said more than a test shows

- "Gets better over time" is two things. The older loop (claim 3) scores outcomes and rolls back. The new proposal queue (3b) adds approval, staged rollout, undo and a weekly page. One real-model run (3b) showed a modest gain on made-up invoices; it is not a guarantee.
- "Handles follow-ups" (claim 16) is proven for what Ergon holds: invoices it issued and quotes it sent. It does not read the customer's accounting system.
- The demos use made-up customers and prices, and always will until the customer supplies real ones.

## Notes on method

- `.loop/COMPLETION.md` and `.loop/BAR.md` do not exist in this repository, so there was nothing to check against. If they live elsewhere, send the path.
- `npm run check:ui` was run on 6 Dec after these changes: gate 56/56, accounts 11/11.
- The test run is recorded in `evidence/self-improvement/README.md` for the loop, and in the final result note for the whole suite.
