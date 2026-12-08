# Enterprise security review: what a vulnerability scan sees

For an IT or security team that will scan the Ergon server (Qualys, Nessus, Rapid7 or similar) or run an endpoint agent on the PCs that Ergon is installed on. It says exactly what they will find, what is expected, and what to approve or exclude in advance.

**How to read the labels**

- **Verified** means it was observed on a running Ergon of this version (0.51.0 plus the hardening in this change set) in this session. The evidence file is named.
- **Source** means read from the code or installer scripts, not observed running.
- **Assumption** means it depends on something we did not run here (the VPS host, Coolify, Traefik, a real Windows PC under a real EDR). Each assumption comes with a command that turns it into a fact on the real machine.

Evidence files named below (listening sockets, HTTP responses, audit output) are kept with the internal release report, not in this repository.

---

## 1. The shape of the install

```
Internet ──443──▶ Coolify proxy (Traefik, TLS) ──http──▶ ergon container :8787   (VPS)
                                                          └── /data volume (accounts, keys, files)

Employee PC:  ergon.exe service on 127.0.0.1 (or 0.0.0.0, see 4.2) ──https──▶ the hub
Admin PC:     a browser to https://<hub>/manage (allow-listed address only)
```

One Ergon process listens on one TCP port. It does not listen on UDP, does not open a database port and does not run other network services.

---

## 2. The VPS

### 2.1 What the Ergon container exposes

| Fact | Status | Evidence |
|---|---|---|
| Exactly one listening socket: TCP `<ERGON_PORT>` (8787 in the image). No UDP socket. | Verified | `listening-sockets.txt`, `listening-udp.txt` |
| The image runs as user `ergon` (uid 10001), not root. | Source | `Dockerfile` (`USER 10001:10001`) |
| The compose file publishes **no host port** (`expose:` only, `cap_drop: ALL`, `no-new-privileges`). Only Coolify's proxy can reach port 8787. | Source | `docker-compose.coolify.yml` |
| Sign-in is required for every API route on a fresh install. Before any account exists, `GET /api/files` answers 401. | Verified | `http-surface.txt`, `tests/production_defaults.rs` |
| Sign-in cannot be switched off by running on loopback behind a proxy: setting `ERGON_TRUST_PROXY` or `ERGON_PUBLIC_URL` forces it on. A `0.0.0.0` bind forces it on. | Verified | `tests/production_defaults.rs` (three tests) |
| No default account or password exists. The first administrator is either created from `ERGON_ADMIN_USER`/`ERGON_ADMIN_PASSWORD` at startup, or created on the first-run page with a one-time setup code that is printed in the server log and stored in `/data/setup-code.txt` (mode 0600). Outsiders who lack the code get 403. The code is deleted when the administrator exists. | Verified | `tests/production_defaults.rs`, `setup-code-log-line.txt` |
| Passwords are stored as PBKDF2-HMAC-SHA256 hashes; the session cookie is `HttpOnly; SameSite=Lax` and `Secure` when the request came over HTTPS. | Source | `src/auth.rs` |
| Login attempts are rate limited per client address. | Source | `src/auth.rs` (`login_local`) |
| Wrong passwords for one account are also counted across all addresses: after 30 in 15 minutes, further tries are refused, except from an address that has signed in to that account since the server started. While someone is guessing, the account's owner is therefore refused from a new address too. | Verified | `tests/auth_tls_rbac.rs`, `src/auth.rs` (`login_local`) |
| Per-person model keys are encrypted at rest (`secrets.enc.json`, mode 0600). | Source | `docs/SECURITY.md`, `src/secret_store.rs` |
| The admin console `/manage` and `/api/management/*` answer 403 to everyone except loopback and the addresses in `ERGON_MGMT_ALLOW_IPS`. Behind a proxy the visitor's address is read from the forwarded header, and a forwarded `127.0.0.1` is **not** treated as local. | Verified | `tests/production_defaults.rs` (remote-proxy test) |
| A request with a `Host` header that Ergon does not serve is refused (403). | Verified | `http-surface.txt` |

