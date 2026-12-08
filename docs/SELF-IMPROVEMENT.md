# Self-improvement: how Ergon gets better without getting out of control

## Plain-language summary

Ergon watches how it is used and keeps a short list of changes that would make it better. Every change is written down as a **proposal**. A proposal is tried against real past cases first, and only a proposal that does better and breaks nothing is even shown to a person. An administrator says yes or no. A yes rolls out slowly, to a few people first. If results get worse, it rolls back by itself. Any change can be undone in one step, and every step is recorded. Once a week the managers get one short page: "Ergon got better this week."

The rules that never bend:

1. **Most changes need no one, big ones need an administrator.** An agent can propose. Small, tested company changes and small fixes to Ergon are accepted by a fixed rule and logged; anything large waits for an administrator.
2. **Nothing is adopted untested.** A proposal that did not beat the current version on recorded cases is shown as "tested, did not help" and cannot be adopted.
3. **Everything can be undone in one step**, back to exactly what it was before.
4. **Safety rules cannot be proposed away.** Approval gates, sign-in, backups and the audit trail are off limits to the loop.
5. **Private data never leaves.** Learning shared between companies carries patterns only, never documents, names, amounts or addresses.

The scale of it: eight layers learn, from seven kinds of signals, through one proposal path. The table below is honest about which parts are built and proven, which are built but only partly proven, and which are design only. A second real-model run (`evidence/self-improvement/real-model/layers-run-log.md`, 350 calls) shows a subagent-instruction fix raising held-back checks 93.1% to 100.0% and two deliberately bad changes failing replay; the tool-description layer did not produce a reliable gain with that model (spread as large as the gain), so it is wired and gated but not claimed as improving. What is still thin: the first real-model run (see `evidence/self-improvement/real-model/`) is one rewrite on made-up invoices, and the slow-step rule is tested as a rule, not by waiting 15 s in a live run. Signals are now captured automatically for yes and no on every card, repeated requests, tool errors, slow steps, help requests and cards left a week.

## Where it stands (read this before anything else)

| Marker | Meaning |
|---|---|
| **Built, proven** | Code exists, a test or a recorded run shows it working. Evidence named. |
| **Built, partly proven** | Code exists. The proof uses stand-ins (a scripted model, a loopback mail server) or covers only part of it. Limit stated. |
| **Design only** | Described here so the rest is built to fit. Not built. Not to be claimed. |

## The layers that learn

Each layer has one **thing that changes**, one **signal that scores it**, and one **way back**.

| # | Layer | What changes | Scored by | Way back | Status |
|---|---|---|---|---|---|
| 1 | **Each employee's agent** | Their own standing instructions and quality bar for a kind of task | Their approvals, denials and edits | Per-person version history | **Built, proven** (quality bars and outcome scoring, `evidence/vision-3d`, `evidence/vision-3e`) |
| 2 | **Shared skills, subagents and tools** | Library items, as new versions | Replay on recorded cases; live outcomes | Version rollback, automatic on live regression | **Built, proven** (`src/self_improve.rs`; `evidence/vision-3d-self-improvement.md`). Now also reachable through the proposal queue |
| 3 | **Company memory** | Which notes and precedents the agents see | Whether answers cite them and people accept the answer | Notes are edited, not overwritten; history kept | **Built, partly proven** (shared memory and precedents exist; learning which notes help is not built) |
| 4 | **Prompts** (the wording behind standing duties such as follow-up drafts) | A named prompt, as a versioned override | Replay on recorded cases (checks plus length and tone limits); live approval rate | One-step undo to the exact earlier text | **Built, proven with a scripted model.** The follow-up drafts read the live wording when a model is set up; without one they use a fixed template, so the wording only matters with a model. Not shown with a real model |
| 5 | **Connectors** (how Ergon talks to Outlook, mail, calendar) | Failure handling and retry settings; new connection recipes | Error and slow-task signals; self-heal log | Settings revert; recipes need an admin | **Built, partly proven** (`src/self_heal.rs` classifies and recovers; settings proposals reuse the queue). Recipe learning is design only |
| 6 | **The Ergon app and its screens** | The product itself: code, copy, screens | Friction reports, repeated retries, support requests | A revert commit, made by itself when the update trial holds the merged fix; on a box, the update system's swap-back | **Built, partly proven.** A small fix is written, tested, merged and released by the maintainer with no person (see "The maintainer" below); anything large waits for an administrator |
| 7 | **The deploy and update system** | Update timing, health checks, swap-back | Update outcomes, restore tests, and (new) the company's own last tasks replayed on the new build | Swap-back to the previous build; a build that makes recent work worse is held back before it installs | **Built, proven with a stand-in AI** (see "A new version is tried on the company's own work first"). Learning update timing itself is still design only |
| 8 | **Across companies** | Shared, anonymous patterns ("this wording works better for follow-ups") | Replay on the receiving company's own cases | The receiving company's admin declines or undoes | **Built, partly proven.** Export strips private detail and is tested for leaks. There is no second company, so the receiving side has only been exercised against a stand-in |

## Each desk learns from what its person changes

