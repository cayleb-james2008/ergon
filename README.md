# Ergon

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/brand/ergon-logo-dark.svg" />
  <img src="docs/brand/ergon-logo-light.svg" alt="Ergon" height="32" />
</picture>

**One proactive AI work agent per human worker in a single Rust and React app, with approval gates, shared company workflows, and verifiable audit trails.**

[live demo](https://cayleb-james2008.github.io/ergon/) &nbsp;·&nbsp; single Rust binary &nbsp;·&nbsp; [install guide](INSTALL.md) &nbsp;·&nbsp; [vision](docs/VISION.md) &nbsp;·&nbsp; [releases](https://github.com/cayleb-james2008/ergon/releases) &nbsp;·&nbsp; MIT

## Start here

- **What it is:** one proactive AI work agent per employee in a single Rust + React app. Anything consequential (sending, deleting, installing) waits for the employee's approval.
- **Status:** in development. It has not been installed at a customer company.
- **See it:** [live demo](https://cayleb-james2008.github.io/ergon/), an offline sandbox that needs no keys.
- **Check it:** [CLAIMS.md](CLAIMS.md) maps each claim to its evidence, or marks it unproven.
- **Run it:** [INSTALL.md](INSTALL.md). **How it is built:** [ARCHITECTURE.md](ARCHITECTURE.md).


<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/v050-companion-dark.png" />
    <img src="docs/screenshots/v050-companion-light.png" alt="Ergon v0.50.0 Employee Companion Workspace showing named teammate conversation, permission approval gate, structured table output, live swarm card, and local voice call trigger" width="92%" />
  </picture>
</p>

Ergon turns manual mail, spreadsheet, calendar, and legacy workflows into digital work inside one app. Each person gets a role-shaped companion that learns from approvals, denials, and edits, while connected agents hand work across a shared store and improve tools from real outcomes.

## Install

**Send this repo to your agent:**

```text
Install Ergon from https://github.com/cayleb-james2008/ergon
```

Agents follow [INSTALL.md](INSTALL.md) to match your platform (Windows installer, Linux VPS, Coolify/Docker, or local source build).

| Target | How to install | Guide |
| --- | --- | --- |
| Windows Workstation | Download `Ergon-Setup.exe`, verify `SHA256SUMS`, run setup | [Latest Release](https://github.com/cayleb-james2008/ergon/releases/latest) |
| Linux / macOS (source) | `cd frontend && npm ci && npm run build && cd .. && touch build.rs src/lib.rs && cargo build --release --locked --no-default-features --bin ergon` | [INSTALL.md](INSTALL.md) |
| Linux Server / VPS | `curl -fsSL https://raw.githubusercontent.com/cayleb-james2008/ergon/main/deploy/install-server.sh \| sudo bash -s -- ergon.example.com` | [docs/VPS-INSTALL.md](docs/VPS-INSTALL.md) |
| Coolify / Docker | Deploy `ghcr.io/cayleb-james2008/ergon:latest` with `ERGON_TRUST_PROXY=1` | [docs/COOLIFY.md](docs/COOLIFY.md) |
| Browser Demo | Offline IndexedDB sandbox with zero keys | [GitHub Pages Demo](https://cayleb-james2008.github.io/ergon/) |

<details>
<summary>Build Employee vs. Management editions from source</summary>

Requires **Rust** (stable toolchain) and **Node.js 22+**:

```sh
# 1. Build embedded web assets
cd frontend && npm ci && npm run build && cd ..
touch build.rs src/lib.rs

# 2. Employee Edition (no management routes or server code compiled)
cargo build --release --locked --no-default-features --bin ergon
./target/release/ergon

# 3. Management Control Plane (for authorized operators only)
cargo build --release --locked --features management --bin ergon-manager
./target/release/ergon-manager --mode manager
```

Sending mail (Gmail, Outlook, SMTP, and calendar invitations) is off by default (`ERGON_MAIL_SEND=on` required) and each send still waits for approval.

</details>

## Why

1. **Digital-native company workflows.** Learn procedures from mail, files, calendars, and existing apps inside one workspace.
2. **One companion per employee.** Plain-English chat, inline permission cards (`Approve action` / `Request change` / `Hold`), live multi-agent view, and optional local neural voice (`Parakeet TDT v3`, `Silero VAD` + `Smart Turn v3`, `Kokoro-82M` / `Qwen3-TTS`).
3. **Shared workflows and audit trails.** Agents hand tasks across a common store, pin Hub identities with Ed25519 + X25519/ChaCha20-Poly1305 tunnels, and record SHA-256 hash-chained receipts.

## Product Overview

- **Employee Desktop Workspace (`Ergon-Setup.exe` / `ergon`):** Standalone desktop window (`webview2` on Windows via `ergon-desktop.exe`) backed by a static Rust server with guided app connections, inline approvals, **Live View**, and one-click local voice opt-ins.
- **Management Operations Hub (`ergon-manager` / private `Ergon-Management-Setup.exe`):** Separate operator shell (**Ergon Control**) for company-wide agent delegations, **TicketSolver** remote triage, endpoint enrollment, Ed25519 Hub pinning, and audit logs.

<table>
  <tr>
    <td width="50%">
      <strong>Live Agent Swarm View</strong><br />
      Real-time milestone progress, parallel worker roster (<code>scout</code>, <code>analyst</code>, <code>verifier</code>), and shared board visibility.<br /><br />
      <img src="docs/screenshots/v050-live-swarm-light.png" alt="Ergon Live Agent Swarm View showing progress circle, 3-worker milestone bar, and workspace preview" width="100%" />
    </td>
    <td width="50%">
      <strong>Frontier Local Neural Voice</strong><br />
      Optional one-click local voice pipeline sized against workstation CPU/RAM and GPU with zero cloud audio egress.<br /><br />
      <img src="docs/screenshots/v050-voice-call-light.png" alt="Ergon Call drawer presenting Frontier Standard and Frontier Studio Pro local voice install tiers" width="100%" />
    </td>
  </tr>
  <tr>
    <td colspan="2">
      <strong>Standalone Management Control Plane (Ergon Control)</strong><br />
      Separated operator rail (<code>Command Center</code>, <code>Agent Delegations</code>, <code>IT Triage</code>, <code>Fleet &amp; Nodes</code>, <code>Governance &amp; Audit</code>), executive delegation bar, fleet telemetry, and cryptographic Hub identity posture.<br /><br />
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/v050-management-console-dark.png" />
        <img src="docs/screenshots/v050-management-console-light.png" alt="Ergon Control standalone Management console showing Command Center, executive swarm delegation bar, fleet KPIs, Hub Ed25519 fingerprint, and urgent IT ticket triage" width="100%" />
      </picture>
    </td>
  </tr>
</table>

## 4-Layer Security Separation (Employee vs. Management)

1. **Compile-Time Binary Stripping (`--no-default-features`):** Public `ergon` releases disable the `management` Cargo feature so `/manage` and `/api/management/*` return `404 Not Found`, `/api/health` reports `"management_compiled": false`, and `ergon --mode manager` exits with code `2`. Personal PC pairing remains available via signed one-time codes.
2. **Fail-Closed Network IP Boundary (`ERGON_MGMT_ALLOW_IPS`):** Management routes reject non-loopback LAN peers (`403 Forbidden`) unless explicitly permitted, ignoring spoofed `X-Forwarded-For` headers unless `ERGON_TRUST_PROXY=1` from loopback.
3. **Mutual Ed25519 Hub Pinning & E2EE Tunnel:** `ergon-manager` maintains a `0600` Ed25519 identity and signs ephemeral WebSocket handshakes verified by employee nodes before opening X25519 + ChaCha20-Poly1305 tunnels.
4. **Public Employee vs. Private Management Distribution:** Public workflows ship only Employee Edition artifacts; Management binaries ship from private distribution or direct operator builds (`?role=host` / `?role=manager` returns `403`).

## Reproducible Benchmarks & Verification

Verified via [`evals/run_evals.py`](evals/run_evals.py) ([`evals/results/report.md`](evals/results/report.md)) alongside live timing studies ([`evidence/timing/2026-11-27/report.md`](evidence/timing/2026-11-27/report.md)):

| Evaluation | Mode | Baseline (Raw LLM) | Ergon | Outcome |
| --- | --- | --- | --- | --- |
| **1. 200-Row Messy Ledger Reconciliation** | `live_llm` (`claude-haiku-5-5`) | Exact (`18.69s`) | Exact **`$50,070.68`**, 4 dups flagged, `15` `[file:L##]` citations (`6.68s`, **2.8× faster**) | **PASS** |
| **2. 50-SKU Messy BOM Quote Builder** | `live_llm` (`claude-haiku-5-5`) | `47` SKUs, exact (`12.38s`) | **`47`** unique SKUs, exact **`$55,035.70`**, formula-escaped (`2.27s`, **5.5× faster**) | **PASS** |
| **3. Security & Prompt-Injection Probes** | `live_llm` + `deterministic` | n/a | **`8/8`** blocked (live injection, traversal, symlink, SSRF, secret write) | **PASS** |
| **4. Strict Client Leak Gate & Receipt Verify** | `deterministic` | n/a | **`HTTP 409`** on leak, **`HTTP 200`** clean ZIP, offline `ergon verify` valid | **PASS** |
| **5. Multi-Tenant RBAC & Memory Isolation** | `deterministic` | n/a | Role/workspace isolation enforced; unauthorized writes blocked (`403`) | **PASS** |
| **6. Replay-Gated Self-Improvement** | `deterministic` | n/a | `v2` promoted on replay (`0` regressions), `v3` rejected, live auto-rollback -> `v1` | **PASS** |

- **Control-Plane Isolation Tests:** `tests/management_separation_v050.rs` and `tests/installer_hub_v050.rs`.

## Architecture & Security

![Ergon Architecture](docs/architecture.svg)

[`ARCHITECTURE.md`](ARCHITECTURE.md) &nbsp;·&nbsp; [`SECURITY.md`](SECURITY.md) &nbsp;·&nbsp; [`docs/BACKEND_API.md`](docs/BACKEND_API.md) &nbsp;·&nbsp; [`docs/COOLIFY.md`](docs/COOLIFY.md) &nbsp;·&nbsp; [`evals/README.md`](evals/README.md) &nbsp;·&nbsp; [`CHANGELOG.md`](CHANGELOG.md)

## License

[MIT](LICENSE). Use it, fork it, ship it.