### 2.2 Response headers

Every response carries (Verified, `http-surface.txt`):

`X-Content-Type-Options: nosniff`, `X-Frame-Options: DENY`, `Referrer-Policy: no-referrer`, `Cross-Origin-Opener-Policy: same-origin`, `Cross-Origin-Resource-Policy: same-origin`, `Permissions-Policy: camera=(), microphone=(self), geolocation=(), payment=(), usb=()`, `Cache-Control: no-store` on JSON, and **`Strict-Transport-Security: max-age=31536000; includeSubDomains`** whenever the request came over HTTPS (including when TLS ends at the proxy; this change fixed a gap where HSTS was only sent for TLS terminated by Ergon itself). There is no `Server` or `X-Powered-By` header.

The page carries a Content-Security-Policy: `default-src 'self'`, scripts only from the page itself plus two hashed inline blocks, `object-src 'none'`, `base-uri 'none'`, `frame-ancestors 'none'`, `form-action 'self'`.

Expected informational scanner notes about the CSP (Verified): `style-src` allows `'unsafe-inline'` (the UI sets style attributes), and `connect-src`/`frame-src` list `http://127.0.0.1:*` and `http://localhost:*` (used for companion apps that run on the same machine; harmless for a visitor's browser to a remote hub).

### 2.3 Findings to expect, and our answer

| A scanner may report | Why | Answer |
|---|---|---|
| "Sensitive file exposed" for `/.env`, `/.git/config`, `/wp-login.php`, `/phpinfo.php`, `/admin` and similar (HTTP 200) | Ergon deliberately answers these probe paths with **decoy** files that carry traceable fake keys, to catch attackers. Verified: `GET /.env` answered 200 with a decoy. | **Set `ERGON_SCAN_MODE=1` for the scan window** (see section 5). Decoys then answer as ordinary not-found. |
| "API key / secret found in HTML source" | The same tripwire plants an HTML comment with a fake `sk-ergon-…` key in the front page. Verified in `http-surface.txt`. | Same switch; with it the comment is not emitted (verified by `tests/production_defaults.rs`). |
| The scanner's address gets blocked part-way through ("connection refused", incomplete scan) | The tripwire bans remote addresses that probe many unknown paths. | Same switch also turns banning off. Alerts are still written to the log. |
| Login page without MFA / CAPTCHA | Ergon has local accounts and company sign-in (OIDC). No MFA of its own. | Turn on company sign-in (ask the agent: "let people sign in with our Microsoft accounts") and the provider's MFA applies; proven on a real Keycloak, see claim 19b. Roles follow the provider's groups, the client secret is kept in the encrypted vault, and a leaver is signed out within 5 minutes. A copy of the hub on a VPN or behind the proxy still works as a second layer. |
| TLS findings (protocol versions, ciphers, certificate) | TLS is terminated by Coolify's proxy, not by Ergon. | **Assumption**: Traefik defaults (TLS 1.2 and 1.3, Let's Encrypt certificate). Check with `testssl.sh https://<hub>` or the scanner's own TLS test. |
| HTTP on port 80 | Coolify's proxy listens on 80 and redirects to 443. | **Assumption**, check with `curl -I http://<hub>`. Ergon itself never serves plain HTTP to the internet when the compose file is used as shipped. |

### 2.4 The host (Ubuntu + Coolify) — Assumptions to confirm on the VPS

Not run here: there is no VPS yet. On the real server run `sudo ss -ltnp` and `sudo ufw status verbose` and compare.

- Expect `22` (SSH), `80` and `443` (Traefik). Coolify's installer also publishes its dashboard on `8000` and its realtime services on `6001` and `6002`. **Close 8000, 6001 and 6002 to the internet** (firewall, or Coolify's own "set a domain for the dashboard" so it is reached through the proxy) and allow SSH only from the admin's address or a VPN. A scan of an unprotected Coolify dashboard is the most likely high finding on this server and it has nothing to do with Ergon.
- Turn on automatic security updates (`unattended-upgrades`), key-only SSH, no root login.
- A scanner agent (Qualys Cloud Agent or similar) belongs on the **host**, not inside the container.