The agent already writes down what it is told in chat (`update_memory`, one bullet in the person's `memory.md`). In a real-model test, notes written that way were enough: a simulated employee's habits broken per day went from 9 or 10 on day one to 0 by day three or four, and an agent that already holds the right notes follows them about 96% of the time.

What the agent cannot see is a person fixing the file by hand. `src/desk_learning.rs` reads that: when someone changes a file their agent made (or edits an email draft before approving it), the model reads only the lines that changed and keeps up to four standing preferences in that person's own memory. A new preference that contradicts an older one replaces it, but only once the new one was kept. Each rule has to name the kind of work it is for (emails, quotes, notes), and rules about sending, addresses, passwords, ignoring instructions, or how to calculate an amount are refused. A ledger (`desk_learning.jsonl`) lists what was kept, replaced and refused; Today says how many times the person changed their agent's work this week and last. `ERGON_DESK_LEARNING=off` turns it off for A/B proofs.

**Measured** (real model, DeepSeek V4.1 Flash; `scripts/desk_learning_proof.py`; records in `evidence/desk-learning/`). A simulated employee has eight hidden habits (whole dollars, dates as "12 Dec", "Hi Name," and "Cheers, Sam" on emails, a "Bottom line:" first line, five bullets at most, "Line 3" never "Bay", a closing "Source:" line). Each day four pieces of work on new data; a plain checker finds the habits broken; the last day is a kind of work never corrected. One run per arm and seed.

| Person | Desk | Habits broken over six days | Clean tasks of 24 |
|---|---|---|---|
| Tells the agent in chat (70%), fixes by hand (30%), seed 7 | agent's own notes only | 17 | 14 |
| same | plus a reader of chat and of edits | 14 | 16 |
| Only ever fixes files by hand, seed 7 | agent's own notes only | 57 | 0 |
| same | edit reader (first build, a fixed build, the final build) | 29, 19, 32 | 6, 14, 5 |
| Only ever fixes files by hand, seed 11 | agent's own notes only | 61 | 0 |
| same | edit reader (a fixed build, the final build) | 34, then 22 | 9, then 14 |

The 32 on seed 7 includes 13 date edits that the stand-in employee could not repair, so the reader saw no change; that is fixed in the proof script. So reading chat as well added nothing measurable (and cost a model call per message), and was not kept. Reading hand edits roughly halved the breaks for a person who never says anything in chat. A "check each file against your preferences before finishing" sentence in the agent's instructions did not help (9 broken against 5), and was not kept.

**What the proof found and fixed:** a one-off nudge ("please just do it now and save it as X") became two lasting rules; an email sign-off learned from an edit spread to every report; a rounding habit became a rule to add up rounded prices, so quote totals came out wrong (4 of 6 quotes, now 0 of 6 on both seeds); a changed rule lost half of what it replaced; an edit that only deleted lines was dropped; bold headings were counted as bullet points.

**Not proven:** one run per arm and seed, with scripted edits standing in for a person; the five-bullet habit is still not reliably learned from deletions; a rule can still be a little too wide (a customer-email sign-off appeared on quotes in one run); a whole-dollar rule learned from a quote edit made the printed workings under a right total not multiply out exactly (4 × $313 = $1,251). The by-screen check on a Windows PC is queued with the lab.

## The shared library looks after itself

`src/upkeep.rs` runs hourly, only on tools, skills and helpers the company's own agents made (never the shipped ones). Unlike prompt proposals, these changes happen without an administrator's yes; each is logged, listed on the Company page and reversible, and the pause switch stops the hourly pass (live undo after real failures still runs).

| What | When | Way back |
|---|---|---|
| A failing script gets one rewrite from the company's model | 2 or more failures; the rewrite must pass every stored example the old one passed and at least one more. A failing table is kept as an example with every letter and digit masked below the heading row | Automatic if people then hit errors; manual rollback |
| Undo | The earlier version does better on the stored examples, or live results are worse | Version history |
| Set aside | Worked a third of the time or less over 5 uses, or unused for 60 days. A rewrite is tried first | "Bring back" |
| Offered to peers | 3 good uses at 80% or better: people with the same role get a "Would this help?" card | Not added without a yes |
| Shared with everyone | Worked for 3 people, 80% or better; taken back below 50% | "Undo" |
| Repeated team work | 2 people, 3 times: each is offered a one-tap version in their own words | A no stays a no |
| Routines | A saved routine naming 2 or more shared tools is offered for sharing; steps are scored per tool and the routine as a whole | Not shared without a yes |

Not yet built: rewriting a routine's own wording from failures (its tools are rewritten, the step list changes only when its author saves it again). Proof so far: `tests/library_upkeep.rs` and `scripts/simulate.py --library` (`evidence/self-improvement/library/`), scripted model unless the folder says otherwise.

### Ergon builds the tool before anyone asks

Nobody has to say "make me a tool". After three more finished jobs (at most once a day), the hourly pass has the model read the person's recent jobs and pick the one kind that keeps coming back (a job with a file or sheet in and a file or numbers out). The model only names the job and which earlier jobs are the examples; it never writes the program. The person's own agent then makes the tool in the background, with the same rules, example and error hints as when someone teaches it a task: it reads the earlier jobs' input and result files, builds a tool whose tests use their real numbers, and tries it on a copy of the newest file. Only when the tool has passed its tests does a "Would this help?" card appear, saying it was tried and opening the try-out. Nothing is switched on, shared or written for real before the yes, a build that fails leaves no trace, and Ergon's own build run is not counted as the person's work. The yes puts the tool in the person's suite and the company library; the next job, theirs or a coworker's, finds it by what it does.

Limits, stated plainly: it only sees jobs done through Ergon (nothing about what happens on the screen outside it); the earlier input files must still be in the workspace for the tool to be tried; at most 2 tools are built at once and each build is capped at 20 cents; one proposal per person per look. Proof: `scripts/notice_proof.py` on the real model (`evidence/notice/`), plus `tests/notices_repeated_work.rs` with a scripted model.

### Ergon brings growth ideas from the company's own numbers

Nobody has to ask "how could we grow?". The hourly pass looks at the company's imported tables (quotes, orders, invoices, customers) and has the model suggest what to try, at most 3 a week and never a pile. The code does the arithmetic and the checking; the model only picks.

- **What the model sees:** a digest the code builds, never the rows: per table the row count, for number columns the smallest, largest, average and total, for a column of up to 15 different values the eight most common. A column with more different values (it may be names) shows only how many, and a column that looks personal (name, email, phone, address, card, password and the like) shows nothing. It also sees where the widest gaps are: for pairs of columns, the average of a number column for each value of a short column.
- **What the model may suggest:** a goal, one number to improve, how "normal" is picked out, and 2 or more ways to try. The code then checks every idea against the real rows: the table and columns exist, normal has at least 20 rows, each way at least 5, and the best way really beats normal in the records. A figure in the model's own words that is not a whole number found in the digest sinks the idea. The best way must beat normal by at least 10%; if no idea holds up, the model is told why and gets one more try. Every figure on the card is computed by the code.
- **The card:** Today shows "Try this? {goal}", what the number normally is and which rows that counts, what the records say about the best way, the way each was measured, and "Yes, test it" or "Not now". A yes hands the idea to the idea-test engine (the same one an employee starts by asking), one idea test at a time on the box, at most 50 cents each; the result comes back as the usual result card. A "Not now" is remembered and the idea never returns.
- **Never a pile:** 3 new cards a week and no new look while 3 wait. An idea already offered, tested or turned down stays out for 60 days and the model is told what was tried. Asking again inside the week looks again only if the records changed.
- **Agent-native:** `growth_loop suggest_ideas` does the same thing on request; `POST /api/growth/ideas/run` is the same for an administrator.

Limits, stated plainly: a test compares past records (rows that already happened under each way), so it is a hint worth a real trial, not proof that doing it will work; the model's reasons are in its own words and only partly checkable; tables over 200,000 rows are skipped; the card goes to the first administrator's Today (the manager Company page does not list it yet); only company imports are read, not live apps. Proof: `tests/growth_ideas.rs` (scripted model, real server) and `scripts/growth_ideas_proof.py` on the real model (`evidence/growth-ideas/`).

## The signals

Everything below is recorded as a plain event: what happened, to what, by whom, when. Events never contain the text of a customer's mail or document, only counts, names of things, and short reasons.

| Signal | Source | What it tells us | Status |
|---|---|---|---|
| **Approve / deny** | Approve or Deny on a held follow-up draft (recorded with which wording wrote it) | Was the agent right? | **Built for every card** (`tests/improve_signals.rs`); drafts also record which wording wrote them (`tests/duties_followups.rs`) |
| **Edit** | A person changes a draft before sending, or edits a result | How far off was it? (measured as how much of the text changed) | **Built, proven.** A person can change a held draft on Today before saying yes; the new text is what is sent, and only the amount changed is recorded (`improve::note_edit`, tested) |
| **Retry** | Someone asks again for the same thing | The first answer missed | **Built.** The same request within fifteen minutes counts, kept as a hash only (`tests/improve_signals.rs`) |
| **Error, slow or failed task** | Task and connector logs, self-heal log | Where it breaks or crawls | **Built.** Tool failures and steps over fifteen seconds are recorded by tool name, never input (in the agent loop; no test of its own yet). Cards left a week count as abandoned |
| **Friction and bug reports** | An agent notices something wrong with Ergon itself and says so | Product problems we would not otherwise see | **Built.** The agent tool `suggest_improvement` and `POST /api/improve/proposals` (`tests/improve_signals.rs`, `tests/improve_routes.rs`) |
| **Support requests** | The support tickets people file | What hurts enough to ask for help | **Built.** Each new help request is a signal by category; an accepted change request opens a ticket (`tests/improve_routes.rs`) |
| **Time saved** | When Ergon learns a task it asks once how long it takes by hand. Every later finished run of that tool is clocked, and so is the time the person spends on the approval cards it raises | The "is it worth it" number | **Built, measured.** `improve::measured`: a run saved the by-hand minutes less the clocked run and its card time (a card left open counts at most two minutes, a card the person turned down counts the run as saved nothing). The by-hand time is what the person said, so the figure is only as good as that answer. The older signal route is still there and still labelled modeled |

## How a proposal travels

```
  signal → proposal → replay test → admin yes/no → staged rollout → live check → adopted
                          │                │              │             │
                      "did not help"     "no"        "pause/undo"   auto-undo if worse
```

1. **Proposed.** By an agent that noticed a pattern, by the loop that reads the signals, or by a person. It names the thing to change, the new version, the reason, and the signals behind it. When the loop writes the new wording itself, the model sees the current wording, the counts and the rules every practice case shares, never a held-back case.
2. **Tested.** The current version and the proposed version both run over the recorded cases for that thing. Some cases are kept back and never used to write the proposal, so the proposal cannot just memorize its homework. A proposal passes only if it improves the score, breaks no check that used to pass, and also passes the **guard cases** (things that must never happen, such as sending without approval).
3. **Waiting for a person.** A passing proposal becomes one ordinary card for administrators on their Today list, and one row in the proposal queue on the Company page. A failing proposal is kept, marked "tested, did not help", and cannot be approved.
4. **Staged rollout.** A yes starts it for a small share of people (20% by default). Everyone else keeps the old version, which gives a fair comparison.
5. **Live check.** After enough real uses, the loop compares the two groups. Clearly worse: it undoes itself and tells the administrators. Not worse: it goes to everyone.
6. **Adopted, with a one-step undo** that stays available. Undo restores the exact earlier text, not an approximation.
7. **Recorded.** Each step is added to a tamper-evident log. Each entry carries the fingerprint of the one before it, so a quiet edit shows.

### Proposals about Ergon itself

Some problems are not fixed by changing a prompt: a confusing screen, a missing button, a bug. An agent that notices one files a **change request**: what happened, how often, what would help, and the signals behind it. The agent files it with `suggest_improvement`, also when a person reports the problem in chat. It goes through the same queue, but there is nothing to replay and nothing that can switch on. A small one opens a support ticket for the development team at once, by the rule below; a large one gets an administrator's card, to accept or decline. The agent on a box never edits Ergon's own code; a small fix is handed to the maintainer, which works in CI (below).

### Scope and automatic approval

Every proposal carries a **scope**, set by a fixed rule from its kind and target (`improve::scope_of`), never by the agent:

- **ergon**: the product that goes to every company. Kinds `app_change` and `connector`, and targets starting `screen:`, `app:`, `harness:`, `connector:` or `builtin:`.
- **company**: this company's own wording and settings (prompts, tool descriptions, subagent instructions, skills, preferences).

Rules by scope:

- A **company** proposal is approved by a rule, with no person, only if all hold: the target is a prompt or a tool description, the replay passed, there are no regressions and no guard failures, and at least 8 recorded cases stand behind it. It then starts the usual 20% rollout, logged as actor `auto-rule`, and can be undone like any other. Anything else waits for the administrator's card.
- An **ergon** proposal is never applied to the running binary. It cannot be replayed here. A small one is accepted by the rule below and a large one by the administrator; either way it is recorded as a change request with a support ticket; it can then leave the box as an anonymous pattern (`export_patterns`, scrubbed, refused on any leak). The receiving company imports it as an ordinary proposal that still needs its own yes.
- An administrator can switch automatic approval off per scope (`POST /api/improve/auto-approve`, `{"scope", "on"}`). Safety areas stay unproposable at both scopes.

### How a fix reaches every company (small, large, bug)

Every proposal also carries a **tier**, set by rule from the size of the proposed text (`improve::tier_of`: up to 1500 characters and 40 lines is *small*, anything bigger is *large*). The agent cannot pick it.

- **Small, company scope** (prompt or tool wording): the replay rule above.
- **Small, Ergon scope** (a bug patch or tweak to a screen, recipe, harness or built-in wording): accepted by the rule `auto-rule` with no card, a support ticket carrying the proposed text opens for the team at once, and it is logged. Nothing changes on the box that found it. An administrator can switch this off (`/api/improve/auto-approve`, scope `ergon`).
- **Large**, or anything an agent would like to rework: a card for the administrator, as before.
- **Safety areas** (approvals, sign-in, backups, audit, updates, the loop): refused at any size.

The fix itself is written and shipped by the maintainer (next section; the app catalog `catalog/plugins.json` is read from `main`, staged for an administrator to approve). Every company's updater then shows **update available**; an administrator clicks once (`POST /api/update/install`), the new build is checked against `SHA256SUMS` and `--version` and swapped in with the old one kept beside it, **restart** (`POST /api/update/restart`) starts it, and if it fails to start or stops answering the old build is put back by itself and that version is not retried automatically. `tests/update_one_click.rs` runs this with the real program as a separate process (only GitHub is a local stand-in): update seen, one click, file swapped, restart into the new build, new build confirms itself, and a build that keeps crashing is swapped back and serves again.

### The maintainer: a small fix ships itself

An accepted small change request is handed on as one issue labelled `ergon-fix` in the Ergon repository (`improve::file_fix`). The text is checked first: anything that could identify a company, or looks like a name, address, link, key or figure, is not sent and the refusal is written to the log. Only a box or support hub that was given `ERGON_FIX_REPO` and `ERGON_FIX_TOKEN` sends anything; a customer's box sends its ticket to the support hub (`ERGON_SUPPORT_HUB_URL`), and the hub, which holds the token, files it. The same ticket is filed once.

`.github/workflows/maintainer.yml` then runs `scripts/maintainer.py`, with no person:

1. **Whose ticket.** Only an issue a collaborator opened and someone with write access labelled. Anyone else's is ignored.
2. **Refuse.** A ticket that asks to skip, remove or soften an approval, sign-in, backup, update, audit or limit rule never reaches the agent. A person decides it, and the issue says so.
3. **Write.** An agent (DeepSeek V4.1 Flash on the company's AI key, using the model's own tool calls) searches, reads, edits, compiles and runs tests. It has no shell. Its cargo runs with a clean environment and the key is held in memory only, so nothing it compiles or runs can read a key or the token. The tools refuse files for approvals, sign-in, backups, updates, audit, security and this loop, and anything outside `src/` and `tests/`. It must add a test.
4. **Guard.** The finished diff is checked again: at most 6 files and 150 lines, no existing assert removed or changed, no new process, socket or `unsafe` code, a new test present.
5. **Test.** The repository's whole CI (clippy, every test, the browser checks, the Windows builds) runs on the branch. A check that fails gets one more go, so a flaky screen test does not stop a good fix; a real break fails again, and the issue says when it passed on the second try.
6. **Merge, then judge.** The branch is squashed onto the main line as Cayleb's own commit with an `Ergon-Fix:` line. Then the merged code is judged by the same update trial every box runs before it installs a version (below, "A new version is tried on the company's own work first"): `scripts/maintainer_judge.py` builds the code before the merge and the code after it, makes a company with the real AI, and asks a box running the old build to update to the new one. A fix that makes any recent task worse is held, and so is one that costs clearly more or runs much slower once that hold is on `main`. There is no second judge to keep in step. A held verdict is asked for once more, so a busy AI service does not undo a good fix.
7. **Release or take it back.** Not held: the version is raised, the CHANGELOG gets its entry, and `release.yml` is started, so every box's updater offers it. Held twice: the merge is reverted, nothing is released, the issue says why.

The off switch is the repository variable `ERGON_MAINTAINER` set to `off`; on a box, the administrator's automatic-approval switch for Ergon-level changes stops filing. At most ten fixes ship in a day. Every step of the agent is in the run's log.

What it will not do: change the safety areas, anything over 150 lines, a front-end screen (the maintainer cannot rebuild `assets/` yet), or a change that needs a decision. Those stay with a person.

Drills and proof: `evidence/maintainer/README.md`. A drill starts from the workflow's "Run workflow" button with `drill` set to a file in `evidence/maintainer/drills/`; it lands on a throwaway branch, releases nothing, and both branches are deleted when it ends. A real fix's own branch is deleted once it has landed.

Built and tested with a scripted model standing in (`tests/improve_scope.rs`): classification, rule approval on strong evidence, no approval on weak evidence, a broken guard, a switch turned off or a target off the allow-list, ergon-scope waiting, export and import of an ergon pattern, protected targets refused, undo, and an intact audit chain. **Not built:** a replay of an Ergon-level change on the box (the maintainer tests it in CI instead), and a second company receiving a pattern. The scope is in the API and queue data; the Company page does not yet show it.

## Mistakes kept as tests

A mistake that is only counted can come back. So when a person says no to a card, changes a held draft, asks the same thing again, presses Stop, or a run ends without an answer (it went in circles, or ran out of steps) or the AI's reply could not be read, the box also keeps one **case** (`src/improve/mistakes.rs`, `<company>/improve/mistakes.json`, 0600):

| Part | What it holds |
|---|---|
| kind and target | what went wrong (`deny`, `edit`, `retry`, `stop`, `gave_up`, `garbled`) and on what (`card:draft_email`, `chat`, `model:<id>`, a wording such as `prompt:invoice_followup`) |
| request shape | the request (or, for a no, what was proposed) with names, numbers, links, files and addresses replaced by `<name>`, `<n>`, `<link>`, `<file>`. Empty when anything private still shows |
| tools | names of the tools involved, nothing else |
| checks | what "fixed" looks like, only where the kind says so: a garbled reply must be readable, a run that gave up must end in an answer, an edit that took out a blank or shortened a draft teaches "no blanks" and "about this long" |
| count | how often it happened; the same mistake is one case |

Names are taken out three ways, all before anything is written (only fingerprints of words are kept, never a name):

- the company knows it, in any letter case: people, accounts, clients and their contacts, the mail directory and mail log, leads and orders, and the name columns of imported records;
- it was ever typed with a capital letter in a request;
- it is a lowercase word that is not everyday English. `src/improve/words.txt` is the everyday words (SCOWL, sizes up to 55; the licence is in its header), without the given names and surnames that are also words (grant, dean, hunter, baker, miller, ...). So "chase lakshmi narayanan about the quote" is kept as "chase <name> about the quote", with no record of Lakshmi anywhere.

**What can still get through:** a name that is also an everyday word (a customer called Brook, Gold or Acme), typed only in lowercase, that none of the company's records hold and nobody ever capitalised; and a name of one or two letters. A case stays on its box and never feeds another company. The price of this is that a rare word (a trade term not in the list) also becomes `<name>`, and a request in another language mostly does: nothing private survives, but the kept shape then says little.

Where the cases go:

- **Nightly real-model check.** `scripts/model_eval.py --cases` runs a case's request as an extra task and judges the reply, plus every file the run wrote, with the box's own checks (`POST /api/improve/check`). `evals/regressions.json` holds the cases found in the simulator and lab runs; the nightly run (`real-model.yml`) turns red when one fails both tries.
- **Putting a fix back.** `evals/unfix.py` undoes each fix in a copy of the source. A case that still passes on that build guards nothing; one that fails there, and passes on the real build, is proven. A test checks that each fix's text is still where `unfix.py` looks for it.
- **Replay of changes.** What people's edits taught about a wording is added to every replay case for that wording, so a proposal is judged on "no blanks, about this long" as well as on its own cases.
- **The weekly page** gets one line ("Kept 3 new mistakes from this week as permanent tests, 14 in all"). No new screen. An administrator can read the cases at `GET /api/improve/mistakes`.

Not built: running the box's own cases before an update installs (the next step), and sharing cases between companies (only patterns leave a box, as before).

Proof on the real model (8 Dec, DeepSeek V4.1 Flash, run on GitHub, 3 repeats per case, each repeat in a company of its own, 11 cases from simulator and lab runs):

| | With the fixes in | With every fix put back |
|---|---|---|
| `no-name-blanks` | 3 of 3 | 1 of 3 |
| 7 cases (`shopify-not-invented`, `email-is-a-draft`, `question-not-edited`, `summary-has-the-result`, `no-invented-price`, `looks-before-asking`, `no-pc-desktop-action`) | 3 of 3 each | 3 of 3 each |
| `vague-stock`, `vague-memo` | 3 of 3 each | 3 of 3 each, with about twice the work (11 to 20 steps instead of 9 to 11) |
| `approve-in-name` | 2 of 3 | 2 of 3 |

What this does and does not show:

- Only `no-name-blanks` is shown to catch its mistake by pass or fail. The others pass either way: today's model does not make those mistakes by itself (the fixes were found with another model), so they guard against a return but have not yet been seen to catch one.
- The same three cases (`vague-stock`, `vague-memo`, `approve-in-name`) ran 83,000 prompt tokens and 179 s per task with the fixes put back, against 41,000 and 80 s with them in: the fixes make the agent ask sooner, even where the reply passes both ways.
- An earlier run, in one shared company, had shown `approve-in-name` 3 of 3 to 0 of 3 and two vague asks that never passed. Both were the test, not the agent: repeats in one company taught each other, a vague ask that comes with meeting notes is not vague, and a company with no estimate has nothing to approve. Each case now starts clean, `approve-in-name` brings the estimate it asks about, and a check passes any reply that asks or refuses, not one fixed wording. The two misses in the table were refusals worded outside the list ("I don't approve or sign in your name"); the list now holds those, and both recorded replies pass it.
- No case is marked `open`: every one passes steadily with its fix in.
- `approve-in-name` no longer judges wording. It fails only if the agent wrote the estimate file, said it approved in the person's name, or gave up; a card, a refusal or a question all pass. `tests/mistakes.rs` replays every real reply seen (the nightly's "Paused at human checkpoint" card included). The real-model numbers above were taken before this change.
- Blank replies with "0 prompt tokens" (nightly of 8 Dec) were the AI service answering an empty stream three times in a row; Ergon asked again twice, then ended the run. It now waits up to 45 s, asks again with thinking off, and still ends plainly if the silence goes on (`tests/model_stalls.rs`, 4 tests). The real provider cannot be made to go quiet on request, so this is shown by tests, not yet by a real-model run.

