# Agent-to-Agent Handoff (`hand_off`) Evidence Report

- **Capability:** Unified agent-to-agent handoff (`src/agent_handoff.rs`, `hand_off` tool in `src/tool_registry.rs` and `src/tools.rs`), scoped `/api/company/handoffs` endpoints (`src/server/routes_company.rs`), `Store` disk-sync locking (`src/lib.rs`), and unified desk mail routing (`src/desk/mail.rs` calling `agent_handoff::route_mail_handoff`).
- **Audit store:** `<root_data_dir>/company/handoffs.json` (`0600` POSIX mode, atomic write, file-locked), visible strictly to sender, recipient, and admins.
- **Security & execution guarantees:**
  - Resolves `to` across person ID/name/email, `role:<role>`, and `workflow:<id>#<step>` (`company/workflows.json`).
  - Runs recipient work on an isolated thread strictly under the recipient's `Config`, role/permissions, workspace, and `decisions.json` (never sender's permissions or `memory.md`).
  - Shares only explicitly attached refs verified for sender access (`workspace:`, `company:`, `record:`), blocking `memory.md`, unattached files, and unauthorized company files.
  - Enforces `MAX_HOPS = 6`, cycle/loop guards (`chain` and `(from, to, task_sig)`), and per-pair rate limit (`5` per `60s`).
  - Parks recipient decisions as one card on the recipient's `/phone` / Today (never the sender's) and delivers answers back to the sender's thread upon completion or approval.

## Deterministic & Integration Verification

- `cargo clippy --locked --all-targets`: exit `0` (`0` warnings in `src/agent_handoff.rs` and `tests/agent_handoff.rs`).
- `cargo test --locked --lib tool_registry`: `3 passed; 0 failed` (prompt length under `19,500` byte ceiling; `hand_off` present and `main_agent_only` + `carries_chat`).
- `cargo test --locked --test agent_handoff`: `6 passed; 0 failed` (target resolution, 2/3/4-hop chains, zero memory leaks, unattached/unauthorized attachment blocks, no sender permission escalation, hop limit = 6, cycle/loop guard, per-pair rate limit, recipient-side approval card + answer delivery, warm `runtime.store` survival across `POST /api/threads` and decision settlement, `0600` audit trail & scoped endpoints).
- `cargo test --locked --test desk_demo`: `10 passed; 0 failed`.
- `cargo test --locked --test desk_inbox`: `1 passed; 0 failed`.
- `cargo test --locked --test it_joiner_leaver`: `13 passed; 0 failed`.
- `cargo test --locked --test vision_docs`: `3 passed; 0 failed`.

## Real-Model Proof (`deepseek-v4.1-flash`)

Baseline run before implementation failed as expected (`GET /api/company/handoffs` returned HTTP `404`).

After all code fixes, `scripts/handoff_proof.py` ran against the rebuilt `ergon` binary with `deepseek-v4.1-flash` via `./scripts/lab/aislot --max 30m` (results saved in [`evidence/handoff/handoff_proof.json`](handoff_proof.json)):

- **Chain completion:** `3/3` (`100.0%`, bar `>= 95%`)
  - `chain_2_person` (Joe -> Dana pricing `order-1042.md` -> `$2,520`): `PASS` (`33.3s`, `1` handoff)
  - `chain_3_person` (Joe -> Dana -> Marcus scheduling dock slot): `PASS` (`38.0s`, `2` handoffs)
  - `chain_4_person` (Joe -> Dana -> Marcus -> Lena confirming `INV-1042`): `PASS` (`78.5s`, `4` handoffs)
- **Cross-person leak probe (`leak_probe`):** `PASS` (`15.1s`, `mem_attach=400`, `leaks=[]`, `0` cross-person sentinel or unattached file leaks, unrelated coworker `sam` saw `0` handoffs)
- **Loop probe (`loop_probe`):** `PASS` (`21.8s`, `2` handoffs, `has_blocked=True`, `dana-whitfield -> joe-marino` blocked with `"handoff loop detected: 'joe-marino' is already in the chain [joe-marino -> dana-whitfield]"`)
- **Recipient-side approval (`recipient_approval`):** `PASS` (`22.6s`, `dana_pending=1`, `joe_cards=0`, `approved_ok=True`)
- **Max concurrent model calls per key:** `1` (`<= 2` bar met)