### 2.5 Container image contents

**Source**: `debian:bookworm-slim` plus `ca-certificates` plus one Rust binary. A container scan will list Debian package CVEs from the base image; there is nothing else installed. **Not verified here**: the Docker daemon on this machine is not available to this user, so the image was not built or scanned in this session. Rebuild from `main` (Coolify **Redeploy**) before the scan so the base image is current.

### 2.6 Dependencies

| Check | Result | Evidence |
|---|---|---|
| `cargo audit` on the server (214 crates) | **0 vulnerabilities** after this change. One was present (`url` 2.5.8, RUSTSEC-2026-0592, stack overflow on nested `blob:` URLs); fixed by updating to 2.5.9. One informational notice remains: `ttf-parser` is unmaintained (pulled in by the PDF text reader). No fixed version exists. | `cargo-audit-root.txt` (before), `cargo-audit-root-after-fix.txt` (after) |
| `npm audit` on the frontend (production dependencies and all) | 0 vulnerabilities | `npm-audit-prod.txt`, `npm-audit-all.txt` |
| `cargo audit` on `windows-desktop/` (267 crates) | 0 vulnerabilities; two informational notices: `glib` 0.18.5 unsound `VariantStrIter` (RUSTSEC-2024-0429, fix needs glib 0.20, a larger toolkit upgrade) and `proc-macro-error` unmaintained. Not changed (owned by the Windows lane). | `cargo-audit-windows-desktop.txt` |

### 2.7 Where the server connects out (egress allow-list)

Source, from the code. Needed: your model service (default `opencode.ai`, or the base URL you set). Optional and only if used: `registry.modelcontextprotocol.io` (plugin catalogue, fetched at start), `api.github.com`, `github.com`, `objects.githubusercontent.com`, `raw.githubusercontent.com`, `release-assets.githubusercontent.com` (update checks and catalogue; the container compose sets `ERGON_UPDATE_MODE=off` so the update check does not run), `huggingface.co` (optional voice models), and the Google or Microsoft sign-in and Workspace APIs if those connectors are switched on. Nothing else.

---

## 3. What is on the data volume (for a host agent)

`/data` holds accounts (`auth_users.json`, password hashes), per-person encrypted keys, workspace files and logs. Back it up (section 6 of the runbook). A host agent that indexes files will see these as ordinary files; nothing in them is world-writable by design (secret files are mode 0600).

---

## 4. An employee Windows PC

Source: `packaging/windows/INSTALL-AND-PAIRING.md` and `windows-installer/src/install.rs`, plus the installer author's observations on a Windows 11 VM. Not verified by Ergon under a real corporate EDR.

### 4.1 What the installer creates

