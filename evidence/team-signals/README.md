# Team Agents & Signal Triggers Runtime Evidence

- **Claim**: `SIGNALS-1` (Promise `3` — Standing Team/Role Agents & Real Runtime Signal Triggers)
- **Model**: `deepseek-v4.1-flash` via `./scripts/lab/aislot --max 30m`
- **Artifacts**: [signals_proof.json](signals_proof.json), [scripts/signals_proof.py](../../scripts/signals_proof.py)

## Real-Model Proof (`8/8` scenarios passed, `ok: true`)

Executed against a live `ergon` binary in an isolated data dir without manual `POST /api/signals/emit`:

1. `no_event_no_action` — Unmatched inbound mail: `fired = 0`, `handoffs = 0`, `cards = 0`.
2. `signal_invoice_received_and_dedup` — Inbound invoice email fired `Rule Invoice` once -> routed `hand_off` to `role:Billing` through standing `Billing Desk Agent` (`expert`) -> 1 card for Lena; identical replay deduplicated (`trigger_count = 1`, `cards_created = 1`).
3. `signal_support_spike_coordinator` — Inbound support spike email fired `Rule Support Spike` once -> `role:Support` `Support Coordinator` (`coordinator`) split handoff across `["dana-whitfield", "marcus-bell"]` (`trigger_count = 1`).
4. `signal_renewal_window_workflow` — Inbound renewal email fired `Rule Renewal` once -> dispatched workflow step `workflow:renewal-prep#1` -> 1 card for Joe (`cards = 1`).
5. `signal_sla_breach_imported_overdue_and_dedup` — Imported `overdue_invoices.csv` row (`status=overdue`, `days_overdue=18`) fired `Rule SLA Breach` automatically -> `role:Billing` -> 1 card for Lena; re-running import deduplicated (`cards = 1`).
6. `signal_file_dropped_watched_folder_and_dedup` — Dropping `shipment-101.txt` in a `folder_watch` dir fired `Rule File Dropped` automatically -> `role:Warehouse` -> 1 card for Marcus; dropping identical content `shipment-101-copy.txt` deduplicated (`cards = 1`).
7. `signal_workflow_step_done_approval` — Approving Lena's invoice card emitted `workflow_step_done` automatically -> fired `Rule Workflow Step Done` -> `role:Warehouse` -> 1 card for Marcus (`cards = 1`).
8. `runtime_sharing_dial_donts_and_bridge` — `private` (`400`) and `shared_knowledge` (`400`) blocked cross-person handoff execution; `donts_policy` blocked `"auto-refund"` / external commitment output (`donts_blocked = true`); `bridge` archetype copied clean confirmed PO fact to Billing (`201`) while failing closed on private sentinel leakage (`400`).

## Implemented Runtime Changes

- **`src/team_agents.rs` & `src/lib.rs`**:
  - Removed unused `common_work` archetype (kept `expert`, `bridge`, `coordinator`; legacy stored `"common_work"` normalizes to `"expert"` on load).
  - Bound standing agents to `role_queue` and `workflow_step`, enforced `sharing_dial` (`private`, `shared_knowledge`, `shared_agent`) before invocation, injected `render_governance_prompt` into the recipient agent loop, and fail-closed guarded tool calls (`enforce_tool_call_policy`) and final responses (`enforce_agent_action_policy`) against `donts_policy`.
  - Persisted policy-checked cross-team facts for `bridge` (`company/team_bridge_facts.json`) and staged them into target team workspaces.
- **`src/agent_handoff.rs`**:
  - Routed `hand_off` (`person`, `role:<r>`, `workflow:<id>#<step>`) and signal-triggered handoffs through `execute_team_agent_handoff`; `coordinator` splits tasks across assigned `member_ids`; `workflow:` completion emits `workflow_step_done`.
- **`src/signal_triggers.rs` & runtime callers**:
  - Added `"workflow_step_done"` to `SUPPORTED_SIGNALS`, deterministic `event_key` deduplication (`seen_keys`, capped at 2000), and `dispatch_matched_rules` (`target_workflow_id` / `target_handoff_to`).
  - Wired real emitters without manual `POST /api/signals/emit`: inbound mail (`src/desk/mod.rs`, `src/server/background.rs`), `folder_watch` (`src/server/background.rs`), imported table scan (`src/import.rs`, `src/server/routes_company.rs`), approval settlement (`src/server/routes_desk.rs`), background `watch::check_signal_triggers` (`src/watch.rs`, `src/server/routes_manage.rs`), and workflow step completion (`src/pipelines/executor.rs`, `src/company_workflows.rs`).

## Deterministic Tests

Run via `env -u RUSTUP_TOOLCHAIN CARGO_TARGET_DIR=/home/cayleb/Work/scratch/ergon-vision/cargo-target ./scripts/lab/heavy cargo test --locked --test team_signals_runtime --test enterprise_workflows_v050 --test agent_handoff`:

- `tests/team_signals_runtime.rs`: `2/2` passed
- `tests/enterprise_workflows_v050.rs`: `3/3` passed
- `tests/agent_handoff.rs`: `6/6` passed
