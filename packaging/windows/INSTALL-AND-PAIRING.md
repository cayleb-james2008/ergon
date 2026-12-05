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

In the hub's management console, "Add employee workstation" produces a **pairing code**, one line that starts with `ergonpair1.`. It carries the hub address, the one-time token and the hub's public key. The employee runs `Ergon-Setup.exe`, pastes the code into the single field, and clicks Install.

The setup also accepts, in the same field: the installer link from the console (even when a mail scanner or Google has wrapped it in a redirect), a bare hub address plus token, or the hub key. A link to a web page (for example a Gmail message) is refused with advice, before anything is installed.

An `Ergon-Setup.exe` downloaded from the hub itself already has all of this inside and shows no fields to fill.

Silent install (for scripts): `Ergon-Setup.exe --silent --code "ergonpair1...."` (or `--hub URL --token ergd_...`). Add `--no-launch` to skip opening the app.

### What setup does, in order

1. Reads the pasted text and refuses anything that is not a hub (no files are touched yet).
2. For an `http://` hub, calls `GET /api/health` and checks it is an Ergon management hub, so a redirect or login page is reported as such.
3. Chooses a free local port (8787, or the next free one).
4. Copies the program files and **pairs with the hub before** the service, tasks and shortcuts are created.
5. Installs the service, firewall rule, workstation-agent task and shortcuts.

If any step fails, the setup shows the real error (the hub's own refusal text where there is one), **removes what it created** (service, tasks, firewall rule, shortcuts, files, a data folder it created), and keeps `install.log`. An earlier working install is left alone. Tokens are written to the log as `ergd_***`.

## Network exposure (management installer)

* The hub's **management pages are loopback-only** (`/manage` and its API answer only to the hub PC itself) regardless of how the hub is bound.
* The hub **port** is opened to other PCs only if "Let employee PCs on this network reach the hub" is ticked (default on, since employees pair over the network). Then the service binds `0.0.0.0` and setup adds one Windows Firewall rule named `Ergon Server (TCP <port>)`: inbound, TCP, that single port, that single program (`ergon-manager.exe`), profiles **Private and Domain only** (never Public).
* Unticked (`--no-phone` on the command line): the hub binds `127.0.0.1`, no firewall rule is created, and only this PC can reach it.
* Uninstall removes the rule for the port recorded in `ergon.env`.

If a network is classified Public, employees on it cannot reach the hub; change the network profile to Private rather than widening the rule.

## Shared computer (employee and hub on one PC)

The employee app takes the next free port when 8787 is taken, and the console never hands out the hub's own port as the employee port. Both editions can be installed on the same computer.

## Updates

A management build follows the management release (`ERGON_UPDATE_REPO`, default `cayleb-james2008/ergon-management`). It refuses to check or apply anything from the public employee release, so it can never turn itself into the employee edition. The management release repository is private; until an access token is supported, update a management hub by running the new management installer.
</Content>