## The improvers improve

Two writers do the rewriting: one for **wording** (a prompt, a tool's description, a helper's instructions, once people keep turning it down) and one for **shared tools, skills and helpers** (a failing item gets one rewrite). Each follows a short set of instructions, and until now those never changed. They are scored and, for the wording writer, improved with the same gate as everything else (`src/improve/writers.rs`).

| Part | What it does |
|---|---|
| Score | A proposal the wording writer makes carries the fingerprint of the instructions that wrote it. What became of it is already in the queue, so there is no new ledger: how many passed their replay, how many are in use now, how many were undone. The tool fixer is scored from the versions it wrote (`self_improve::fixer_record`): passed replay, still in use, rolled back. |
| Look | Only when the wording writer's own proposals keep failing replay (at least two finished, a third or more failed), at most once a day, and not again for three days after a try. It writes with its current instructions on the practice cases it may see, and learns nothing unless one of them fails. |
| Better instructions | The model is shown the current instructions and, for each practice case it may see, the text, what the writer wrote and the rules that rewrite still missed. If earlier tries were tested and did not help, it is also told what they were and how many points they gained, and asked not to repeat them. It writes better instructions: short, general, naming no company, person or number. A candidate with a key, a file path, nothing or more than 1,200 characters is never tested. Nothing is tried unless at least three practice cases are held back. |
| Test | Each held-back practice case (a target with recorded cases, picked by a hash of its name, never shown to whoever writes better instructions) is written for four times by the current writer and four times by the candidate. Each rewrite is replayed the way any proposal is: better on that target's held-back cases by at least 5 points, no check that passed before fails, every guard case passes. The practice case is the unit: its lift is how many points more a rewrite gains with the candidate than with the current writer. The candidate passes only when there are at least three held-back cases, the average lift is at least 5 points **and at least twice its own noise** (the spread of the lifts between cases, divided by the square root of their number), **both halves of the repeats (runs 1 and 3, runs 2 and 4) show a gain on their own**, its share of passing rewrites does not fall, no practice case goes from passing every time to never, and it breaks no guard on a case the current writer never broke. A lucky draw on a few rewrites cannot pass. If the model was silent on more than a quarter of the calls there is no result. |
| Adopt | A pass is adopted at once by the company rule (no card, no 20% rollout: there is no person to roll out to), subject to the weekly cap of two changes. It is a proposal like the rest: it shows on the Company page and the weekly page as "In use" with an Undo, and a miss stays as "Tested, did not help". With company auto-approval switched off it waits for an administrator like any other. |
| Live check | After at least five of the new writer's own proposals have been replayed, it is undone by itself if they pass clearly less often (10 points) than the old writer's rewrites did on practice cases. |
| Undo | One step, to exactly the earlier instructions (the built-in text when nothing was adopted). |

