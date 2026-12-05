# Windows install and pairing

Two installers exist. They install side by side (different service, folder and uninstall entry).

| | Employee `Ergon-Setup.exe` | Management `Ergon-Setup.exe` (private release) |
|---|---|---|
| Service | `ErgonService` | `ErgonManagementService` |
| Folder | `C:\Program Files\Ergon` | `C:\Program Files\Ergon Management` |
| Data | `C:\ProgramData\Ergon\data` | `C:\ProgramData\Ergon Management\data` |
| Default port | 8787 (next free port if taken) | 8787 (next free port if taken) |
| Log | `C:\ProgramData\Ergon\logs\install.log` | `C:\ProgramData\Ergon Management\logs\install.log` |

## Pairing an employee PC: paste one thing

In the hub's management console, "Add employee workstation" asks you to select the employee account and produces a **pairing code**, one line that starts with `ergonpair1.`. It carries the hub address, the one-time token and the hub's public key. The employee runs `Ergon-Setup.exe`, pastes the code into the single field, and clicks Install. The hub must use HTTPS with a certificate trusted by the PC; plain HTTP is accepted only for a hub on the same machine's loopback address.

For a hub using a private certificate authority, IT must trust that CA in Windows for the desktop WebView and set `ERGON_HUB_CA_CERT` to the public CA PEM file when launching setup. Setup copies the public certificate into the Ergon data directory for the background agent, which does not inherit setup's environment. Treat that directory as security-sensitive and manage CA rotation deliberately. Publicly trusted certificates do not need this setting.

The setup also accepts, in the same field: the installer link from the console (even when a mail scanner or Google has wrapped it in a redirect), a bare hub address plus token, or the hub key. A link to a web page (for example a Gmail message) is refused with advice, before anything is installed.

An `Ergon-Setup.exe` downloaded from the hub itself already has all of this inside and shows no fields to fill.

Silent install (for scripts): `Ergon-Setup.exe --silent --code "ergonpair1...."` (or `--hub URL --token ergd_...`). Add `--no-launch` to skip opening the app, `--port N` to choose the local port.

### What setup does, in order

1. Reads the pasted text and refuses anything that is not a hub (no files are touched yet).
2. For an `http://` hub, calls `GET /api/health` and checks it is an Ergon management hub, so a redirect or login page is reported as such.
3. Chooses a free local port (8787, or the next free one).
4. Copies the program files and **pairs with the hub before** the service, tasks and shortcuts are created.
5. Installs the service, firewall rule, workstation-agent task and shortcuts.

If any step fails, the setup shows the real error (the hub's own refusal text where there is one), **removes what it created** (service, tasks, firewall rule, shortcuts, files, a data folder it created), and keeps `install.log`. An earlier working install is left alone. Tokens are written to the log as `ergd_***`.

## Network exposure

**Employee installer: loopback-only by default.** The workstation agent connects out to the hub. The local service binds `127.0.0.1` and creates no Windows Firewall rule. After pairing, the desktop app opens the hub's sign-in screen; the employee signs in using the account selected when the code was created. An unpaired installation continues to open its local workspace. If the hub address is invalid or uses remote HTTP, the app shows an error rather than silently opening a different workspace. Opt in to phone and same-network access with the checkbox ("Also let phones and other PCs on this network open Ergon on this PC") or `--phone`; that binds `0.0.0.0` and adds one rule (see below).

**Management installer: the hub port is reachable by employee PCs by default**, because employees pair over the network. The management pages themselves are **loopback-only** (`/manage` and its API answer only to the hub PC) regardless of how the hub is bound. Untick "Let employee PCs on this network reach the hub" (or pass `--no-phone`) for a hub used from this PC alone: it then binds `127.0.0.1` and creates no rule.

When a service is reachable from other PCs, setup adds **one** inbound rule named `Ergon Server (TCP <port>)`: TCP, that single port, that single program (`ergon.exe` or `ergon-manager.exe`), profiles **Private and Domain only** (never Public). Uninstall removes the rule for the port recorded in `ergon.env`.

If a network is classified Public, other PCs cannot reach a service on it and Windows may ask whether to allow the program; change the network profile to Private rather than widening the rule. Setup itself never opens a listening socket to probe ports (it checks loopback only), so it never triggers that prompt.

## Shared computer (employee and hub on one PC)

The employee app takes the next free port when 8787 is taken (a service on loopback or on all interfaces both count as taken), and the console never hands out the hub's own port as the employee port. Both editions can be installed on the same computer; each removes only its own shortcut, service, task and rule, and the hub edition never touches the employee's `ErgonNodeAgent` task.

## Updates

A management build follows the management release (`ERGON_UPDATE_REPO`, default `cayleb-james2008/ergon-management`). It refuses to check or apply anything from the public employee release, so it can never turn itself into the employee edition. The management release repository is private; until an access token is supported, update a management hub by running the new management installer.
