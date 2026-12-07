# The practice company

A whole made-up company on one Linux computer, to try Ergon the way a real one would meet it: a server installed with the published installer, a Windows 11 PC with mail, a shared drive and a calendar, and stand-ins for Microsoft 365 and DNS. The lab has no way out to the internet except the model, and no mail reaches a real person.

- `lab.py build NAME` makes the golden copy once, `lab.py start NAME` brings a copy up in seconds, and `lab.py --help` lists the rest. Several copies run side by side; each needs about 13 GB of memory.
- `company.py` makes another company from a seed: its people, trade, jobs, mail, files, and the work waiting for one employee with the facts a right answer holds.
- `night.py NAME` runs unattended. Each round makes a company, invites the employee, installs Ergon on their PC and asks for all of their work with the real model while something breaks (a restart, a lost connection). Then the employee leaves and must be locked out. `nights/DATE/report.md` says in plain words what went wrong; the same `--seed` gives the same company again.

Using it by screenshot, mouse and keyboard, scenario files and the testing rule: [docs/LAB.md](../../docs/LAB.md).

Set `ERGON_LAB_DIR` to the folder that holds the copies, and `LAB_MODEL_KEY` to a model key. The key is only read from the environment.
