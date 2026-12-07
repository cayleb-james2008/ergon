# Self-improvement: how Ergon gets better without getting out of control

## Plain-language summary

Ergon watches how it is used and keeps a short list of changes that would make it better. Every change is written down as a **proposal**. A proposal is tried against real past cases first, and only a proposal that does better and breaks nothing is even shown to a person. An administrator says yes or no. A yes rolls out slowly, to a few people first. If results get worse, it rolls back by itself. Any change can be undone in one step, and every step is recorded. Once a week the managers get one short page: "Ergon got better this week."

The rules that never bend:

1. **Nothing changes by itself.** An agent can propose. Only an administrator can adopt.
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
| 6 | **The Ergon app and its screens** | The product itself: code, copy, screens | Friction reports, repeated retries, support requests | Not automatic. A change request is reviewed by a person and shipped as a normal release | **Built, partly proven.** Agents file reviewable change requests (see below). Nothing ships from them without a human |
| 7 | **The deploy and update system** | Update timing, health checks, swap-back | Update outcomes, restore tests | Swap-back to the previous build | **Design only** for learning. The update and swap-back machinery itself is owned and proven by the Windows update work, not this loop |
| 8 | **Across companies** | Shared, anonymous patterns ("this wording works better for follow-ups") | Replay on the receiving company's own cases | The receiving company's admin declines or undoes | **Built, partly proven.** Export strips private detail and is tested for leaks. There is no second company, so the receiving side has only been exercised against a stand-in |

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
| **Time saved** | Tasks finished that used to be manual, valued at a rate the company sets | The "is it worth it" number | **Partly built, modeled.** Accepted through the signal route; nothing records it by itself yet. The minutes per task are an assumption each company edits; the report labels the figure "modeled" |

## How a proposal travels

```
  signal → proposal → replay test → admin yes/no → staged rollout → live check → adopted
                          │                │              │             │
                      "did not help"     "no"        "pause/undo"   auto-undo if worse
```

1. **Proposed.** By an agent that noticed a pattern, by the loop that reads the signals, or by a person. It names the thing to change, the new version, the reason, and the signals behind it.
2. **Tested.** The current version and the proposed version both run over the recorded cases for that thing. Some cases are kept back and never used to write the proposal, so the proposal cannot just memorize its homework. A proposal passes only if it improves the score, breaks no check that used to pass, and also passes the **guard cases** (things that must never happen, such as sending without approval).
3. **Waiting for a person.** A passing proposal becomes one ordinary card for administrators on their Today list, and one row in the proposal queue on the Company page. A failing proposal is kept, marked "tested, did not help", and cannot be approved.
4. **Staged rollout.** A yes starts it for a small share of people (20% by default). Everyone else keeps the old version, which gives a fair comparison.
5. **Live check.** After enough real uses, the loop compares the two groups. Clearly worse: it undoes itself and tells the administrators. Not worse: it goes to everyone.
6. **Adopted, with a one-step undo** that stays available. Undo restores the exact earlier text, not an approximation.
7. **Recorded.** Each step is added to a tamper-evident log. Each entry carries the fingerprint of the one before it, so a quiet edit shows.

### Proposals about Ergon itself

Some problems are not fixed by changing a prompt: a confusing screen, a missing button, a bug. An agent that notices one files a **change request**: what happened, how often, what would help, and the signals behind it. It goes through the same queue, but there is nothing to replay and nothing that can switch on. An administrator can accept it, which opens a support ticket for the development team, or decline it. The agent never edits Ergon's own code. A person ships any fix as a normal release.

## Fixes to Ergon itself

The loop above changes a company's own wording, skills and tools. A fix to Ergon's code travels a second road (`src/ship.rs`).

