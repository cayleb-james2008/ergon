# Ergon v0.50 Frozen Wire Contracts

Authoritative contract for `swarm-builder`, `agent-rsi-builder`, `remote-ops-builder`, and `frontend-builder`. Do not rename these JSON keys or SSE event names without lead coordinator approval.

## 1. Unified AG-UI SSE Envelope (`GET /api/runs/stream`)

Single `EventSource` per client. Every frame includes `seq`, `event`, `run_id`, `thread_id`.

| Event Name | Payload Shape |
|---|---|
| `status` | `{ thread_id, active_runs, unread_decisions, connected_nodes, mode }` |
| `run_started` | `{ run_id, thread_id, task, ts_ms }` |
| `thought_delta` | `{ run_id, thread_id, swarm_id?, agent, id, stage, text, elapsed_ms, done, ts_ms }` |
| `token_delta` | `{ run_id, thread_id, delta, step_index, ts_ms }` |
| `step_start` / `step_done` | `{ run_id, thread_id, step_index, tool, label, ok?, elapsed_ms?, ts_ms }` |
| `agent_tool_activity` | `{ swarm_id?, thread_id, agent, tool, target, state: "running"|"done"|"error", ts_ms, model }` |
| `file_written` | `{ run_id, thread_id, path, sha256, ts_ms }` |
| `ui_card_upsert` | `{ thread_id, message_id, card: UiCard }` |
| `ui_card_resolve` | `{ thread_id, card_id, status, card: UiCard }` |
| `approval_parked` | `{ decision_id, thread_id, tool, path, summary, impact, risk_tier }` |
| `swarm_board_msg` | `{ swarm_id, seq, ts_ms, agent, channel, kind, text, captures? }` |
| `swarm_member_state` | `{ swarm_id, name, role, state, model, channels, workspace_mode, last_post_seq }` |
| `swarm_plan_updated` | `{ swarm_id, version, goal: { title, line }, tasks, threads }` |
| `swarm_capture` | `{ swarm_id, worker, url, caption, ts_ms }` |
| `ticket_updated` | `{ ticket_id, status, filed_by, person_id, remote_active, resolution? }` |
| `node_status` | `{ node_id, owner_person_id, status, os, arch, remote_active, lease_holder?, latency_ms? }` |
| `harness_updated` | `{ person_id, scope: "personal"|"promotion_queued", item_id, version, summary, rolled_back }` |
| `run_finished` | `{ run_id, thread_id, status, summary, ts_ms }` |

## 2. Strict A2UI Card Catalog (`src/contracts.rs`)

Validated on backend (`UiCard::from_json`); zero raw HTML/JSX.
- `PermissionGateCard`: `{ id, kind, decision_id, title, summary, impact, risk_tier, diff_preview?, status }`
- `SetupWizardCard`: `{ id, kind, plugin_id, app_name, auth_kind, oauth_start_url?, fields, status, connected_label? }`
- `SwarmProgressCard`: `{ id, kind, swarm_id, title, stage_label, stages, workers, active_thought?, latest_capture_url?, status }`
- `DeliverableCard`: `{ id, kind, title, path, file_kind, summary, citations, download_url }`
- `DataOutputCard`: `{ id, kind, title, format, columns, rows, series, summary? }`
- `SupportTicketCard`: `{ id, kind, ticket_id, title, status, filed_by, remote_active, resolution_summary? }`
- `QuickChoiceCard`: `{ id, kind, prompt, choices: [{ id, label, description? }], selected_id? }`

Card Action Endpoint:
- `POST /api/ui-cards/:id/action` -> `{ action: "approve"|"deny"|"revise"|"submit"|"choose"|"dismiss"|"oauth_complete", decision_id?, choice_id?, note?, values? }`

## 3. Native Swarm Engine API & Tools

- Agent Tools: `swarm`, `post_message`, `read_board`, `swarm_wait`
- HTTP Routes:
  - `GET /api/swarms` -> `{ ok, swarms: [SwarmSummary] }`
  - `POST /api/swarms` -> `{ ok, swarm }`
  - `GET /api/swarms/:id` -> `{ ok, swarm, plan, members, board, captures }`
  - `GET /api/swarms/:id/delta?since=N` -> `{ ok, head, messages, members, plan, captures }`
  - `POST /api/swarms/:id/plan` (optional `If-Match`) -> `{ ok, plan }`
  - `POST /api/swarms/:id/message` -> `{ ok, message }`
  - `POST /api/swarms/:id/workers/:name/model` -> `{ ok, member }`
  - `POST /api/swarms/:id/kill` -> `{ ok, swarm }`
  - `GET /api/swarms/:id/captures/:worker/:file` -> image bytes

## 4. Persistent Main Thread, Harness Steward & Management App Routes

- `GET /api/session/bootstrap` -> `{ ok, mode: "employee"|"manager", person, main_thread, tasks, files, active_swarm?, harness_summary, tickets, nodes }`
- `POST /api/chat` -> `{ ok, run_id, thread_id, queued: true }` (or immediate reply when synchronous test mode)
- `GET /api/harness/status` -> `{ ok, overlay_skills, promotions_pending, radar_count, recent_events, metrics }`
- `POST /api/harness/reconcile` -> `{ ok, applied, queued_promotions, rolled_back }`
- Management (`RequireAdmin` / `--mode manager`):
  - `GET /api/management/nodes`
  - `GET /api/management/tickets`
  - `POST /api/management/tickets/:id/delegate` -> spawns autonomous `TicketSolver` swarm (`diag-scout` -> `fixer` -> `verifier`)
  - `GET /api/management/tickets/:id/swarm`
  - `POST /api/management/nodes/:id/action` -> remote screen/a11y/input/exec over reverse tunnel
  - `POST /api/management/nodes/:id/disconnect` -> emergency session cut
  - `GET /api/management/audit`
  - `GET /api/management/promotions`
  - `POST /api/management/promotions/:id/approve` | `/reject`
  - `GET /api/tunnel/ws` (RFC 6455 WebSocket upgrade authenticated by mTLS / Ed25519 device signature + `X-Ergon-Timestamp` + nonce)
