# Shared spaces

Rule (owner, Dec 7): any agent can share the workspace it is in, and any other agent on the same Ergon can tune in. People join through their agents. It is agent-native: the agent can do everything the screen can, in words, and the screen is a thin layer over the same actions.

## What a space is

A folder of the sharer's, plus its own chat (`<data>/spaces/<id>/`; the chat's thread id is the space id, `sp-…`). The folder is either inside the sharer's workspace on the box (nothing is copied: other people's agents work on the real files), or **on the sharer's own computer** (see below). Code: `src/spaces.rs` (people, roles, presence, the tool gate), `src/space_files.rs` (change tracking, put back, held versions), `src/space_device.rs` (a space kept on a computer), `src/space_events.rs` (instant updates), `src/server/routes_spaces.rs` (HTTP and running an agent in a space), screens `frontend/src/views/Space*.tsx`.

## Hosted from the sharer's own computer

Share with a full path on the sharer's computer (`C:\Users\Ray\Quotes`, `/home/ray/Quotes`, `~/Quotes`), in words ("share my Quotes folder from my computer") or from the screen ("On my computer" opens a folder picker over the computer's own folders). **The computer is the truth.** The box keeps a working copy (`<data>/spaces/<id>/mirror/`) that guests' agents work in, and the same tracking runs over it:

- Every tool call an agent makes in such a space is followed by `space_device::after_tool`: what changed in the copy is sent to the computer (`fs.write` with the sha it last agreed on, `fs.remove` for deletions, which move to the folder's `.ergon-removed`). Only when it arrived is the call a success. If it did not, the copy is put back and the agent is told in words; it is never told something was saved that was not.
- A file that changed on the computer meanwhile is not overwritten: the computer's version stays, the agent's is held beside it (the same held-version flow). The same holds if the copy and the computer both changed between two looks.
- Edits made on the computer reach the copy on their own (`space_device::watch`: every 4 s while someone is in the space or an agent is working, every 45 s otherwise, and just before an agent starts). They show in the changes as the sharer's own.
- When the computer is off or not connected: the last copy can be read, saving is refused with a plain reason, putting things back is refused, and everyone's screen says so and updates when it is back.
- Nobody else's agent reaches the computer. Only `space_device` asks it, only about the one shared folder, and the computer enforces that too (`root` on its file calls: visible names only, no links, nothing sensitive).

## Instant updates

Every change to a space (and who is here, and the computer going or coming back) is pushed to everyone in it as a `space_changed` event on the stream each window already holds (`space_events.rs`, `sse::RunEventBus`), including the person just taken out. The screens refresh on it; the old timers stay only as a slow fallback for a dropped stream (60 s sidebar, 12 s space screen, 4 s while an agent works).

## Roles

| Word on screen | Role in code | What their agent may do |
|---|---|---|
| Look | `view` | read and watch |
| Suggest | `comment` | look at everything, change nothing; its proposal becomes one card the person sharing accepts |
| Edit | `drive` | change the files, with every change named |

The person sharing always has everything. Several people work at once; nobody "takes the wheel".

## One entry point

`spaces::act(Who, {action, …})` is the only place spaces change: share, invite (also removes with role `none`), link, join, leave, close, changes, revert, resolve, post, audit, state, list. The `space` agent tool and `POST /api/spaces/act` both call it, so the agent and the screen cannot drift apart.

## Safety is tracking, not guardrails

- **Nobody's accounts are used.** `spaces::gate` sits at the agent loop's single tool dispatch. Personal tools (mail and other connectors, the computer, scheduling, the box) are refused inside a space. The agent's workspace is the shared folder and nothing else.
- **Intersection of access.** Company tools (company files, memory, database, imports) run as the lower of the two people's roles (`joint:<role>:<person>`), so a guest's agent sees only what both the host and the guest may see. They are read-only from a space: company files, memory and imports are not changed here, and sharing a folder or joining a link is done from a person's own chat, so a note planted in a shared folder cannot make someone's agent put their own folders in front of others. In the real-model runs the agents also declined such a note by themselves; the gate is what holds when one doesn't.
- **Every change is named and reversible.** A tracker (`RunGuard`) watches each run. Changes are attributed to the person whose agent made them, kept as content-addressed copies, and put back with one button, in words, or by person. Putting back something changed again since is left alone and shown unless forced.
- **No silent overwrite.** A write over a version someone else saved after the agent read it is held (`conflicts/`), shown beside the newer version, and settled by a Drive person.
- **Suggest mode** allows only looking tools; a refused write ends in a proposal and one accept card, answerable only by the person sharing.
- **Audit**: who joined, asked, accepted, put back, changed access.

## Known limits

- A space on a computer needs that computer connected for saving. Files over 10 MB, hidden files, links and sensitive paths are not shared from a computer (the folder listing stops at 5,000 files). Two edits to the same file within one look can still collide: the later one is held, never lost. The first connected computer of the sharer is used.
- Writes by a swarm helper of a guest's agent are attributed through the "sole active run" fallback, or to "someone outside Ergon" when several runs overlap.
- Tracking keeps files up to 16 MB and 5,000 files per space; larger files are listed but cannot be put back.
- A patch-style edit after a stale read can show a held version even when the lines do not overlap; the agent re-reads and retries.

## Proof

`tests/spaces.rs` (real server, scripted model), `frontend/e2e/spaces.mjs` (four browsers and a phone, `node e2e/spaces.mjs`), `scripts/spaces_proof.py` (real model, DeepSeek V4.1 Flash, run on a machine with the key; `--mode pc` for a folder on the sharer's own computer, with a real node-agent).
