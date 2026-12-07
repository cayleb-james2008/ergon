# Shared spaces

Rule (owner, Dec 7): any agent can share the workspace it is in, and any other agent on the same Ergon can tune in. People join through their agents. It is agent-native: the agent can do everything the screen can, in words, and the screen is a thin layer over the same actions.

## What a space is

A folder of the sharer's real workspace plus its own chat (`<data>/spaces/<id>/`; the chat's thread id is the space id, `sp-…`). Nothing is copied: other people's agents work on the sharer's actual files. Code: `src/spaces.rs` (people, roles, presence, the tool gate), `src/space_files.rs` (change tracking, put back, held versions), `src/server/routes_spaces.rs` (HTTP and running an agent in a space), screens `frontend/src/views/Space*.tsx`.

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

- Hosting is on the same Ergon box as the sharer's workspace, not another machine; "tune in from another device" works because every person's Ergon app talks to the one box.
- Writes by a swarm helper of a guest's agent are attributed through the "sole active run" fallback, or to "someone outside Ergon" when several runs overlap.
- Tracking keeps files up to 16 MB and 5,000 files per space; larger files are listed but cannot be put back.
- Joining notifies by the sidebar (polled every 8 seconds), not by push.
- A patch-style edit after a stale read can show a held version even when the lines do not overlap; the agent re-reads and retries.

## Proof

`tests/spaces.rs` (real server, scripted model), `frontend/e2e/spaces.mjs` (four browsers and a phone, `node e2e/spaces.mjs`), `scripts/spaces_proof.py` (real model, DeepSeek V4.1 Flash, run on a machine with the key).
