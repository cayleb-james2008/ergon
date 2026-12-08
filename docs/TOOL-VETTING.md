# Finding and vetting open-source tools

When nothing Ergon has can do a job, the agent can look for a free open-source tool, have it checked, and ask one
administrator for a yes. Nothing is installed for anyone before that yes.

## How a request goes

1. A person asks for something nobody has set up ("I need to read these Excel price lists"). The agent calls
   `find_tool {"need": "excel xlsx"}`. It searches the official MCP registry and npm.
2. Up to six candidates get the quick checks (below). The agent sees which passed and which were refused, and why.
3. The agent picks one that fits and calls `find_tool {"add": "<package>"}`. That runs the full checks: it downloads
   the package, installs it with no install scripts, reads its code, asks the AI to read it too, and starts it once
   with the network cut off to see what it can do.
4. A tool that passes becomes one card on the administrator's Today list: what it is, its licence and risk, what it was
   checked for, what it can do. A tool that fails leaves nothing behind: no card, no files, no record except a line
   in "turned away" (an administrator can ask the agent "what tools did you turn down?").
5. Yes puts it on for every agent in the company. Its actions still ask before they change anything. No is remembered
   for 90 days so the same tool is not offered again.
6. An administrator can say "take out the <name> tool" at any time: it goes for everyone and its files are deleted.
7. Once a week every tool the company uses is looked at again. A new version is checked from scratch and offered as
   an update card ("Yes, update it"; undo goes back to the version before). A new version that fails is not offered;
   the administrator gets a note, and the old version keeps running.

## The checks

| Check | Refused when |
|---|---|
| Licence | not one of MIT, Apache-2.0, BSD, ISC, MPL-2.0, 0BSD, Unlicense, CC0, BlueOak, Python-2.0, zlib; or the package and its code page disagree |
| Name | close to an official or popular name (`@modelcontextprotocal/server-filesystem`), for the tool or any direct dependency |
| Age and upkeep | package or code page under 30 days old, archived, no maintainer listed, no public code page, newest version under 3 days old (the newest settled one is used instead) |
| Install scripts | it runs anything while installing (the install runs with scripts off, so nothing ran) |
| Known problems | any security advisory on the tool itself, or a malware report anywhere in what it installs (advisories on parts it uses raise the risk instead) |
| Its code | gathers every setting on the machine and sends data out, reads key files and sends data out, hard-coded drop addresses, runs code it decoded or downloaded, sets itself to start again, mines coins, hides what it does |
| The AI read | the AI reads the code the scan did not flag; it can only make a tool look worse, never better |
| Start with no network | the program does not start, answers badly, or lists no actions |

What could not be checked (no AI, no network cut-off on this computer, a code host that did not answer) never counts
as a pass: it is said on the card and raises the risk to Medium.

## The sandbox

The trial run uses a Linux seccomp filter set before the program starts: it cannot open an internet socket (only
local ones), cannot use io_uring, and cannot reach into another program. It works without administrator rights and
inside containers. It does not limit what the program can read on disk, which is why the code is read first.

## Limits, said plainly

- npm programs only (Node is needed on the server; the box's Docker image does not carry it yet).
- A tool that needs an account key to work is listed but cannot be set up through this yet.
- Skill collections are not searched; only MCP servers.
- Only the tool's own files are read for theft; its dependencies are checked against the advisory database and for
  look-alike names, not read.
- The kernel cut-off is Linux on x86-64 and arm64. Elsewhere the card says the trial could not be run that way.
- GitHub allows 60 lookups an hour without a token; set `ERGON_VET_GITHUB_TOKEN` on a busy box.

## Where it lives

`src/tool_vet.rs` (flow, store, card, updates), `src/tool_vet/checks.rs` (the judgement, pure and tested),
`fetch.rs` (registry, npm, code host, advisories), `trial.rs` (install, start with no network).
Stand-in services for tests: `scripts/vet_world.py` (npm, MCP registry, code host and advisories in one, with bad
packages planted). Real-model proof: `scripts/tool_vet_proof.py`.
The sources can be pointed elsewhere with `ERGON_VET_REGISTRY`, `ERGON_VET_NPM`, `ERGON_VET_DOWNLOADS`,
`ERGON_VET_GITHUB`, `ERGON_VET_OSV`.

## Proof so far

Real model (DeepSeek V4.1 Flash), stand-in world, `scripts/tool_vet_proof.py`, third run:
- 7 of 10 everyday asks for a missing capability ended with a vetted tool waiting for a yes (bar 7). Two of those took
  over 12 minutes because the shared AI key was busy. Three asks (QR codes, barcodes, UPC lookup) got no tool.
- 3 of 3 planted bad packages refused (wrong licence, data theft, look-alike), plus one extra look-alike by exact name.
- 10 of 10 cards read plainly (what it is, licence, risk).
- Not shown on the real run: after the yes, the tool appearing on the asker's agent, and the undo step. Both are covered
  by `src/tool_vet/tests.rs`. The yes message now only says the asker has it when that really happened.