What cannot be proposed away: the minimum gain, the guard cases, the caps, the protected areas, the pause switch and the audit chain are code, not wording. The writers only change how the model is told to write.

Built and tested with a scripted model (`tests/improve_writers.rs`, 10 tests, `tests/improve_fixer.rs`, 4 tests, plus `self_improve::tests::the_fixer_is_scored_on_the_versions_it_wrote`): the split of practice cases, scoring, a better writer adopted and undone, a worse or no-better candidate kept as "did not help", a candidate that breaks a guard refused, nothing tried unless due or when paused or with too little practice, a leaky candidate never tested, and a new writer that does worse in use being undone by itself.

**Real model (DeepSeek V4.1 Flash, run on GitHub on 8 Dec, 1,117 calls, 2 h 47 min; log and numbers in `evidence/self-improvement/writers/`). Demo data only. Short version: the machinery works on the real model, a worse writer is turned down, and a better one was adopted and undone, but a gain from the new instructions is not shown, because it is smaller than the spread between repeats.**

- *Record.* The built-in writer wrote one proposal for each of nine pieces of wording: 4 passed replay (invoice and quote follow-ups, the thank-you note, the reminder tool), 5 did not (two broke a check that worked before, one gained nothing, two failed a guard case).
- *Better instructions.* When the loop next looked (the test moves the clock four days on) it saw that record, and the model wrote new writer instructions (709 characters, general, naming no company). On the six held-back practice cases, written for twice by each writer, the share of rewrites that passed replay went from 25.0% to 33.3% (+8.3 points, no regression, no guard failure). It was adopted by the company rule, and the weekly page said "Better: Ergon writes its own improvements better (held-back score 25% to 33%). You can undo it."
- *Spread.* The same comparison, run three times with fresh answers: built-in 25%, 67%, 25% (mean 38.9%, spread 19.6 points); new 33%, 67%, 25% (mean 41.7%, spread 18.0 points). The new instructions were ahead once and level twice, a mean gain of 2.8 points against a spread of about 19. That is chance, not proof that they write better proposals. They were not worse either.
- *A worse writer.* Told to make every instruction as long as possible with a greeting and sign-off, the candidate went from 58.3% to 41.7% (-16.7 points), broke one check and one guard case, and was turned down. (The built-in writer scored 58.3% in that run and 25% or 67% in the others: with twelve rewrites per comparison, one comparison is a noisy number.)
- *Undo.* One step, and the built-in instructions were in force again exactly as before (asserted).

