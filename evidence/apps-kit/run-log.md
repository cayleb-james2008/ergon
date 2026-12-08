# Apps get the company's data and login: real-model run

Model deepseek-v4.1-flash. 2026-12-08 12:34 UTC. Employee stand-in calls: 4.

Passed 4 of 6.

| App | Kind | Passed | Asked first | Checks that failed |
|---|---|---|---|---|
| vendor-orders | tracker | yes | yes | - |
| install-schedule | board | yes | yes | - |
| repair-requests | intake form | NO | no | the owner has a note on Today after a request was logged |
| truck-check | checklist | NO | yes | passes the real-window grade |
| parts-prices | price lookup | yes | yes | - |
| leak-test | isolation | yes | - | - |

## vendor-orders: PASS
- read the build guide: yes
- left a Would this help card with a preview: yes
- page uses the kit's tables and mount: yes
- page has no storage, login or network of its own: yes
- seed rows are served from the company database: yes
- in the company library after yes: yes
- live page served after yes: yes
- passes the real-window grade: yes
- grade: 55/55 checks passed

## install-schedule: PASS
- read the build guide: yes
- left a Would this help card with a preview: yes
- page uses the kit's tables and mount: yes
- page has no storage, login or network of its own: yes
- seed rows are served from the company database: yes
- in the company library after yes: yes
- live page served after yes: yes
- passes the real-window grade: yes
- grade: 55/55 checks passed

## repair-requests: FAIL
- read the build guide: yes
- left a Would this help card with a preview: yes
- page uses the kit's tables and mount: yes
- page has no storage, login or network of its own: yes
- seed rows are served from the company database: yes
- in the company library after yes: yes
- live page served after yes: yes
- page tells the owner when a request comes in: yes
- passes the real-window grade: yes
- the owner has a note on Today after a request was logged: NO
- grade: 55/55 checks passed

## truck-check: FAIL
- read the build guide: yes
- left a Would this help card with a preview: yes
- page uses the kit's tables and mount: yes
- page has no storage, login or network of its own: yes
- seed rows are served from the company database: yes
- in the company library after yes: yes
- live page served after yes: yes
- each person sees only their own rows (the page was built with rows: own): yes
- passes the real-window grade: NO
- grade: 54/55 checks passed
FAIL [desk-light] an edit is kept in the app's tables tables moved from revision 1 to 1

## parts-prices: PASS
- read the build guide: yes
- left a Would this help card with a preview: yes
- page uses the kit's tables and mount: yes
- page has no storage, login or network of its own: yes
- seed rows are served from the company database: yes
- in the company library after yes: yes
- live page served after yes: yes
- passes the real-window grade: yes
- grade: 55/55 checks passed

## leak-test: PASS
- no app reads another app's tables: yes
- each app still serves its own seed rows: yes
- signed out, an app's tables are closed: yes
- vendor-orders: everyone sees a row anyone adds: yes
- install-schedule: everyone sees a row anyone adds: yes
- repair-requests: everyone sees a row anyone adds: yes
- truck-check: the coworker does not see the employee's row, the employee and the administrator do, and the coworker cannot remove it: yes
- parts-prices: everyone sees a row anyone adds: yes
- a note sent by the coworker lands on the owner's Today: yes
- and not on the coworker's: yes

##[error]Process completed with exit code 1.
