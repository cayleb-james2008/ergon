# Security Model & Threat Controls (`SECURITY.md`)

Ergon executes autonomous file, connector, swarm, remote IT remediation, and MCP actions. Its security design enforces **fail-closed isolation at every trust boundary** alongside **explicit human approval gates** for consequential operations.

---

## 1. Threat Model & Boundaries

| Attack Surface | Threat | Mitigation in Ergon | Module |
|---|---|---|---|
| **Employee vs. Management Privilege Separation** | LAN employees downloading/launching Management binaries, probing `/manage`, or rogue LAN hosts impersonating a Management Hub | Compile-time `--no-default-features` stripping in public `ergon`; pre-auth loopback/`ERGON_MGMT_ALLOW_IPS` CIDR IP boundary (`403`) with anti-`X-Forwarded-For` spoofing; mutual Ed25519 Hub pinning (`hub_identity.json`, `--hub-pubkey`, WS nonce signature); `?role=host` blocked on public installer routes | `Cargo.toml`, `src/cli_app.rs`, `src/server/mod.rs`, `src/server/routes_manage.rs`, `src/remote_tunnel.rs`, `windows-installer/` |
| **Remote Fleet Tunnel & Command Dispatch** | Eavesdropping, tampering, or unauthorized screen/shell access over WebSockets | Ephemeral X25519 key exchange + ChaCha20-Poly1305 AEAD transport (`E2EEMUX1`), one-time enrollment tokens embedded via `ERGONCFG1`, single active solver lease per node, hash-chained audit ledger (`SHA-256`) | `src/remote_tunnel.rs`, `src/server/routes_manage.rs` |
| **Untrusted Documents & Web Content** | Indirect prompt injection inside uploaded PDFs, CSVs, emails, or fetched URLs trying to hijack tool calls | Spotlighting delimiters wrap external/workspace observations; injection-pattern alerts hold suspicious memory writes or skills | `src/tripwire.rs`, `src/lib.rs` |
| **Workspace Filesystem Access** | Path traversal (`../`), sibling-prefix bypass, null bytes, or symlink escapes reading `/etc/passwd` or `.env` | Component-wise path confinement with a **16-hop symlink cap** (`sandbox_path`, `sandbox_path_resolving`) refusing symlinks and outside targets | `src/tools.rs`, `src/tripwire.rs` |
| **Credential Exfiltration** | Model lured into leaking API keys or sending secrets to an external host | Traceable bait keys, honeytrap paths (`/.env`, `/.git/config`), encrypted secret vault (`secrets.enc.json`, `0600` AES-256-GCM + OS keychain), host-side `{{secret:key}}` substitution only *after* egress checks pass | `src/tripwire.rs`, `src/secret_store.rs`, `src/connectors.rs` |
| **SSRF & Network Egress** | Fetching loopback admin endpoints, cloud metadata (`169.254.169.254`), or private IPv4/IPv6 ranges | IP/CIDR/redirect checks blocking loopback, private networks, metadata endpoints, NAT64, 6to4, Teredo, and DNS rebinding `Host` headers; `Air-Gapped` profile blocks all network fetches/connectors | `src/tripwire.rs`, `src/server/http.rs` |
| **Consequential Actions** | Silent deletions, unreviewed outbound emails/webhooks, runaway retainer spend, untrusted generated tools | `delete_file`, `flag_decision`, `connector_delivery`, `mcp_tool_call`, `budget_gate`, and `tool_offer` park as concise Approve/Deny cards in the Companion UI and `/phone` | `src/records.rs`, `src/tool_builder.rs` |
| **Multi-User & Client Isolation** | Cross-person workspace access or cross-client data leaks in shared memory/DB | PBKDF2-HMAC-SHA256 (`120k`), `SystemRandom` `HttpOnly` sessions, optional OIDC + PKCE `S256`, centralized RBAC, engagement-prefix vaults (`HTTP 409` under `Strict Client`), scoped `ergk_*` API keys | `src/auth.rs`, `src/company_db.rs`, `src/server/` |
| **Deliverable & Citation Integrity** | Hallucinated line citations or accidentally shipping `.env`/keys/host paths in client packs | `[file:L##]` verifier checks claims against actual indexed files and `.history/`; `Strict Client` leak pre-check blocks exports with exact `file:L##` hints; SHA-256 chained receipts verifiable offline via `ergon verify` | `src/audit_bundle.rs`, `src/receipts.rs` |
| **Supply Chain & Parser Safety** | Zip bombs, PDF parser hangs, CSV/XLSX formula injection, corrupt JSON stores | `25 MB` upload cap, zip decompression caps, `=`/`+`/`-`/`@` spreadsheet cell escaping, `.bak` quarantine on corrupt JSON recovery | `src/docs.rs`, `src/skills.rs` |

---

## 2. Employee vs. Management Control-Plane Isolation