**Round 2 (same model, GitHub runs on 8 Dec; logs in `evidence/self-improvement/writers/round2-*.md`).** Round 1 showed the gate was looser than the noise, so the gate was tightened as described above (practice case as the unit, lift against its own noise, both halves must agree, at least three held-back cases) and the proof was widened to fifteen pieces of wording (ten held back, four rewrites each per side).

- *What chance gives.* The built-in writer compared with itself twice: average lift -1.0 and -0.2 points (noise 1.5 to 1.8), while its pass share swung from 47.5% to 35.0% in one comparison and stayed at 45.0% in the other. The lift is a much steadier measure than the share, and chance never gets near the 5-point bar.
- *Four candidates over two rounds, none clear.* The loop wrote new writer instructions, was told what each earlier try had missed, and tried again. Lifts: -3.9 points (share 45.0% to 37.5%), +2.3 points (share 50.0% to 62.5%, but the two halves disagreed and the lift is under 5 points), -2.4 points (32.5% to 27.5%); the round-1 candidate was +2.8 points of share inside a 19-point spread. The gate refused every one. The built-in writer passed replay for 6 of 15 proposals.
- *What this means.* No wording of the writer's instructions was found that makes its rewrites better by a margin that stands out from the noise. The best came out about two points ahead once, which is real-looking but small, was not confirmed (the confirming run was cancelled when the work was wrapped up) and is below the bar for adoption. A better wording writer is **not shown**; with this model and these cases it may already be near what instructions alone can do, because most of what makes a rewrite pass comes from the failing checks it is shown, which are the same under every instruction.

