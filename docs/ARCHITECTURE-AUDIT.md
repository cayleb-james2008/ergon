# Ergon architecture audit (Dec 7), ranked by damage

Measured on main at 17e1421: 137k lines of Rust in 98 top-level modules, 18k lines of React.

1. **The agent's tool list is hand-written prose in lib.rs (about 70 tools, ~25 KB prompt; rarely used tools are folded away by re-parsing that prose).**
   Each tool lives in four unsynced places: the prompt text (lib.rs ~2259), the dispatch match
   (tools.rs, 64 arms), the "what I'm doing" label (lib.rs ~2958), and approval/risk lists (lib.rs ~3820,
   tripwire.rs ~2420). Adding or swapping a tool means editing all four by hand; a missed one silently
   skips approval. The protocol is "reply with one JSON object" in free text, not typed tool calls, so
   no schema checks, no parallel calls, and the stable part of the prompt can't be cached well.
   Fix: one tool registry (name, args, description, label, risk, admin-only). Prompt, labels and
   approval lists are generated from it; only a small core set is always shown, the rest found on demand.

2. **State is ~250 hand-rolled JSON files behind ~45 global `static Mutex<()>` locks (93 lock sites).**
   Every module re-invented load/lock/atomic-write. One global lock per subsystem means every person and
   every company in the process queues behind each other, which is exactly what stops "hundreds of agents".
   A per-path lock helper (`path_lock`) already exists and is only used in places.
   Fix: one small document-store helper (per-file lock, atomic write, backup on corrupt) and move
   modules onto it; no database change needed yet.

3. **No single "company" unit.** A company's customizations are scattered: library.json, tool packages,
   skills, plugin settings, desk data, prompts/overlays, connector settings. Nothing can export or swap them.
   Fix: a company preset file (one archive, versioned manifest, secrets never included) with export,
   import-preview and apply. Building this first because it is purely additive.

4. **Company-specific code lives in core.** `src/desk/` (estimating, mail routing, orders, leads with
   warehouse/estimator rules) and `routes_desk.rs` are compiled into every box. Company apps should be
   library items that come in with the preset. Fix: desk becomes a preset content pack; core keeps only
   the generic hooks (shared records, mail connector, library apps).

5. **Four overlapping catalog layers:** library.rs (items), baseline.rs (starter items), plugins.rs +
   plugin_registry.rs + plugin_cloud.rs (4.6k lines, apps/connectors), skill_catalog.rs (skills metadata).
   Same idea (named, versioned, installable thing with a source) implemented four ways.
   Fix: one catalog item type with a `source` (built-in, preset, registry, agent-made); the others
   become loaders into it.

6. **God files.** lib.rs 6.9k lines holds agent loop, prompt, thread store and config; connectors.rs 5.4k;
   tools.rs 2.9k; ManageApp.tsx 2.6k lines. Fix by extracting along the seams the work above creates
   (prompt builder, thread store, tool registry), not as a standalone reshuffle.

7. **Docs drift:** ARCHITECTURE.md still describes an older module map (e.g. says Rune skills catalog of 12,
   no registry, no preset). Update with the changes.

Order of work: 3 (preset) -> 1 (registry) -> 2 (store, module by module) -> 4 -> 5 -> 6/7.
Constraint: nothing merges to main before the demo bundle is built; all work is on a branch.

## Status (Dec 8)
- Done: company preset (3), tool registry (1), and the state locks (2). No `static Mutex<()>` is left in `src/`: every
  save locks the file it changes (`lock_file!` / `tools::path_lock`), so one person's save never waits on another's.
  Company-wide files still have one lock each (the company's own mail log, its nodes, its improve folder), which is
  right for a file everyone shares. `live_runs.json` is now one file per person (`live_runs/<person>.json`).
  Measured in `evidence/locks/README.md`.
- Next wall at very high load: the company mail log (`company/desk/mail.json`) is one file that every inbound mail
  rewrites whole; it belongs with step 4 (desk out of core).
- Not started: desk out of core (4), catalog layers (5), god files (6).
