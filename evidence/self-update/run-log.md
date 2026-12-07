# Ergon updating Ergon: the lab run (6 Dec 2026)

A copy of the replica lab of its own (Ubuntu server installed by the real box installer with Coolify, one Windows 11 PC running `ErgonService`, a private internet). The release maker is a third Ergon with `ERGON_OPERATOR=1`. Releases are served by a stand-in release host inside the lab, signed with the operator's Ed25519 key. The model is the real one (hy4-flash).

**Planted on purpose:** the base version of the lab had a misspelled status line ("Sugesting an improvment to Ergon"), and the last release was written to break the Windows service.

| Step | What happened | File |
|---|---|---|
| Installer rerun with `--ref` | Coolify built and ran the new version (before the fix it kept the old one). The rerun returned before the build finished: fixed in the installer after this run | this log |
| Agent notices | Told about the words on screen, the company's agent filed it as Ergon's own | `01` |
| Company says yes | A ticket with five fields left the company | `02`, `03` |
| Fix written | The model changed one line from the quoted words | `04` |
| 1st release (0.51.6) | The release command had no sign-in for `git push`; the server step failed and the rollout stopped before the PC | this log |
| 2nd release (0.51.9) | Server healthy; the PC step failed on a lab-script fault; automatic undo rebuilt the server and the PC installed 0.51.10 by itself | `07` |
| 3rd release (0.51.11) | Sent by the operator's rule without a click: server healthy, PC installed it, restarted and answered | `08` |
| One-tap undo | Server and PC on 0.51.12, previous words back | `10`, `09` |
| Broken release (0.51.13) | Passed tests (Linux), server healthy; the PC's service never answered, the PC put its old program back itself, the check failed and the automatic undo ran (0.51.14). The PC got it; the server's rebuild finished seconds after the 15-minute check gave up on a heavily loaded machine, so the card said the undo had failed | `11`, `12` |
| One tap on that card | Undo ran again: server and PC both on 0.51.15, card said undone | `12`, `14` (full record; its chain checked out) |

Testing in the lab found and fixed: a privacy check that treated the default name "You" as a leak; a patch path form the risk rules did not read (`i/`, `w/`); build and test commands inheriting the server's passwords and keys; an undo that looked finished while still running.

**Not shown here:** more than one PC (one in the VMs; ring order and "the rest never got it" are tests, `tests/ship.rs`); the GitHub-signed public release path (the lab uses the operator's own signed host); a company reaching an operator over the internet (here a private lab address); the five-minute look of an unattended PC (the lab restarted the service to make it look at once).