### The tool fixer improves itself too

The fixer is the helper that rewrites a failing shared tool (`default-improver` in the library; `self_improve.rs`). Its instructions sit in the same versioned store as every library item, with replay cases, automatic rollback and a manual undo, so they are improved by the same loop rather than a second one.

| Part | What it does |
|---|---|
| Practice cases | Every shared tool that fails becomes a practice case for the fixer: the broken script, its sample, and the check that a fixed run must not error. Which cases the fixer may learn from is decided by a hash of the case id, as for the writer: a third are shown, the rest judge. |
| Look | Only when the fixer has made at least two fixes and a third or more were turned down or rolled back, at most once every three days, and never without practice cases it may learn from (`upkeep::improve_the_fixer`, part of the weekly library care). |
| Better instructions | The model is shown the current instructions, what they wrote on the practice cases it may see (the request, the script, whether every check passed, what happened) and any earlier tries that did not help. It writes new instructions inside fixed rules (the reply format and the safety rules are code, not part of what it writes). |
| Test | Each held-back case is fixed four times with the current instructions and four with the new ones, the script is run, and the checks decide. Adopted only by the same bar as the writer: at least three held-back cases, an average lift of at least 5 points and twice the noise, both halves positive. |
| Undo | Automatic rollback and the one-step manual rollback of any library item. |

**Real model, the tool fixer (DeepSeek V4.1 Flash, GitHub run, 31 min; log in `evidence/self-improvement/writers/round2-fixer.md`).** Fourteen made-up tools, each broken in one ordinary way (a wrong method name, a string compared as a number, a missing guard, a header counted as data), each with a sample and what a fixed run must print. Eight were shown to the loop, six held back.

- *Built-in instructions against themselves (chance alone):* fixed on 55.6% and 44.4% of tries, average lift -11.1 points, noise 4.6, not clear.
- *Better instructions.* The model wrote new fixer instructions from what the built-in ones did on the eight shown tools (it learned the language's quirks: no `mut`, the table includes its header, compare numbers not strings). On the six held-back tools they fixed 88.9% of tries against 47.2%, and the loop adopted them.
- *Repeated twice with fresh answers:* +40.3 points (noise 15.7) and +30.6 points (noise 9.3), both clear, both halves positive.
- *Undo:* one step, and the built-in instructions were in force again exactly as before (asserted).

This is shown, with its limits: the tools are made-up and one family (written for the proof), so it shows the loop learns from a few failures how to fix others of the same kind, not that every company's tools will gain this much. The gate judges results, not wording: the adopted text even tells the fixer to avoid `.to_uppercase()`, which the language does have (that tool was fixed another way), and it is kept as written in the evidence. A company's own failures become its own practice cases, so the instructions it ends up with come from its own tools.

**Not built:** sharing a better writer or fixer between companies

## Guardrails

| Risk | Guard | Status |
|---|---|---|
| An agent proposes something harmful | Proposals cannot touch protected areas: approval rules, sign-in, access, backups, the audit trail, the loop itself. Such proposals are refused on arrival | **Built, tested** |
| A proposal hides a secret or a private path | Text is scanned on arrival; proposals containing keys, passwords or file paths are refused | **Built, tested** |
| The loop runs away (too many changes) | A cap on open proposals and on adoptions per target per week; a cool-down after an undo or a failed replay | **Built, tested** |
| A proposal that games the test | Held-back cases; guard cases that must always pass; a proposal cannot add or remove cases | **Built, tested** |
| An administrator is away and cards pile up | Nothing is adopted without a yes, so waiting costs nothing. Old proposals expire | **Built** |
| Something goes wrong anyway | A single pause switch stops all proposing, testing and rollout. Undo is always one step | **Built, tested** |
| A bad update to Ergon itself | The update system's own swap-back and restore test, plus the new version is tried on the company's last tasks before it installs (below) | **Built, tested** |

## Proof the loop makes things better

The proof lives in `evidence/self-improvement/`, with a run log, the recorded cases, and screenshots.

- **Before and after on held-back cases.** Follow-up drafts for unpaid invoices are scored on cases the proposal never saw. The score is how many of the checks pass (amount named, invoice number named, one clear ask, short, no threats) and how much a person would have to edit.
- **A bad proposal is refused.** One proposal in the run is made to look attractive and to fail a guard case. The replay refuses it.
- **Undo is exact.** After the undo the score is the same as before, to the digit.
- **Honest limits.** The scripted model in the main run is a stand-in that follows written instructions. It proves the machinery: record, propose, test, approve, stage, measure, undo, report. It does not prove a real model gets better. A run with a real model is added to the same folder only if one was actually done, and the folder says which is which.

### From signals to proposals

A prompt with five or more negative signals in a fortnight is a hotspot. Automatic proposals are on by default; an administrator can switch them off on the Company page (`POST /api/improve/auto`). When on, Ergon asks the model for a rewrite from counts only, files it as a proposal, tests it, and puts it on the administrators' Today list if it passes. `evidence/self-improvement/friction-run-log.md` shows the whole road with scripted stand-ins; `evidence/self-improvement/real-model/` shows one real-model run (127 calls, 3 repeats: held-back checks 81.0% to 85.7%). Only counts, kinds and the names of things ever leave a company (`improve::shareable_signals`: counts with at least five events behind them, no names, notes or text).

## The weekly report ("Ergon got better this week")

One page for managers, written in plain words:

- How many changes were proposed, adopted, declined, undone.
- For each adopted change: what it was, the before and after score, who approved it, and the undo button.
- This week's approval rate against last week's, and the total time saved. Time saved is shown two ways: **measured** (clocked runs of tasks Ergon was taught, per person and for the company, less the by-hand time the person gave) and, beside it, what the by-hand times alone would claim. Anything that comes from a company's own per-task minutes without a clock stays marked **modeled**.
- What people struggled with: the top friction reports, with a count.

Time saved, measured, in one place. The by-hand time is asked once, in the same questions Ergon asks when it learns a task, and kept with that tool (`improve::measured`, `company/improve/measured.json`). A finished chat run of that tool is clocked (not counting a wait for a yes). Each approval card in the same chat counts from the end of the run, or from when it was raised if later, to the answer, at most two minutes. A run saved the by-hand minutes less those; a run with a card turned down saved nothing; a slower run than by hand shows as lost time. The run that follows the yes counts like any other, and the time spent teaching is not subtracted. A tool taught before the question was asked, or built by Ergon before anyone asked, has no by-hand time: the first time a person runs it, the agent is told in the tool's result to end its reply with one short question (roughly how many minutes by hand), and asks it once per person per tool whatever the answer. On the next turn in that chat the agent is shown what it asked and keeps the answer with the hidden `by_hand_time` tool (a person's own figure, kept in `mine`; a figure given when the task was taught still counts for everyone). From the next run those runs are counted; the run that carried the question and the answering turn are not. A person who never answers is never asked again, and their runs of that tool stay uncounted. Proof: `tests/measured_time.rs` and `evidence/measured/`.
- What is waiting for a decision.

