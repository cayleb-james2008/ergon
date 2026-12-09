# Item 5 Proof — Workflows Across People

Real-model proof (`deepseek-v4.1-flash`) covering company-wide notice-and-build, cross-person pipelines (`company/pipelines/` via `agent_handoff`), shared run history isolation, and measured time savings.

## Artifacts

- [run.md](run.md) — full `scripts/notice_proof.py` output report (`cards_sent: 7`, `chain_cards_sent: 1`, `shared_tools_built: 1`, `wrong_merges: 0`, `tools_built: 4`, `tools_passed_tests: 4`, `minutes_saved: 39.49`).
- [notice_proof.json](notice_proof.json) — machine-readable metrics and per-check booleans (`37/43` checks passed in combined run; all cross-person chain, shared parameterized tool, control non-merge, handoff execution, visibility/RBAC, zero private-memory leak, and measured-time checks passed; 1 legacy single-person scenario `reorder list` timed out waiting in combined run after passing `10/10` in 39s standalone).

## Cross-Person Outcomes Verified (Real Model)

1. **3-Role Producer -> Consumer Chain (`ivy-intake -> fay-pricing -> gus-dispatch`)**:
   - Detected across 2 completed training flows (`harbor`, `beacon`) matched by file kind/client/timing.
   - Sent **1** coordinated `chain_offer` card (`dc1796830258626-0`) shared across all 3 owners (`wrong_merges: 0`).
   - Approving once settled the card across all 3 owners and persisted the parameterized company workflow (`company/pipelines/pipelines.json`).
   - Executed end-to-end on fresh client `cedar` via `POST /api/company/pipelines/:id/run` (`agent_handoff` step ownership & attachments), visible to all 3 owners + admin, `403` to outsider `ned`, and `0` private memory sentinel leaks in run history.
2. **3-Person Same-Job Consolidation (`alex-north` 5%, `blair-south` 8%, `casey-west` 6%)**:
   - Built **1** shared parameterized tool (`Branch sales tax`, params `["input_file", "tax_rate_pct", "out_file"]`) instead of 3 separate tools; passed `2/2` parameter verification tests.
   - All 3 employees' subsequent runs called the **same** library tool ID with accurate branch tax outputs, recording `minutes_saved: 39.49` via `/api/improve/report`.
3. **Unrelated Keyword-Overlap Control (`paul-ledger` vs `quinn-comms`)**:
   - Both shared `"weekly harbor order"` in task descriptions with incompatible schemas/jobs; **0** cross-person merges (`wrong_merges: 0`).
