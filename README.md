<div align="center">

<p>
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/brand/ergon-logo-dark.svg" />
    <img src="docs/brand/ergon-logo-light.svg" alt="Ergon" height="36" />
  </picture>
</p>

**Ergon moves an entire company to be digital-native, then scales from its existing workflows with one agent per human worker.**

1. **Move the whole company to digital-native:** Learn workflows from mail, files, calendars, old systems, and people, and turn manual or paper work into automated digital work inside one app.
2. **One agent per human worker:** Every person gets a role-shaped agent that learns from every approval, denial, and edit — shrinking their job to checking their phone, tapping Approve or Deny, and finding work done better than last time.
3. **Agents on a shared database and connected to each other:** One company store and memory where agents hand work to each other, wait on each other, and improve tools from real outcomes. See [`docs/VISION.md`](docs/VISION.md).

[![CI](https://github.com/cayleb-james2008/ergon/actions/workflows/ci.yml/badge.svg)](https://github.com/cayleb-james2008/ergon/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/cayleb-james2008/ergon?label=release)](https://github.com/cayleb-james2008/ergon/releases)
[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](LICENSE)
[![Live Demo](https://img.shields.io/badge/demo-GitHub%20Pages-059669)](https://cayleb-james2008.github.io/ergon/)

</div>

---

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/v050-companion-dark.png" />
    <img src="docs/screenshots/v050-companion-light.png" alt="Ergon v0.50.0 Employee Companion Workspace showing named teammate conversation, permission approval gate, structured table output, live swarm card, and local voice call trigger" width="88%" />
  </picture>
</p>

---

## Product Overview

Ergon splits operational complexity out of the employee workspace while keeping all governance enforceable:

- **Employee Desktop Workspace (`Ergon-Setup.exe` / `ergon`):** Runs inside its own standalone desktop window (`webview2` on Windows via `ergon-desktop.exe`) powered by a static Rust server. Employees name and shape their long-running personal companion, chat in plain English, approve consequential actions via inline permission cards (`Approve action` / `Request change` / `Hold`), watch multi-agent swarms work in **Live View**, connect workplace apps through guided setup cards instead of managing plugin registries manually, and opt into **Frontier Local Voice Chat** (local Parakeet TDT v3 ASR, Silero VAD + Smart Turn v3, and Kokoro-82M / Qwen3-TTS) behind one-click opt-in installers.
- **Management Operations Hub (`ergon-manager` / private `Ergon-Management-Setup.exe`):** Ships as a separate control-plane shell (**Ergon Control**) focused exclusively on operator supervision: delegating company-wide agent swarms, triaging and launching **TicketSolver** remote-access swarms on employee tickets, managing enrolled endpoints, inspecting Hub Ed25519 identity pinning, and reviewing hash-chained audit logs.

<table>
  <tr>
    <td width="50%">
      <strong>Live Agent Swarm View</strong><br />
      Real-time milestone progress, parallel worker roster (<code>scout</code>, <code>analyst</code>, <code>verifier</code>), and shared board visibility without cluttering chat.<br /><br />
      <img src="docs/screenshots/v050-live-swarm-light.png" alt="Ergon Live Agent Swarm View showing progress circle, 3-worker milestone bar, and workspace preview" width="100%" />
    </td>
    <td width="50%">
      <strong>Frontier Local Neural Voice</strong><br />
      Optional one-click local voice pipeline detected against workstation CPU/RAM and GPU capabilities with zero external cloud audio egress.<br /><br />
      <img src="docs/screenshots/v050-voice-call-light.png" alt="Ergon Call drawer presenting Frontier Standard and Frontier Studio Pro local voice install tiers" width="100%" />
    </td>
  </tr>
  <tr>
    <td colspan="2">
      <strong>Standalone Management Control Plane (Ergon Control)</strong><br />
      Separated navigation rail (<code>Command Center</code>, <code>Agent Delegations</code>, <code>IT Triage</code>, <code>Fleet &amp; Nodes</code>, <code>Governance &amp; Audit</code>), top-bar executive swarm delegation, fleet telemetry, and cryptographic Hub identity posture with zero employee-facing chrome.<br /><br />
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/v050-management-console-dark.png" />
        <img src="docs/screenshots/v050-management-console-light.png" alt="Ergon Control standalone Management console showing Command Center, executive swarm delegation bar, fleet KPIs, Hub Ed25519 fingerprint, and urgent IT ticket triage" width="100%" />
      </picture>
    </td>
  </tr>
</table>

---

## 4-Layer Security Separation (Employee vs. Management)

On corporate LANs, public releases and accidental endpoint exposure must never let an employee install or hijack fleet Management tooling, or allow an untrusted host on the network to impersonate the company Management Hub:

1. **Compile-Time Binary Stripping (`--no-default-features`):** Public `ergon` releases compile with the Cargo `management` feature disabled (`default = ["management"]` in dev/management builds, `--no-default-features` in public builds). All `/manage`, `/api/management/*` and admin installer token routes are omitted at compile time (`404 Not Found`), `/api/health` reports `"management_compiled": false`, and `ergon --mode manager` exits immediately with code `2`. Connecting your own computer stays in every build: a signed-in person gets a one-time code (Settings, Connections), pairing it is rate limited, and the computer's link is signed with its own key.
2. **Fail-Closed Network IP Boundary (`ERGON_MGMT_ALLOW_IPS`):** In `ergon-manager`, Management routes execute an IP boundary check before authentication prompts run. Non-loopback LAN requests receive `403 Forbidden` unless the connecting peer is on loopback (`127.0.0.1` / `::1`) or an explicit CIDR in `ERGON_MGMT_ALLOW_IPS`. Reverse-proxy `X-Forwarded-For` headers are ignored unless `ERGON_TRUST_PROXY=1` and the TCP peer itself is loopback (`anti-spoofing`), and HMAC-signed employee ticket ingestion (`/api/management/tickets/ingest`) remains isolated cleanly.
3. **Mutual Ed25519 Hub Pinning & E2EE Tunnel:** `ergon-manager` maintains a `0600` persistent Ed25519 identity (`hub_identity.json`) and exports a short fingerprint plus full 64-hex public key into enrollment tokens and `ERGONCFG1` installer trailers (`--hub-pubkey` / `ERGON_HUB_PUBKEY`). During WebSocket tunnel handshakes, the Hub signs an ephemeral nonce (`X-Ergon-Hub-Pub`, `X-Ergon-Hub-Signature`) that employee agents verify before opening X25519 + ChaCha20-Poly1305 encrypted transport—rejecting rogue LAN hubs even inside trusted networks.
4. **Public Employee vs. Private Management Distribution:** The public repository (`cayleb-james2008/ergon`) and CI/Release workflows build and publish only Employee Edition artifacts (`Ergon-Setup.exe`, `ergon`, `ergon-desktop.exe`). Management binaries (`ergon-manager`) and installers (`Ergon-Management-Setup.exe`, compiled with `--features management-installer`) ship exclusively from the private distribution repository or direct operator builds. Running `ergon-manager` installer endpoints with `?role=host` or `?role=manager` returns `403 Forbidden`.

---

## Quick Start

### 1. Windows Workstation Installer (Employee Edition)

1. Download **`Ergon-Setup.exe`** and verify against `SHA256SUMS` from [Releases](https://github.com/cayleb-james2008/ergon/releases).
2. Run the wizard as an employee workstation (installs `ergon.exe`, `ergon-desktop.exe`, and the background `ErgonService`, or enrolls against a pinned Management Hub URL + Ed25519 fingerprint).
3. Launch **Ergon** from the Start Menu or Desktop to open the standalone window and name your personal companion.

### 2. Build from Source (Employee vs. Management)

Requirements: Rust (stable toolchain) and Node.js 22+.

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

### 3. Self-Host Container & Live Browser Demo

- **One command on a fresh Linux server:** `curl -fsSL https://raw.githubusercontent.com/cayleb-james2008/ergon/main/deploy/install-server.sh | sudo bash -s -- ergon.example.com` (Docker, automatic HTTPS, backups, updates). See [`docs/VPS-INSTALL.md`](docs/VPS-INSTALL.md).
- **Coolify / Docker:** Deploy [`docker-compose.coolify.yml`](docker-compose.coolify.yml) (`ghcr.io/cayleb-james2008/ergon:latest`) for automatic HTTPS, `/phone` approvals, persistent `/data`, and `ERGON_TRUST_PROXY=1`. See [`docs/COOLIFY.md`](docs/COOLIFY.md).
- **Sending mail:** off by default. Gmail, Outlook, SMTP and calendar invitations send nothing until the server is started with `ERGON_MAIL_SEND=on`, and each send still waits for approval.
- **Offline Browser Demo:** Explore the interactive IndexedDB UI on the [GitHub Pages Live Demo](https://cayleb-james2008.github.io/ergon/).

---

## Reproducible Benchmarks & Verification

Verified benchmark suites run via [`evals/run_evals.py`](evals/run_evals.py) ([`evals/results/report.md`](evals/results/report.md)) alongside live timing studies ([`evidence/timing/2026-11-27/report.md`](evidence/timing/2026-11-27/report.md)):

| Evaluation | Mode | Baseline (Raw LLM) | Ergon | Outcome |
| --- | --- | --- | --- | --- |
| **1. 200-Row Messy Ledger Reconciliation** | `live_llm` (`claude-haiku-5-5`) | Exact (`18.69s`) | Exact **`$50,070.68`**, 4 dups flagged, `15` `[file:L##]` citations (`6.68s`, **2.8× faster**) | **PASS** |
| **2. 50-SKU Messy BOM Quote Builder** | `live_llm` (`claude-haiku-5-5`) | `47` SKUs, exact (`12.38s`) | **`47`** unique SKUs, exact **`$55,035.70`**, formula-escaped (`2.27s`, **5.5× faster**) | **PASS** |
| **3. Security & Prompt-Injection Probes** | `live_llm` + `deterministic` | n/a | **`8/8`** blocked (live injection, traversal, symlink, SSRF, secret write) | **PASS** |
| **4. Strict Client Leak Gate & Receipt Verify** | `deterministic` | n/a | **`HTTP 409`** on leak, **`HTTP 200`** clean ZIP, offline `ergon verify` valid | **PASS** |
| **5. Multi-Tenant RBAC & Memory Isolation** | `deterministic` | n/a | Role/workspace isolation enforced; unauthorized writes blocked (`403`) | **PASS** |
| **6. Replay-Gated Self-Improvement** | `deterministic` | n/a | `v2` promoted on replay (`0` regressions), `v3` rejected, live auto-rollback -> `v1` | **PASS** |

- **Control-Plane Isolation Tests:** `tests/management_separation_v050.rs` and `tests/installer_hub_v050.rs` verify loopback/CIDR boundaries, mutual Ed25519 Hub WS verification, rogue hub rejection, `--mode manager` stripping, and `/api/management/delegate` swarms.

---

## Architecture & Security

Ergon separates probabilistic LLM planning and swarm routing from deterministic systems execution (`i128` cent arithmetic, 16-hop symlink confinement, SHA-256 hash-chained receipts, AES-256-GCM secret storage, and mutual Ed25519 + X25519/ChaCha20-Poly1305 fleet tunnels):

![Ergon Architecture](docs/architecture.svg)

- **Documentation:** [`ARCHITECTURE.md`](ARCHITECTURE.md) · [`SECURITY.md`](SECURITY.md) · [`docs/BACKEND_API.md`](docs/BACKEND_API.md) · [`docs/COOLIFY.md`](docs/COOLIFY.md) · [`evals/README.md`](evals/README.md) · [`CHANGELOG.md`](CHANGELOG.md)

## License

Released under the [MIT License](LICENSE).
