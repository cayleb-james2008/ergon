# Fleet notes (read-only look, 2026-12-07)

## Where
- GitHub: cayleb-james2008/fleet (public).
- Copied here from v3.0.2 (main, pushed).
- Licence: MIT, "Fleet Contributors". Also read THIRD-PARTY-NOTICES.md and licenses/ before copying.

## Layout (top levels)
- sidecars/fleet_pane/: Node backend, built-in modules only (main, server_core, swarm_store [7,277 lines], channels, git_probe, harness_store; test/; dist/)
- frontend/src/: React 19, Vite, Tailwind 4, motion; components/, hooks/useSwarmSync.ts, types.ts, tokens.css
- skills/, agents/ (architect, verifier), rules/, CORE.md, scripts/, harness_runtime/ (Python CLI + MCP)

## How orchestration works (important)
Fleet does not contain the engine that starts sub-agents. Antigravity's built-in swarm does that.
Fleet reads that swarm's files, shows them, lets the user send notes/controls, and adds a method
(skills/fleet/SKILL.md): coordinator plans and delegates, builders in isolated worktrees,
read-only scouts, separate cold verifiers.
So Ergon can reuse the method, the data shapes and the screens, but needs its own spawning engine.

State, under <appData>/brain/<swarmId>/.system_generated/swarm/:
- members.json: map by name: {conversation_id, role: coordinator|worker|narrator, model, wake_mode, last_read_seq, workspace_mode, killed}
- board.jsonl: append-only messages, e.g. {seq, agent, text}; @mentions wake members
- plan.json: workstreams [{id, title, owner, status}], milestones, gate, risks
- view.json: attention/workstreams/milestones/risks with optional file actions
- fleet_ops.json (last 64 operator commands), fleet_state.json (acks, pins, archive)
- ../logs/transcript.jsonl per agent, for live activity
Server routes: /api/swarms, /api/swarm (+/delta, /stream, /handoff, /archive), /api/plan, /api/control, /api/nudge, /api/frame, /api/checkpoints.

## Team view
frontend/src/components: TeamTab.tsx (roster, updates, communication map), AgentDetailSheet.tsx,
ProgressTab.tsx (goal checklist, live workers, screenshots), RankAvatar.tsx (pixel avatars by rank).
Antigravity side pane via sidecar.json (SIDECAR_UI_ENTRYPOINT_AUX_PANE).

## Crown / branding
- PixelCrownLogo and PIXEL_CROWN_ROWS in RankAvatar.tsx (~line 272); used in App.tsx and HeaderBar.tsx
- Commander avatar rank is drawn with a crown (same file)
- assets/logo.svg ("Fleet Pixel Crown")
- frontend/e2e/gate.mjs asserts the crown logo is present
