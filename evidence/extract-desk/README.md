# Item 7: Extract Office Desk Out of Core (`G9`)

## Summary

The single-customer office desk (`src/desk/*`, `board`, `voice_words`, estimating/price-book/leads/orders/mail-desk prompt copy) has been packaged as an optional company library app (`desk-suite`, `url: "/ergon/office-desk"`, `auto_install: false`) and portable preset (`preset::desk_suite_preset`, carrying no private demo data).

Fresh non-desk companies exclude `board`, `voice_words`, `mail`/`prices`/`waiting` prompt docs, and desk-specific prompt rules, while companies with `desk-suite` / `office-desk` / `warehouse-board` installed OR existing `company/desk/` data on disk retain full desk behavior and all existing `tests/desk_*.rs` and `tests/board_tool.rs` suites pass unchanged.

## Exact Prompt Byte Metrics (Before vs After)

1. **`tool_registry` tool-list prompt (`(0..=2).map(prompt_lines_for)`)**:
   - Baseline / desk-enabled (`desk_enabled = true`): **19,043 bytes**
   - Non-desk default (`desk_enabled = false`): **17,713 bytes**
   - Drop: **1,330 bytes (-6.98%)**
2. **Unit/integration `system_prompt_for_thread` (`tests/extract_desk.rs`)**:
   - Baseline before Item 7: **34,952 bytes**
   - Desk-enabled after Item 7: **34,928 bytes**
   - Non-desk default after Item 7: **33,339 bytes**
   - Drop: **1,613 bytes** vs baseline (**1,589 bytes** vs desk-enabled)
3. **Live server system prompt sent to `deepseek-v4.1-flash` (`scripts/desk_extract_proof.py`)**:
   - Desk-enabled: **36,650 bytes**
   - Non-desk default: **34,928 bytes**
   - Drop: **1,722 bytes (-4.70%)**

## Deterministic Tests

All existing `desk_*.rs` and `board_tool.rs` test files passed **literally unchanged** (zero edits):
- `--lib tool_registry`: **4/4 passed**
- `tests/extract_desk.rs`: **3/3 passed**
- `tests/board_tool.rs`: **2/2 passed**
- `tests/desk_demo.rs`: **10/10 passed**
- `tests/desk_changes.rs`: **20/20 passed**
- `tests/desk_inbox.rs`: **1/1 passed**
- `tests/desk_leads.rs`: **1/1 passed**
- `tests/desk_learning.rs`: **1/1 passed**
- `tests/desk_security.rs`: **1/1 passed**
- `tests/baseline_library.rs`: **9/9 passed**
- `tests/company_preset.rs`: **4/4 passed**
- `tests/idea_privacy.rs`: **1/1 passed** (1 ignored real-model judge)
- `tests/security_authz.rs`: **10/10 passed**
- `tests/file_locks.rs`: **2/2 passed**

## Real-Model Proof (`deepseek-v4.1-flash`)

Executed via `./scripts/lab/aislot --max 25m python3 scripts/desk_extract_proof.py ... --out evidence/extract-desk`:
- **12/12 checks passed** (`evidence/extract-desk/desk-extract-proof.json`):
  - Before installing `desk-suite`: `/api/desk/directory`, `/api/desk/estimates`, `/api/desk/board` return `404`; `desk-suite` is in `/api/library` with `auto_install: false`; real system prompt (`34,928 B`) omits `board`, `voice_words`, `warehouse board`, `production lines A to S`, `office desk emails`, `one price book`; real model reply (`4.71s`) summarizes capabilities without desk tools.
  - After installing `desk-suite` and seeding/configuring desk: `/api/desk/*` routes return `200`; real system prompt (`36,650 B`) includes desk tools and copy; real model (`4.25s`) queries line A of the warehouse board; inbound change request (`1.15s`) holds 1 `change_packet` card and after approval files to `mock_portal.py` and delivers SMTP reply.
