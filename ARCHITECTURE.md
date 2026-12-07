# Architecture (`ARCHITECTURE.md`)

Ergon compiles into standalone native binaries (Rust server, native desktop WebView shell, and platform installers) with pre-gzipped React 19 UI assets embedded directly in the binary and zero external database dependencies.

---

## 1. High-Level Topology

```
   +-----------------------------------+        +-----------------------------------+
   |   Employee Desktop App (ergon)    |        |   Management Control Plane        |
   |   --no-default-features build     |        |   ergon-manager (--features mgmt) |
   |   - Standalone window (wry)       |        |   - Standalone ManagementShell    |
   |   - Companion chat & Live View    |        |   - Command Center & Swarm Deleg. |
   |   - Local neural voice (opt-in)   |        |   - IT Triage & TicketSolver      |
   +-----------------+-----------------+        +-----------------+-----------------+
                     |                                            |
        X25519 + ChaCha20-Poly1305 E2EE Tunnel                    | Loopback / CIDR
        Pinned to Ed25519 Hub Pubkey (`--hub-pubkey`)             | (`ERGON_MGMT_ALLOW_IPS`)
                     +----------------------+---------------------+
                                            |
                          +-----------------v-----------------+
                          |     HTTP / Auth / RBAC Core       |
                          |   src/server/  +  src/auth.rs     |
                          | Sessions, OIDC, ergk_* keys, TLS  |
                          +-----------------+-----------------+
                                            |
       +--------------------+---------------+-------------+--------------------+
       |                    |                             |                    |
+------v-------+   +--------v--------+           +--------v--------+   +-------v--------+
| Agent Loop & |   |   Native Swarm  |           |   Workforce &   |   | Safety & Audit |
| Model Client |   |     Engine      |           |  Tool Ecosystem |   |     Engine     |
+--------------+   +-----------------+           +-----------------+   +----------------+
| src/lib.rs   |   | src/swarm/      |           | src/library.rs  |   | src/tripwire.rs|
| src/llm.rs   |   |  - Shared board |           | src/tool_builder|   | src/receipts.rs|
| src/voice.rs |   |  - Worktrees    |           | src/proactive_  |   | src/audit_     |
|  - Anthropic |   |  - TicketSolver |           |   offers.rs     |   |   bundle.rs    |
|  - OpenAI    |   |  - Live deltas  |           | src/self_       |   | src/secret_    |
|  - Local ASR |   | src/pipelines/  |           |   improve.rs    |   |   store.rs     |
|    & TTS     |   |  - DAG / cron   |           | src/company_db  |   | - Hub Ed25519  |
+--------------+   +-----------------+           | src/mcp.rs      |   | - 16-hop FS    |
                                                 +-----------------+   +----------------+
```

---

## 2. Codebase Module Map