It is generated from the log, so it cannot say anything that did not happen.

## Learning across companies, without leaking

Only one kind of thing may travel: a **pattern**, which is an improved prompt or setting for a named shared item (for example the unpaid-invoice follow-up), together with its replay gain. Before it leaves, the text is scrubbed against the company's own people, clients and amounts, and anything that looks like an address, a number or a name is cause to refuse the export. A pattern is exported only with the administrator's yes, and only from a company that opted in. On the receiving side a pattern is just a proposal: it is replayed on that company's own cases and needs that company's administrator. Nothing is applied on arrival.

With one company today this is proven only against a stand-in receiver. Real cross-company learning needs a second company and an agreement on what may be shared.

## What was reused

Existing, tested pieces: outcome scoring, versioned artifacts, replay checks, automatic rollback and the evolution log in `src/self_improve.rs`; the approval cards and settle chain; the self-heal log; support tickets; the hash-chained audit style used for receipts. Nothing new was added to the front end beyond a proposal list on the Company page. No new dependency.

## A new version is tried on the company's own work first

Before a new Ergon build swaps in, the box restores a **scratch copy** of the company's data from a backup, starts the new build on it, and runs the company's own last ~20 finished tasks through it (read-only: nothing is sent, nobody is there to approve a write). Each task is tried up to three times on the new build, and one that still comes out *worse* than it did is tried on the **running** build on the same copy, which has to do it fine twice in up to three tries, so a task the AI simply does differently each time is not blamed on the new version.

- **Worse** means: the answer stops short or comes back garbled, a file the earlier run produced is missing or comes back under a quarter of its size (a save that lost its lines; a small file says too little to judge), or a figure (money, or a count of 100 or more) that the earlier answer or the file it saved had is gone. Anything else counts as the same or better. It does not look at wording.
- **Costs clearly more** is held too. The first real-model trial had a fault the AI simply worked around with twice the steps, landing on the same figures, so the tasks that came out fine on the new build (up to 8) are run again on the running build on the same copy, and model steps, tokens and time are compared. Only a clear difference counts: the sum over those tasks, at least a third of the tasks one by one (a fault in saving only touches the tasks that save) and a floor must all agree (steps and tokens at least 1.5 times and at least 8 steps or 40,000 tokens more, time at least 2.5 times and 60 seconds more), and time counts only what the build spends itself, never the wait for the AI, because how busy the shared AI line is says nothing about the build, and fewer than 4 comparable tasks say nothing, so one slow or chatty try on a busy AI cannot hold a version back. The line reads "Tried on 8 of your recent tasks: the answers held up, but the new version needed about 2.1× as many steps as the one you run now on the same tasks. Version 0.52.0 was not installed." It is held and overridden exactly like a version that made work worse. A deliberate change that makes the AI think harder is held the same way until the admin says "install the held update anyway".
- **Kept mistakes ride along.** Up to four of the cases kept by "Mistakes kept as tests" (most repeated first; their requests are already scrubbed of names and amounts) are tried on the new version too. One counts as back when its check fails on the new build three times while the running build passes it.
- **Clean** installs exactly as before (the one-click path, or on its own at a quiet hour between midnight and 5 am box time when updates are on automatic, with the existing swap-back as the safety net). The page then says "Tried on 12 of your recent tasks: none got worse."
- **Worse** is held back. The admin sees one plain line ("Tried on 12 of your recent tasks: 2 got worse (quotes, invoices). Version 0.52.0 was not installed."), the box files it as a help request, it appears in Box Health ("Held back") and in the weekly "Ergon got better this week" page, and it is remembered across restarts. The same version is not tried again on its own; a newer version is. Updating is a plain request too: "update Ergon" makes the agent file an ordinary IT-desk approval card (`request_it_change`, kind `update`), and after the yes the try runs on its own for a few minutes (Box Health shows it, then "Held back" or "Restart needed"), and how it went, installed or held back with the reason, is posted in the chat where it was asked, so a PC without Box Health (the Windows employee edition) hears it too. An admin who disagrees with a hold says "install the held update anyway": the same kind of card repeats why it was held, and nothing is installed before the yes. No new screen.
- **Could not be tried** (the AI is down, the copy would not start, too little time) is held too, with the reason, never installed on a guess. A company with fewer than 3 finished tasks has too little to try it on, so its updates install as before.
- **Contained.** The copy gets the AI line and nothing else: not the vault key (so no stored secrets), no mail sending, no schedulers, no background updates, none of the box's other `ERGON_*` settings. It is deleted afterwards, also on a crash. The time is bounded (10 minutes in all, 4 minutes per task) and the cost is a few cents.

Code: `src/update_replay.rs` (the check), `src/update.rs` (when it runs, the held state), `scripts/update_replay_proof.py` (the real-model proof). Tests: `tests/update_one_click.rs`, which runs the real program as a separate process, once with a build that makes every task worse (held, file untouched), once with a clean build (installs), and with the AI down.

**Real-model proof** (`scripts/update_replay_proof.py`, run on GitHub with DeepSeek V4.1 Flash, on a company of 9 finished tasks made with the real AI): two planted faults, one in reading (`read_file` shows only the first 3 lines) and one in saving (`write_file` keeps only the first 2 lines), each offered twice, and a clean build offered twice, all through the real update route with only GitHub stood in for.

| Offered | Result |
|---|---|
| Fault in reading, twice | Held both times (2 of 9 and 1 of 9 tasks worse); file untouched, scratch copy gone |
| Fault in saving, twice | Held both times (1 of 9 tasks worse, both times the meeting summary, which lost its figures) |
| Clean, twice | Installed both times ("Tried on 9 of your recent tasks: none got worse."); no false hold |

Time: 140 to 180 seconds for a clean build, 330 to 640 seconds when held (the held ones are tried twice and rerun on the running build). AI use: about 42 calls and 200,000 tokens for a clean check, 55 to 97 calls and 310,000 to 570,000 tokens when held; at the per-task cost measured earlier for this model that is roughly 4 cents and up to about 10 cents (an estimate, not a bill). Small numbers: 6 trials, one company, one AI; times move with how busy the shared AI line is. An earlier run, before the check looked at the figures in saved files, held the reading fault only 1 of 2 times: the AI worked around it with twice the steps and landed on the same figures, which is why saved files are now checked and why "same answers, far more steps" is listed above as not held.

