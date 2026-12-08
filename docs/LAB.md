# The test lab

A whole made-up company on one Linux computer: a server installed with the published box installer (Coolify, Headscale, Ergon), Windows 11 PCs with mail, files and a calendar, a phone-sized browser, and stand-ins for Microsoft 365, DNS and certificates. No mail reaches a real person.

## The rule

Automatic tests run first. Then a new or changed feature is used here the way an employee uses it, **looking at screenshots and using the mouse and keyboard only**, including the awkward cases. It is not done until that has happened. `lab.py pc`, `lab.py box` and the `.mjs` helpers set a scene up; they are not how a feature is tested.

## Use it

```bash
export ERGON_LAB_DIR=/path/to/the/lab/folder        # holds img/, gold/ and run/
export LAB_MODEL_KEY=...                             # set: asks reach the real model; unset: a scripted one
cd scripts/lab

python3 lab.py up my-scenario.json                   # start (a clean first day every time)
python3 lab.py shot RUN pc1 screen.png               # look
python3 lab.py click RUN pc1 640 450                 # act (--double, --right, drag, scroll)
python3 lab.py type RUN pc1 'quote for 12 chairs'
python3 lab.py key RUN pc1 enter                     # also ctrl+l, alt+f4, win
python3 lab.py reset RUN                             # back to how it started
python3 lab.py down RUN
```

Screenshot pixels are click coordinates. Start long-lived labs inside `systemd-run --user --scope` so they outlive the shell.

## A scenario

```json
{
  "gold": "demo",
  "run": "mytest",
  "computers": { "box": 6144, "pc1": 4096, "pc2": 4096 },
  "ref": "v0.51.7",
  "company": "~/path/to/another-company",
  "net": { "pc1": "delay 150ms loss 2%" }
}
```

- `gold`: the saved company to start from. `computers`: which to boot and their memory in MB (left out: the saved ones, ready in seconds). A PC the golden copy lacks is made new.
- `ref`: a release tag or branch the box is moved to, and the setup program employees download. `lab.py version RUN OTHER-REF` is an update or a rollback.
- `company`: a folder made by `company.py`. Private presets stay outside this repository.
- Several runs with different companies can be up side by side.

## Things that go wrong on purpose

| What happens | Command |
|---|---|
| A PC loses its network | `lab.py net RUN pc1 off`, then `ok` |
| A bad connection | `lab.py net RUN pc1 'delay 300ms loss 5%'` |
| The server or a PC loses power | `lab.py reboot RUN box` |
| An update that has to be undone | `lab.py version RUN <ref>` there and back |

## A phone

```bash
python3 lab.py phone RUN boss join                   # onto the company's private network
python3 lab.py phone RUN boss goto https://ergon.<company domain>
python3 lab.py phone RUN boss shot phone.png         # then tap X Y, type TEXT, key Enter, scroll 600
```

## Memory

`up` refuses to take the host past 70% of its memory (`LAB_MEM_CAP`). A box and one PC need about 10 GB. `lab.py status` shows what is running; stop what you are done with. Keep real-model asks to two at a time.

Heavy builds and tests: always wrap them in `scripts/lab/heavy` (for example `scripts/lab/heavy cargo test`).
It runs them one at a time on this computer, at low priority with four jobs, so never run two cargo builds side by side.

Real-model runs: always wrap them in `scripts/lab/aislot` (for example `scripts/lab/aislot python3 proof.py`).
At most two run at a time on this computer, first come first served, because the shared key is rate-limited.
There are two lanes. A run declared with `--max 15m` or less is short; anything else is long. Long runs go one at
a time, so a short check never waits behind a queued long one; short runs also use the long place when no long
run holds or waits for it. Declare short only what really finishes within 15 minutes.
A place is held only while the wrapped command runs: do not wrap a sleep loop to keep one. A command that prints
nothing for 40 minutes is ended and its place freed; declare more with `--max 2h` (at most 3h), or name the file
it writes with `--watch FILE` so its growth counts as progress.
`scripts/lab/aislot --status` shows who holds the two places, how long they have left and who is waiting.

## Findings

Write each one down when you see it: the screenshot's name, how bad it is, and what the person saw. Then one fix, one small regression check, one commit.
