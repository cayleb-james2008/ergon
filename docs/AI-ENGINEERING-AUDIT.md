# Ergon against the 20-item AI engineering checklist (Dec 7, 2026)

Read from the code on `main`. **Covered** = built and a test or a recorded run shows it working. **Partly** = built, with a limit named. **Gap** = not built. File names are the evidence. Rules kept: one model only (DeepSeek V4.1 Flash, no backup model), one best way per job, core stays lean.

## Fixed in this change

| What was wrong | Fix | Proof |
|---|---|---|
| A company rule (Air-Gapped, Strict Client, one active client) was read from the person's own folder, so it bound only the first account. Every other employee's agent ran as if no rule was set. | One policy file at the company folder; a person's folder asks the company folder (`workspace_policy_path` in `src/lib.rs`). | `tests/company_policy.rs` |
| "Local only" in AI spending changed nothing: the model call never looked at it. | A call to a model that is not on this computer is refused with a plain message (`model_router::local_only_refusal`, checked in `llm::call_in_line`). | `tests/company_policy.rs` |
| Replies Ergon could not read, and model calls that failed, left no trace except a log line. | Both are recorded as signals on `model:<id>` and show in the weekly report as "Still rough". | `tests/model_signals.rs` |

## The 20 items

| # | Item | Status | What is there | Limit |
|---|---|---|---|---|
| 1 | Data pipelines | Covered | `src/import.rs` (csv, xlsx, json, mbox, vcf, documents, databases, mail, web), scheduled refresh, failed import keeps the old copy, 1M rows / 2 GB caps, OCR for scans (`src/ocr.rs`), full-document chunking (`src/search.rs`). `tests/import_records.rs`, `import_databases.rs`, `read_scans.rs`, `storage_growth.rs` | No enrichment on the way in (tagging rows with customer or job) |
| 2 | Retrieval | Partly | Hybrid search: word ranking plus a hashed-word vector, fused (`src/search.rs`); path and role filters; memory recall with four ranked lists (`src/hindsight_memory.rs`). `tests/search_quality.rs` measures it: the right file is in the top 3 for 7 of 7 questions that share words with it, but only 2 of 5 that share none, and the vector half adds nothing over word ranking there | No reranker. The vectors are hashed words, not a learned embedding model; a real one is read from `embedding_base_url` in the config file but nothing in the product sets it |
| 3 | Context | Covered | Old tool output folded and long runs compacted (`compact_messages_if_needed`, `token_economy::compact_history_tool_outputs`); a daily living digest per person (`src/context_synthesis.rs`); memory and company memory | |
| 4 | Model evaluation | Partly | Real-model scripts: `scripts/model_eval.py`, `first_asks.py`, `teach_proof.py`, `simulate.py --real-model`; blind A/B benchmarks (`src/private_evals.rs`); replay cases behind every proposed change | Grading is by reading replies; `evals/` still names an old model |
| 5 | Agent orchestration | Covered | Tools, delegate, swarm (`src/swarm/`), DAG pipelines, routines, goal loops, per-person and company memory. `tests/native_swarm_v050.rs`, `dag_pipelines_v035.rs` | |
| 6 | Tool calling | Partly | One row per tool (`src/tool_registry.rs`); every call passes `tripwire::pre_tool`; main-agent-only tools; outward actions only when asked (`src/asked.rs`); a failing tool sends its error back to the model; a loop guard stops repeats | Arguments are described in prose and checked inside each tool, not by one schema |
| 7 | Structured outputs | Partly | The reply must be one JSON object. Parsing accepts fences, prose around it, raw line breaks, DeepSeek's own markup and two tag styles (`src/llm.rs`); an unreadable reply is asked for again up to 4 times; screen cards are validated (`src/contracts.rs`) | Nothing makes the real model write valid JSON in the first place. `ERGON_JSON_MODE=1` exists but has not been tried against DeepSeek |
| 8 | Guardrails | Covered | Content-is-data fencing with injection warnings, honeytraps, bait keys, SSRF guard, held memory and library writes (`src/tripwire.rs`); phishing checks (`src/phish.rs`). `tests/tripwire.rs`, `security_*.rs`, eval 3 | |
| 9 | Model routing | Covered by choice | One model, one shared line per key with slow-down on rate limits (`src/model_gate.rs`); a personal key whose plan ran out uses the company key for the same model | The fast/balanced/deep tier router (`src/model_router.rs`) is built but not connected, in line with "no backup model" |
| 10 | Observability | Partly | Rotating JSON logs (`src/logging.rs`); per-call tokens, cost, latency, cached tokens in the usage ledger; step-by-step thoughts; hash-chained receipts; signals for errors, slow steps, retries | No prompt capture (kept private on purpose), no export to an outside tracing tool |
| 11 | Latency | Partly | Streaming, thinking switched per step, repeat reads cached, tool output folded | One tool call per model round trip; no batching of independent reads; DeepSeek's thinking level is not tuned |
| 12 | Cost | Covered | Price per call, plan-window guard that parks at 80% (`src/allowance.rs`), daily cap, per-client budget gate, spend cap on experiments, output compression | |
| 13 | Reliability | Covered | Retries with backoff and `Retry-After`, shared slow-down on 429, stall and empty-answer retry, crash resume (`src/live_runs.rs`), update swap-back, backups with a daily restore test. `tests/llm_resilience.rs`, `model_stalls.rs`, `update_rollback.rs` | |
| 14 | Security | Covered | Sign-in on by default, roles, encrypted secrets, headers, scan-ready review (`docs/ENTERPRISE-SECURITY-REVIEW.md`). `tests/security_*.rs`, `production_defaults.rs` | |
| 15 | Infrastructure | Covered | Container image, Coolify compose, one-command VPS install, Windows installer and service, Box Health (`src/watch.rs`) | |
| 16 | CI/CD for AI | Partly | Each change runs the Rust tests, the screen checks and an eleven-company simulation with a scripted model; proposals are replayed on recorded cases before adoption | No real-model check in CI (needs a model key stored as a repo secret) |
| 17 | Production monitoring | Partly | Weekly report (yes-rate this week against last, rough spots), live checks that undo a change that does worse (`src/improve.rs`), Box Health, and now unreadable replies and model failures | No alert when those rise, no latency or cost drift check |
| 18 | Human in the loop | Covered | Approval cards, decisions inbox, phone approvals, second yes for outward actions, spend gates. `tests/asked_actions.rs`, `two_step.rs`, `allowance_gate.rs` | |
| 19 | Data governance | Partly | Roles, client-folder isolation, tamper-evident audit trail, secrets and paths scrubbed from logs and memory, leaver restore window, backups with retention count | No rule for how long chats, mail and files are kept; no "export or erase this person's data" flow. "Zero Data Retention" is a label: Ergon cannot see the provider's own setting |
| 20 | Scalable design | Covered | One shared model line, connection cap, load and month-long tests (`scripts/loadtest.py`), bounded logs and work history | One company per box by design. Several companies on one box is not built |