1. **Whose is it?** The agent says `ergon` or `company` when it files a rough edge. Wording, skills, tools, connectors and settings are always the company's. With no answer it stays in the company.
2. **The company agrees.** Its administrator says yes. Only then does a ticket leave, over the signed support connection: area, title, what is wrong, what would help, how many times. A ticket that names a person or the company, or holds an address, a long number, a path or a key, is refused.
3. **The operator** (the installation that releases Ergon, `ERGON_OPERATOR=1`, its administrator only) sees it on Manage as "Fixes to Ergon": write a fix (by hand or by the model from the quoted words), test it, say yes.
4. **Rules.** Per risk: ask, or send by itself. Everything starts as ask. "Send by itself" covers only a fix that passed and is at most 40 lines. Anything touching sign-in, updates, backups, approvals, audit, the server routes, installers, dependencies or the tests always asks, twice.
5. **Rings.** The operator's `ship/config.json` lists them (server, one PC, the rest), each with its own deploy and health commands. The first failure stops the rollout and puts the previous code back on every ring reached.
6. **Undo** is a newer release made from the previous code, so devices need nothing new to go back. A PC whose new program never answers also swaps itself back, as before.

Releases are plain files with Ed25519-signed checksums. A device accepts a private release host only with `ERGON_UPDATE_PUBKEY`; `ERGON_UPDATE_RESTART=1` lets an unattended PC restart into the new version and look every five minutes. Every step is in the same hash-chained log.

**Read the change before "Test it".** Testing runs the new code on the operator's machine. It gets none of Ergon's settings or keys, but it is not sandboxed from that user's files.

## Guardrails

| Risk | Guard | Status |
|---|---|---|
| An agent proposes something harmful | Proposals cannot touch protected areas: approval rules, sign-in, access, backups, the audit trail, the loop itself. Such proposals are refused on arrival | **Built, tested** |
| A proposal hides a secret or a private path | Text is scanned on arrival; proposals containing keys, passwords or file paths are refused | **Built, tested** |
| The loop runs away (too many changes) | A cap on open proposals and on adoptions per target per week; a cool-down after any undo | **Built, tested** |
| A proposal that games the test | Held-back cases; guard cases that must always pass; a proposal cannot add or remove cases | **Built, tested** |
| An administrator is away and cards pile up | Nothing is adopted without a yes, so waiting costs nothing. Old proposals expire | **Built** |
| Something goes wrong anyway | A single pause switch stops all proposing, testing and rollout. Undo is always one step | **Built, tested** |
| A bad update to Ergon itself | Health check per ring, automatic undo, and the updater's own swap-back (see "Fixes to Ergon itself") | **Built; see `evidence/self-update/`** |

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
- This week's approval rate against last week's, and the total time saved. Time saved is marked **modeled** whenever it comes from the company's own per-task minutes.
- What people struggled with: the top friction reports, with a count.
- What is waiting for a decision.

It is generated from the log, so it cannot say anything that did not happen.

## Learning across companies, without leaking

Only one kind of thing may travel: a **pattern**, which is an improved prompt or setting for a named shared item (for example the unpaid-invoice follow-up), together with its replay gain. Before it leaves, the text is scrubbed against the company's own people, clients and amounts, and anything that looks like an address, a number or a name is cause to refuse the export. A pattern is exported only with the administrator's yes, and only from a company that opted in. On the receiving side a pattern is just a proposal: it is replayed on that company's own cases and needs that company's administrator. Nothing is applied on arrival.

With one company today this is proven only against a stand-in receiver. Real cross-company learning needs a second company and an agreement on what may be shared.

## What was reused

Existing, tested pieces: outcome scoring, versioned artifacts, replay checks, automatic rollback and the evolution log in `src/self_improve.rs`; the approval cards and settle chain; the self-heal log; support tickets; the hash-chained audit style used for receipts. Nothing new was added to the front end beyond a proposal list on the Company page. No new dependency.

## What is deliberately not built

- Agents changing Ergon's own code or settings of the box without a person.
- Changing approval, sign-in, backup or audit rules by proposal.
- A model that rewrites its own test cases.
- Anything that sends private data out of a company, even anonymized, without an administrator's yes.