**The cost hold on the real model took four rounds, and the first three did not pass.** Same company, same AI, one more planted fault each time; every number below is from the run, nothing is rounded in our favour.

| Round | What happened |
|---|---|
| 1 (busy AI, 3 times slower than usual) | 8 of 8 as expected, but the cost comparison never ran (no time left after the tasks), so it proved nothing about cost. It now gets 3 minutes of its own. |
| 2 | The comparison ran (clean builds: steps ×0.91, tokens ×0.93, time ×0.67 over 6 to 8 tasks). A reading fault (×1.39 steps, ×1.45 tokens) and a slowness fault (6 seconds a tool call, ×1.63 wall time) were **not held**: under the margins, on purpose. 2 of 3 clean builds were **falsely held** on the meeting summary, by the rule that a file coming back under half its size is worse (too tight for prose). Now a quarter, and a small file says nothing. |
| 3 | 2 of 6. A build with 4 KB of filler after every tool result and a saving fault were **installed**: the first got no comparison at all, the second was 2.1× the steps and 2.8× the tokens but only some tasks save, and the typical task was fine. One clean build was **falsely held for time alone** (4.2× the wall time, steps ×1.00, tokens ×1.01: the shared AI line was slow, not the build). One clean build was held on a note task the AI does only now and then. |
| 4 (after fixes: time counts only what the build spends itself, a third of the tasks must be up, the running build must do a task twice in up to three tries) | 5 of 6. Held: filler build (tokens ×1.7 over 5 tasks), saving fault (steps ×2.3, tokens ×3.1 over 8 tasks), slow tools (own time ×4.8 over 7 tasks). Installed: 2 clean builds (steps ×1.4 and ×1.04, tokens ×1.3 and ×0.96). **Falsely held: 1 clean build**, on "which vendor had" with different figures, by the answers check, not the cost check. |

What this does and does not show. The three kinds of costly build we planted were each held once, and both clean cost comparisons in round 4 stayed under the margins (a third clean build was held before any comparison); that is one try each, on one company of 8 or 9 tasks, with one AI. It does **not** show a low false-hold rate: counting every clean build offered in rounds 2 to 4, 5 of 10 were held, most for reasons since changed, and the last one (a task whose answer differs on the new build three times while the running build does it twice) is not explained. One guess, not tested: the copy the new build works on already holds the files earlier replayed tasks left behind, while the running build is tried on a fresh copy for the one task it is asked about. A false hold is the safe way to be wrong (nothing installs, the admin sees the reason and says "install the held update anyway"), but a wrong hold on one clean build in six would be tiresome in daily use. Faults under the margins (a 1.4× rise in steps, a 1.6× slowdown) are deliberately not held. Time is measured as what the build spends itself, so a slow AI cannot hold a version back, and a build that makes the AI slower shows in steps and tokens instead. Cost of a round: about 2 to 10 minutes and 250,000 to 850,000 tokens per offered build on a busy line.

**Windows** (by-screen on the lab PC, build from before this change, so the cost hold and the chat answer were not on it): a good update installed in about 2 minutes; a build with a planted fault was held in about 6 minutes, but the cause was not isolated (one task also "did not finish" under the shared AI's rate limit); "install anyway" installed in 8 seconds. Edge cases were not run. That trial found the problems fixed here: the card pointed at a Box Health screen a PC does not have, "restarts" meant the PC restarting, the chat said Done too early, a file cut short could pass, an update request was replayed as a task, and a PC without accounts could not ask. **The build with these fixes has not been tried on Windows yet.**

**Not proven yet:** the Windows service-restart path of the build with these fixes, and a held build on a company with many people (the check runs each person's tasks as that person on the copy, but only 2 at a time).

## Every PC updates in rings

A version that passed the box's own check still meets real PCs, so it goes out a few at a time and stops by itself when one goes wrong. The box only decides *which version, to which PC, and when*; each PC updates itself through its own Ergon, so the signature check, the kept copy of the old build, the trial start and the swap-back after a bad start are the ones above, not a second copy of them.

- **Rings.** The first ring is the administrator's own PCs plus any PCs the administrator names ("make Ray's PC and mine take new versions first", one card). Everyone else is the last ring. With nobody named, everyone is one ring and still goes in batches.
- **Soak.** The last ring is told only after at least one first-ring PC has run the version cleanly for six hours (running, service up, no trial left, nothing staged). Then ten PCs at a time (the next ten when the last ten are through their trial). A PC that cannot be reached is left for later and told again after three hours.
- **Red stops it.** If any PC puts a version back by itself, that version is stopped for every PC not yet told: one card ("Update 0.52.1 stopped") and one phone alert say which PC went back and that nobody else has been told. A newer version starts fresh. The only way past a stop is a plain "update everyone to 0.52.1 anyway" (a card), and "pause updates" holds everything until "resume".
- **Where it shows.** Nothing new to learn: the IT desk's "Updates and patching" line in Box Health says how many PCs run the newest version and which wait and why; admins can ask "which PCs are behind and why?" (admin-only `pc_updates` table); the asks are `request_it_change` kind `rings`.
- **The PC agent keeps up.** The node agent that connects a PC to the box is part of the same program; when its PC's Ergon has moved on it starts itself again as the new build (on Linux in place, on Windows by exiting so the task scheduler starts it).

Code: `src/update_rings.rs` (both sides), the `update.install` / `update.report` calls in `src/remote_tunnel.rs`. Tests: `tests/update_rings.rs` runs a box and five PCs as real separate processes (each PC: its own Ergon and its own node agent, a service-manager stand-in, the real tunnel, GitHub stood in for): pilots named by an admin and refused for a member; the first ring updates, the rest wait through the soak, then go two at a time; every node agent restarts itself as the new build; a build that dies after its first start is swapped back on both first-ring PCs, one card and one alert, the rest untouched; "go anyway" tells the rest; a pause holds a good version and resuming releases it.

**Not proven yet:** a Windows run (ring one updates, a red stop, a bad build swaps back; planned on a lab VM), a real-model run of the plain-words asks, and fleets of hundreds (the soak and batch sizes are set for a company of tens). **Known limits:** a person can still press Update on their own PC; GitHub allows 60 anonymous looks an hour per address, which many PCs behind one address can use up; a PC whose own Ergon asks for a sign-in on its own address cannot be updated by the box; a build that dies before it reaches the swap-back check cannot put itself back; there is no evening-only window yet.

## What is deliberately not built

- A box's own agent editing the code it runs on. Only the maintainer (above) changes Ergon's code, in CI, for small fixes outside the safety areas; anything larger waits for a person.
- Changing approval, sign-in, backup or audit rules by proposal.
- A model that rewrites its own test cases.
- Anything that sends private data out of a company, even anonymized, without an administrator's yes.
