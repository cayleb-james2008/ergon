# Company Org Structure & Escalation Evidence (`ORG-1`)

## Summary
Implemented `src/company_org.rs` (`<root_data_dir>/company/org.json`, `0600` atomic writes, `lock_file!` concurrency guard) with:
- **Teams**: `id`, `name`, `lead_id`, `members` with strict membership enforcement.
- **Reporting lines**: `person_id -> manager_id` (`manager_of(person_id)`) with reporting-cycle validation.
- **Data-driven role-to-permission map**: loaded from `company/org.json` (`permissions`) and merged over the 6 built-in roles (`admin`, `pm`, `ae`, `office`, `installer`, `member`) so existing 6-role boxes work unchanged without `company/org.json` while custom roles and permission overrides resolve through `src/auth.rs` and `src/server/mod.rs`.
- **Shared memory & Company DB**: `team:<name>` scope in `company_memory.json` (strict membership enforcement; non-members see `0` `team:<other>` rows across `/api/company/memory`, `query_company_db`, MCP, and system prompts) and `org` table in `query_company_db` (`src/company_db.rs`, `src/tool_registry.rs`).
- **Team handoffs**: `hand_off` (`src/agent_handoff.rs`) resolves `team:<name>` to the team lead (or next team member when the sender is the lead).
- **Manager escalations**: permission-denied employee requests escalate as `org_escalation` decision cards in `manager_of(person_id)`'s `/phone` / Today inbox (`/api/brief`, `/api/decisions`, `/api/today`) and execute or remain blocked on manager approval/denial (`src/records.rs`, `src/server/http.rs`, `src/server/routes_company.rs`, `src/server/routes_runs.rs`).
- **Preset portability**: `"company/org.json"` added to `src/preset.rs` `PORTABLE` and exposed via `GET`/`PUT`/`POST /api/company/org`.

## Deterministic & Integration Verification
- `tests/company_org.rs`: 3 passed, 0 failed (`7.83s`) — cross-team memory isolation + `org` table + custom role + preset export/apply, `team:<name>` handoff + manager approval/denial escalation, and 6-role upgrade compatibility without `company/org.json`.
- `tests/company_db_memory.rs`: 1 passed, 0 failed (`3.81s`).
- `tests/auth_tls_rbac.rs`: 7 passed, 0 failed (`20.82s`).
- `tests/agent_handoff.rs`: 6 passed, 0 failed (`14.31s`).
- Unit suites: `tool_registry` (3/3), `company_org` (2/2), `company_db` (7/7), `auth` (7/7).

## Real-Model Proof (`deepseek-v4.1-flash`)
Command:
`./scripts/lab/aislot --max 25m python3 scripts/org_proof.py <ergon-bin> --key-file /home/cayleb/Desktop/opencode-go-key.txt --out evidence/company-org`

Results ([org_proof.json](org_proof.json)):
- `denied_request_escalates_and_approves`: **PASS** (`11.0s`, `carol_cards: 1`, `bob_cards: 0`, `dave_cards: 0`, `alice_cards: 0`, `carol_today_events: 1`, `pre_leaked: false`, `approved_ok: true`).
- `denied_request_escalates_and_denies`: **PASS** (`5.1s`, `carol_cards: 1`, `denied_ok: true`).
- `team_handoff_and_cross_team_isolation`: **PASS** (`18.9s`, `bob_sees_office_ops: false`, `handoff_routed_to_lead: true`).
- `max_concurrent_llm_calls`: `1` (`total_llm_calls`: `9`).
