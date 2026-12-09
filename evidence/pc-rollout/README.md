# Item 8 — PC Rollout & Windows 11 Proof Evidence

Branch: `feat/item-8-pc-rollout`  
Real model: DeepSeek V4.1 Flash (`deepseek-v4.1-flash`)  
Windows VM: `ERGON-W11` (Windows 11 x86_64 KVM, clean overlay per proof)  
Linux host PC (ring 2 / company box): `x86_64-unknown-linux-gnu`

## 1. Automated & Cross-Platform Build Checks

Ran via `env -u RUSTUP_TOOLCHAIN CARGO_TARGET_DIR=/home/cayleb/Work/scratch/ergon-vision/cargo-target ./scripts/lab/heavy cargo ...`:

| Check | Result | Notes |
| --- | --- | --- |
| `cargo clippy --locked --all-targets` | Exit 0 | 0 warnings in `update_rings.rs`, `update.rs`, `windows-desktop` |
| `cargo xwin check --locked --target x86_64-pc-windows-msvc --lib --bins` | Exit 0 | Windows target compiles cleanly |
| `cargo test --locked --lib tool_registry` | 3/3 passed | Prompt size remains under `19_500` cap |
| `cargo test --locked --test update_rings --test vision_docs` | 2/2 (`update_rings`, 113.38s) + 3/3 (`vision_docs`) | 5-PC separate-process rollout, ring soak, stop-on-undone, `go_anyway`, `pause` |

## 2. Real-Model IT Desk Routing Proof (`scripts/rings_proof.py`)

Executed against `ergon-hub` with `deepseek-v4.1-flash` via `./scripts/lab/aislot --max 20m` (3 repeats per check, 18/18 passed):

| Check | Passed | What Was Verified |
| --- | --- | --- |
| `behind` | 3/3 | Explains first-ring 6h soak hold (`RAY-PC`, `ESTIMATE-3`), `not running` (`FRONT-DESK`), and never-reported (`WAREHOUSE-1`) while `ADA-PC` is current |
| `stopped` | 3/3 | Explains stopped rollout for `0.52.1` due to `ADA-PC` rollback while `RAY-PC` and `ESTIMATE-3` stay on `0.52.0` |
| `pilots` | 3/3 | Names `RAY-PC` (`pilots=RAY-PC`) into ring 1 via approval proposal |
| `go` | 3/3 | Proposes `go anyway` approval for stopped version `0.52.1` |
| `pause` | 3/3 | Proposes `pause=true` approval to hold rollout |
| `employee` | 3/3 | Refuses ring changes / `pilots` / `go` / `pause` when asked by a non-admin employee |

Seeded non-AI sanity run (`--seed-only`): `seed_check: true`, `employee_refused: true`.

## 3. Windows 11 VM Proof (a): Update Rings (Box + Windows Ring 1 + Linux Ring 2)

Configuration: Base version `0.51.11`, loopback company box + HTTPS/tunnel + synthetic release feed (`ERGON_UPDATE_ALLOW_UNSIGNED=1`, `ERGON_RING_SOAK_SECS=90`, `ERGON_RING_BATCH=1`, `ERGON_WATCH_TICK_SECS=15`).
Two enrolled PCs:
- `ERGON-W11` (`ring: first`, `owner: ada-admin`, Windows 11 VM)
- `SAM-PC` (`ring: everyone`, `owner: sam-worker`, Linux PC process)

### S1 — Good Build `99.10.0` (Windows sha `1fb9d4d49302`, Linux sha `51d9172767cb`)
- `+50.7s`: `ERGON-W11` updated to `ergon 99.10.0`, `ErgonService` `Running`, `/api/health` HTTP `200`, `ErgonNodeAgent` self-restarted onto `99.10.0` (`update.json`: `{"trial":{"from":"0.51.11","starts":1,"version":"99.10.0"},"undone":null}`).
- During the `90s` soak window, `SAM-PC` remained held on `0.51.11` (`sam_held_during_soak: true`).
- `+155.8s`: After soak expiry, `SAM-PC` updated to `99.10.0`.
- `pc_updates` table snapshot: both `ERGON-W11` (`ring: first`) and `SAM-PC` (`ring: everyone`) reported `running: "99.10.0"`, `state: "up to date on 99.10.0"`.