| Path | Responsibility |
|---|---|
| `src/main.rs`, `src/bin/ergon_manager.rs`, `src/cli_app.rs` | Dual entrypoints (`ergon` Employee Edition vs. `ergon-manager` Management Edition) and unified CLI flag/service runner with compile-time mode enforcement |
| `src/remote_tunnel.rs` | RFC 6455 WebSocket upgrade, persistent `hub_identity.json` Ed25519 signing/verification (`--hub-pubkey`), ephemeral X25519 + ChaCha20-Poly1305 E2EE tunnel, remote screen & shell dispatch |
| `src/swarm/` | Native multi-agent swarm engine: file-backed message board, worker worktrees (`inherit` / `share` / `branch`), live delta SSE streaming, coordinator/verifier roles, and HTTP routes (`routes.rs`) |
| `src/voice.rs` | Opt-in local neural voice stack (hardware capability detection, one-click installer for Silero VAD, Smart Turn v3, Parakeet TDT v3 ASR, Kokoro-82M / Qwen3-TTS, audio session state) |
| `src/llm.rs` | Dual protocol model client: native Anthropic `/v1/messages` (`x-api-key`, `cache_control: ephemeral`, SSE) + OpenAI `/v1/chat/completions`, retries (`429`/`529`), configurable per-read timeout |
| `src/lib.rs` | Agent loop, companion identity personalization, context compaction, honesty ledger (`WriteLedger`), standing memory, per-person `Config` |
| `src/server/` | Modular raw-TCP/TLS server: `mod.rs` (lifecycle, compile-time feature gate, pre-auth IP boundary, thread pool), `http.rs`, `background.rs`, `handoff.rs`, `routes_manage.rs` (`#[cfg(feature = "management")]`), `routes_system`, `routes_files`, `routes_workflows`, `routes_company`, `routes_runs` |
| `src/pipelines/` | Resumable hybrid DAG execution (`spec.rs`, `store.rs`, `executor.rs` with bounded `MAX_DAG_CONCURRENCY = 4`, `for_each`, subpipelines) |
| `src/tools.rs`, `src/skills.rs`, `src/docs.rs` | Sandboxed workspace primitives, deterministic workflows (`reconcile_ledger`, `audit_contract`, `make_spreadsheet`, `triage_inbox`), PDF/DOCX/XLSX/PPTX parsers & exporters |
| `src/search.rs`, `src/tables.rs` | Per-person `RwLock` BM25 + 256-d RRF chunked vault index; `i128` exact-decimal CSV/XLSX rollup engine |
| `src/company_db.rs`, `src/tool_builder.rs`, `src/proactive_offers.rs`, `src/self_improve.rs` | Multi-tenant company DB & visibility-scoped memory; sandbox-tested tool synthesis; replay-gated harness self-improvement & auto-rollback |
| `src/auth.rs`, `src/connectors.rs`, `src/mcp.rs`, `src/secret_store.rs`, `src/backup.rs` | PBKDF2/OIDC/RBAC + scoped `ergk_*` keys; SMTP/IMAP/OAuth2/HMAC webhooks; stdio + HTTP/SSE MCP client & server; AES-256-GCM secret vault; encrypted backup/restore & SigV4 S3 sync |
| `windows-desktop/`, `windows-installer/` | Native desktop WebView2 host (`ergon-desktop.exe`) and single-EXE self-extracting compressed installers split into Employee (`Ergon-Setup.exe`) and Management (`Ergon-Management-Setup.exe`, `--features management-installer`) |
| `frontend/` | React 19 + TypeScript + Tailwind 4 UI split cleanly between Employee Companion workspace and standalone `ManagementShell` + `ManageApp`, compiled into pre-gzipped embedded assets (`assets/`) and `ergon-web.html` |

---

## 3. Core Design Tradeoffs

1. **Cargo `management` Feature Gate + Separate `ergon-manager` Binary:** Compiling management code out of the public `ergon` binary (`--no-default-features`) eliminates accidental attack surface on employee endpoints while sharing the underlying swarm, auth, and HTTP core without code duplication.
2. **Pre-Auth IP Boundary + Mutual Ed25519 Hub Pinning:** Checking `ERGON_MGMT_ALLOW_IPS` before session/token evaluation stops LAN attackers from probing setup/login surfaces, while client-side `--hub-pubkey` verification on WS upgrades prevents a spoofed server on the same subnet from intercepting employee desktop sessions.
3. **Raw `TcpListener` + `rustls` over async Tokio/Axum stacks:** Eliminates async runtime overhead, compiles to compact single binaries with fast cold boot, and keeps SSE streaming (`RunEventBus`) and E2EE WebSocket framing straightforward to inspect.
4. **Embedded JSON/JSONL atomic stores + `.history/` + `.bak` quarantine over Postgres:** Zero external services to install on laptops or office mini-PCs, with 1-file full-instance backup/restore (`ergon backup`) and human-auditable state.
5. **Deterministic sandboxed execution for math & file structure:** LLMs plan swarms and synthesize prose/tools, while deterministic Rust handles `i128` exact-cent arithmetic, path confinement, and citation verification.

---

## 4. Swappable parts (Dec 2026 cleanup)

- **Company preset (`src/preset.rs`, `GET/POST /api/company/preset`, admin only):** one JSON file carrying a company's library (tools, skills, apps, subagent prompts), tool packages, shared policies, model prices and the desk price book/directory. Export from one box, preview, apply on another; the old copy of every changed file is kept as `<file>.before-preset`. Secrets, logins, people's private memory and live work records are never included; the allow-list is `preset::PORTABLE`.
- **Tool registry (`src/tool_registry.rs`):** one row per built-in tool (prompt line, main-agent-only, carries-chat, own-result). The system prompt and the agent loop read it, so adding or swapping a tool is one edit.
- **Per-file locks (`lock_file!`):** state files are guarded by a lock keyed on the file's path, not a process-wide static, so one person's save never waits on another's. Modules still on the old `static Mutex<()>` pattern are listed in `docs/ARCHITECTURE-AUDIT.md`.
