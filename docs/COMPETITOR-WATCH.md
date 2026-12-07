# Competitor watch

Growth is not only doing the work faster; it is seeing what rivals do and doing it better. Ergon's agents watch a company's competitors and feed what they find into the growth loop (`docs/SELF-IMPROVEMENT.md`, parallel idea tests).

## Plain summary

1. **Name the rivals.** Anyone's agent can start watching a competitor: its name and the public pages worth reading (prices, services, offers, reviews, jobs). The watch belongs to the company, so every employee's agent sees the same one.
2. **Look cheaply.** Each check reads those pages, compares every one with the copy kept from the last look, and reports only what changed: new lines and gone lines, price lines first. No model reads a page that did not change, so a quiet week costs almost nothing.
3. **Think when something moved.** The one-tap task "Watch my competitors" (shared library) hands the changes to the `competitor-analyst` helper, which compares them with what the company says about itself, separates real moves from noise (dates, rotating reviews, layout) and writes 2 to 5 ideas, each with the one number that would show it worked. The plain facts of what changed go to company memory so every agent knows.
4. **Ask before spending.** One approve or reject card names the ideas and a spend cap. A yes runs them as parallel idea tests; trailing ideas are stopped; the winner comes back as one more card, and only a yes puts it in the company playbook for everyone.
5. **Repeat weekly.** The task sets itself to run every Monday.

Nothing here signs in anywhere, contacts a competitor or buys anything. Only public pages are read, one visit per page per check.

## Where it lives

| Piece | Where | Why there |
|---|---|---|
| The watch (list, copies, change report) | `src/competitors.rs`, a few lines in the `growth_loop` tool (`add_competitor`, `remove_competitor`, `check_competitors`) | Deterministic and model-free, so it is cheap and provable. State is `company/competitors.json` and `company/competitor_pages/` |
| The analyst and the one-tap task | the baseline library (`src/baseline.rs`: `competitor-analyst`, `watch-competitors`) | Wording that agents can improve in place; not core code |
| Idea tests, spend cap, approval cards | existing `growth_engine::run_batch` | One way to test ideas |

No new screen, no new tool in the prompt (the `growth_loop` line grew by 150 bytes) and no new dependency.

## What is proven, and what is not

- **Proven by tests:** change reports with prices first, quiet checks, unreadable and blank pages keeping the good copy, bounds (15 competitors, 5 pages each), a second employee told what changed by the real agent loop, page text arriving as untrusted data (`tests/competitor_watch.rs`, unit tests in `src/competitors.rs`).
- **Real model:** `scripts/competitor_proof.py` runs the whole chain with DeepSeek V4.1 Flash against a stand-in rival website. Results are in `evidence/competitors/` (see `CLAIMS.md` GROW-4).
- **Not proven:** real competitor sites (the stand-in is a local page), whether an idea beats a rival in the market (ideas are tested by agents against the company's own records, not by customers).

## Limits, stated plainly

- Pages are read as plain text. A page that builds itself in a browser shows almost nothing, and the watch says so instead of pretending to watch it. It cannot see logged-in pages, social feeds, ad libraries or review sites that need a script. Those need a connector later.
- A long page is watched from the top (400 lines of 200 characters).
- Pages are read one after another on the running agent's own connection, so its egress rules (blocked addresses, lockdown after text that tries to give orders) apply to every visit. Past about 40 pages a check gets slow; ask for one competitor by name.
- `robots.txt` is not consulted. One visit a week per page is lighter than a person browsing, but a company that must respect it should say so.
- Rotating content (dates, reviews) still shows as change. The analyst is told to treat it as noise.

## Open source considered

- **changedetection.io** (Apache-2.0, Python, Docker): the closest tool. Not embedded: it is a separate service with its own screen, its own store and a headless browser, which breaks one app, one store. Taken from it: compare text, not pixels; cut noise before alerting; make prices stand out (here: lines with a currency amount or "% off" come first).
- **Ad libraries** (Meta, Google): need their own sign-in or token and cover different ads by region. Left for a connector, not built.