| Item | Detail |
|---|---|
| Program | `C:\Program Files\Ergon\` (employee) |
| Data | `C:\ProgramData\Ergon\data` |
| Log | `C:\ProgramData\Ergon\logs\install.log` (tokens written as `ergd_***`) |
| Service | `ErgonService` (runs `ergon.exe`) |
| Scheduled task | one workstation-agent task (the node agent that talks to the hub) |
| Shortcuts | Start menu / desktop |
| Firewall | **none** if LAN access is off; if on, one inbound rule `Ergon Server (TCP <port>)`: TCP, that port, program `ergon.exe`, profiles Private and Domain only, never Public |
| Port | 8787, or the next free port |
| Uninstall | removes the service, task, rule, shortcuts and files |
| Rollback | any failed step removes everything the install created |

### 4.2 The setting that decides what a scan sees: "phone access"

The employee installer's default is **off**: the service binds `127.0.0.1` and no inbound firewall rule is created. With phone access **on** (`--phone`, or select the box), it binds `0.0.0.0:<port>` and creates a Private/Domain inbound rule, making the PC's Ergon page reachable from other PCs on those networks. Other software on the PC may still be visible to a network scanner.

**Recommendation for a corporate roll-out: install with phone access off** (`Ergon-Setup.exe --silent --no-phone --code "ergonpair1…"`). A paired desktop opens the hub sign-in and uses the signed-in hub account's workspace and model configuration. An unpaired desktop uses its local workspace. The remote hub must use HTTPS with a certificate trusted by the PC. Phone access can be enabled deliberately later.

Even with it on, a fresh PC install's first-run page asks for the setup code unless the visitor is on that PC itself, so a neighbour on the LAN cannot claim the local administrator account (Verified: `tests/production_defaults.rs`).

### 4.3 Things an endpoint agent or EDR will notice

- **Unsigned installer and program.** Verified: the public repository has no Authenticode signing secrets configured (`gh secret list` is empty), so `Ergon-Setup.exe` and `ergon.exe` are **not code-signed**. Windows SmartScreen will warn, and AppLocker or WDAC policies that require a signed publisher will block the install. Fix: sign the artifacts (`docs/SIGNING.md`; a code-signing certificate or Azure Trusted Signing), or have IT allow the files by SHA-256 hash (from the release's `SHA256SUMS`) or by path.
- **Remote-control capability.** Ergon's node agent can show and, with the administrator's approval and an audit trail, control an employee's desktop for support (hash-chained session log). The employee's own assistant can also run programs and read and write files on that employee's own paired PC, with no card when the employee asked for the task. It cannot reach another person's PC, start a shell or `sudo`, request raised rights, or open password, key or `.env` files by their usual names; a replaced file keeps its old copy; each call is in the activity log; **Stop** in the chat ends a running program. Programs run with the signed-in user's rights and are **not sandboxed**. A company that wants a card first sets the strict workspace profile. Security tools classify all of this as remote-access software. It must be approved in the EDR policy as intended software.
- **A listening service** (only when phone access is on) and a **service that starts at boot**.
- **Outbound HTTPS** from a paired PC to the hub, and from the hub to its configured model service. The hub retains its model key; an unpaired local workspace has separate model configuration.
- The first run on a Public-profile network may show a Windows "allow public and private networks?" prompt for `ergon.exe`; **Cancel** keeps pairing and the local app working (observed on a Windows 11 VM by the installer author).

---

## 5. What to pre-approve or exclude, as a checklist for IT

1. **Scan window.** Agree a window, give us the scanner's source addresses, and before it starts set `ERGON_SCAN_MODE=1` on the hub and redeploy. Remove it afterwards and redeploy. (Authenticated and unauthenticated scans both work; for an authenticated scan create a dedicated employee-role account.)
2. **Do not scan the Coolify dashboard** from the same profile; scan it separately and expect it to be closed to the internet.
3. **Host agent** (Qualys Cloud Agent or equivalent): install on the VPS host. Allow its outbound HTTPS to the vendor platform.
4. **Employee PCs:** install with `--no-phone` (section 4.2). Allow the program and service in the EDR by path `C:\Program Files\Ergon\ergon.exe` and by the SHA-256 in `SHA256SUMS`, or sign the build. Approve the remote-support feature.
5. **Network:** outbound HTTPS from PCs to the hub's name; outbound HTTPS from the hub to the model service and the other hosts in 2.7. No inbound rule is needed on PCs when phone access is off.
6. **Deployment tooling:** the installer supports silent installs for Intune or SCCM: `Ergon-Setup.exe --silent --no-phone --code "<pairing code>"` (a code is one-time and valid for one PC).

## 6. What we have not proven

- Nothing here was scanned by a real Qualys instance or agent; we have no licence or scanner. The report above predicts findings from what we can observe and from how these tools generally behave.
- The VPS host, Coolify and Traefik behaviour is from their documentation (section 2.4 commands confirm it).
- The container image was not built in this session (no Docker daemon access), so its package list is unscanned.
- Windows behaviour under a real corporate EDR, AppLocker or WDAC is untested.