1. **Compile-Time Stripping (`--no-default-features`):** Public Employee Edition artifacts omit the `management` Cargo feature. `/manage`, `/api/management/*`, `/api/tunnel/ws`, and installer provisioning endpoints do not exist in the compiled router (`404`), and `ergon --mode manager` exits with status `2`.
2. **Loopback & CIDR Allowlist (`ERGON_MGMT_ALLOW_IPS`):** In `ergon-manager`, Management surfaces verify client source IPs against `127.0.0.1/::1` (plus optional `ERGON_MGMT_ALLOW_IPS` CIDRs) before any authentication response is emitted, preventing LAN reconnaissance. `X-Forwarded-For` is trusted only when `ERGON_TRUST_PROXY=1` and the direct TCP socket peer is loopback.
3. **Mutual Ed25519 Hub Identity Pinning:** `hub_identity.json` (`0600`) signs per-connection nonces during WebSocket tunnel upgrades (`X-Ergon-Hub-Pub`, `X-Ergon-Hub-Signature`). Employee nodes launched with `--hub-pubkey` / `ERGON_HUB_PUBKEY` (embedded automatically in provisioned enrollment configs) verify the Hub signature before transferring telemetry or accepting remote actions.
4. **Separate Distribution & Installer Binaries:** `Ergon-Setup.exe` (Employee) locks installation strictly to employee workstation mode, while `Ergon-Management-Setup.exe` (`--features management-installer`) ships only via the private Management release channel.

---

## 3. Workspace Policy Profiles

Administrators and operators switch profiles per workspace (`GET`/`PUT`/`POST /api/workspace/policy`):
- **`Fast Internal`:** Autonomous execution; consequential deletes/decisions still park for approval.
- **`Strict Client`:** Blocks handoff/pack exports with `HTTP 409` on stale/missing `[file:L##]` citations, redacts `~/` host paths, blocks exposed secrets/SSN patterns, and requires approval on external deliveries and MCP tool calls.
- **`Air-Gapped`:** Hard-disables outbound web fetches (`fetch_url`, `research`) and outbound connectors.

---

## 4. Verifying Evidence & Reporting Vulnerabilities

```sh
# Offline verification of any exported Client Handoff ZIP, audit bundle, or backup archive
ergon verify path/to/bundle.json --workspace ./data/workspace
```

Security and isolation regressions are tested in `tests/management_separation_v050.rs`, `tests/installer_hub_v050.rs`, `tests/tripwire.rs`, `tests/hardening_v032.rs`, `tests/hardening_v036.rs`, `tests/auth_tls_rbac.rs`, and `evals/run_evals.py`.

To report a security issue privately, open a confidential GitHub Security Advisory on `cayleb-james2008/ergon`.

---

## 5. Production defaults for a hosted install (Coolify, Docker, any reverse proxy)

- **Sign-in cannot be off on a reachable server.** A non-loopback bind, `ERGON_TRUST_PROXY=1` or a configured `ERGON_PUBLIC_URL` each force account sign-in on, even when the process itself listens on `127.0.0.1` behind a host-level proxy.
- **No open first-run window.** `ERGON_ADMIN_USER` + `ERGON_ADMIN_PASSWORD` create the administrator at startup. Without them, the first-run page needs a one-time setup code printed in the server log and stored in `data/setup-code.txt` (0600); only someone at the machine itself (a loopback client) is exempt. The code is deleted once the administrator exists, and refused attempts are logged.
- **Admin console behind a proxy.** `/manage` is closed to everyone except loopback and `ERGON_MGMT_ALLOW_IPS`. Behind a trusted proxy the forwarded client address is checked against that list; a forwarded `127.0.0.1` is never treated as local. `*` is an explicit opt-in.
- **HSTS** is sent whenever the request reached the proxy over HTTPS, not only when Ergon terminates TLS itself.
- **Authorised vulnerability scans:** `ERGON_SCAN_MODE=1` turns off the decoy files, the page breadcrumb and address bans for the duration of the scan. See `docs/ENTERPRISE-SECURITY-REVIEW.md`, which separates verified facts from assumptions and lists what to pre-approve.
- **Compose:** `docker-compose.coolify.yml` publishes no host port (`expose:` only), drops all capabilities and sets `no-new-privileges`.

---

## 6. Signed releases

Releases are signed keylessly with Sigstore: the release workflow proves who it is with GitHub's own OIDC token, so no signing key exists for anyone to hold or leak. Each release carries `SHA256SUMS.sigstore.json`, a signature over `SHA256SUMS` recorded in the public Rekor log, and the container image `ghcr.io/cayleb-james2008/ergon` is signed by digest the same way.

The built-in updater checks this before it trusts any hash: it refuses a release whose `SHA256SUMS` is not signed by `.github/workflows/release.yml` in this repository through `https://token.actions.githubusercontent.com` (checked offline against Sigstore's trusted root, built in). `ERGON_UPDATE_ALLOW_UNSIGNED=1` skips the check only when `ERGON_UPDATE_API` points somewhere other than GitHub (tests, private mirrors).

To check a release by hand with [cosign](https://docs.sigstore.dev/cosign/system_config/installation/):

```sh
cosign verify-blob --bundle SHA256SUMS.sigstore.json \
  --certificate-identity-regexp '^https://github.com/cayleb-james2008/ergon/.github/workflows/release.yml@' \
  --certificate-oidc-issuer https://token.actions.githubusercontent.com \
  SHA256SUMS
sha256sum --check --ignore-missing SHA256SUMS

cosign verify ghcr.io/cayleb-james2008/ergon:vX.Y.Z \
  --certificate-identity-regexp '^https://github.com/cayleb-james2008/ergon/.github/workflows/release.yml@' \
  --certificate-oidc-issuer https://token.actions.githubusercontent.com
```