### S2 — Crashing Windows Build `99.20.0` (Windows sha `1e7301037a4c`, Linux sha `c9859a9e1322`)
- `+45.8s`: `ERGON-W11` started `99.20.0` (`starts: 0`, service crashed).
- `+57.2s`: Service restart attempt (`starts: 1`, service crashed).
- `+92.9s`: `update::go_back` swapped `ergon.exe` back to `99.10.0` (`1fb9d4d49302`, `{"trial":null,"undone":"99.20.0"}`).
- `+123.2s`: `ERGON-W11` `ErgonService` back to `Running`, `/api/health` HTTP `200` on `ergon 99.10.0`.
- `+132.0s`: Admin desk raised **1** pending card (`id: "d1796831768854-1"`, `fingerprint: "rings:99.20.0"`, `title: "Update 99.20.0 stopped"`, `summary: "Version 99.20.0 stopped at the first ring: ERGON-W11"`).
- Held past `90s` soak: `SAM-PC` was never sent `99.20.0` (`sam_version: "ergon 99.10.0"`), and `pc_updates` showed `"99.20.0 is stopped: ERGON-W11 went back to 99.10.0 because 99.20.0 did not work there"` on both rows.

### S3 — Recovery Build `99.30.0` (Windows sha `46fa758d0def`, Linux sha `bab385c524ce`)
- `ERGON-W11` updated and soaked cleanly, then `SAM-PC` followed; `pc_updates` showed both PCs `running: "99.30.0"`, `state: "up to date on 99.30.0"` (`ErgonService` `Running`, `/api/health` HTTP `200`, `update.json`: `{"trial":null,"undone":"99.20.0"}`, `decisions_count: 2`).

## 4. Windows 11 VM Proof (b): `update_replay` on Final Build (`READ-29`)

Clean `ERGON-W11` install of `ergon 0.51.11` with `deepseek-v4.1-flash` via loopback model proxy (`ERGON_UPDATE_ALLOW_UNSIGNED=1`, synthetic release feed):
- Seeded 4 real finished tasks on `ERGON-W11` (`seeded_tasks=4`: writing `note-1.md`, `note-2.md`, reading `prices.txt`, reading `orders.csv`).
- **Planted regression (`99.40.0`, `read_file` returns empty placeholder)**: `POST /api/update/install` held the candidate with **HTTP `409`**, binary SHA-256 unchanged (`same_sha=True`), held line `"Tried on 4 of your recent tasks: the answers held up, but the new version needed about 3.1x as many steps as the one you run now on the same tasks. Version 99.40.0 was not installed."` (`calls: 45`, `steps: 3.09x`, `tokens: 2.68x` (`326325`), `secs: 64`, `tried: 4`).
- **Clean final candidate (`99.50.0`, same source)**: `POST /api/update/install` returned **HTTP `200`** in `41.3s`, binary swapped (`swapped=True`, `ergon 99.50.0` running on trial `{"from":"0.51.11","starts":1,"version":"99.50.0"}`), `"tried": "Tried on 4 of your recent tasks: none got worse."` (`calls: 24`, `steps: 0.85x`, `tokens: 0.90x` (`187549`), `secs: 36`, `tried: 4`).

## 5. Windows 11 VM Proof (c): Timed 1-Link New Employee PC Join

Measured wall-clock time on clean Windows 11 VM from launching HTTPS 1-link `Ergon-Setup.exe` download/install (`https://127.0.0.1:18490/api/install/Ergon-Setup.exe?token=...&role=employee&port=8787`) until `ERGON-W11` was enrolled, `status: "online"`, `remote_active: true`, appearing in `pc_updates` (`up to date on 0.51.11`), and answering `http://127.0.0.1:8787/api/health` HTTP `200` (`version: "0.51.11"`):
- Setup installer time: **`23.43s`**
- Total elapsed time to online enrolled agent answering health checks: **`26.52s` (`0m 26.52s`)**

## 6. Limits & What Remained Stubbed

- Release API & signatures used loopback synthetic feeds with `ERGON_UPDATE_ALLOW_UNSIGNED=1`.
- VM Proof (a) shortened the first-ring soak from `6h` to `90s` (`ERGON_RING_SOAK_SECS=90`).
- VM Proof (b) exercised `/api/update/install` directly against a planted `read_file` fault and clean final build; the interactive `"install anyway"` button on Windows UI was checked on an earlier build and not re-clicked in Proof (b).
- Host VM cleanup verified after all proofs: `item8-win11` QEMU VM stopped, temporary overlay deleted, and proof listeners on ports `18490-18499` / `18400-18409` terminated.
