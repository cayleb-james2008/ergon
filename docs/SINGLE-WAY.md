# One way per job

Rule (owner, Dec 7): the best single way to do each thing. Fewer tools in the agent's prompt, fewer settings for a person to weigh.
A "hidden alias" still works by name (saved scripts, old tests, stored data) but is no longer shown to the agent.

Agent tool prompt: 18,667 bytes, against a ceiling of 19,500 that a test (`tool_registry`) holds. (Recurring work added under 100 bytes: `schedule_task` also lists, pauses and retimes the company's jobs and says to name a job in `replaces` to move it; no tool was added.)

## One way

| Job | Overlapping options today | The one way | Change |
|---|---|---|---|
| Learn work from a video or a description | `learn_task`; `read_file` on a video (watched it, no teaching flow) | `learn_task {task, video?}` | `read_file` on a video now points to `learn_task` |
| Make a reusable tool | `build_tool`, `test_tool`, `publish_skill` | `build_tool` (tests, try-out and library publish are in it) | `test_tool`, `publish_skill` hidden |
| Table totals | `query_table`, `aggregate_vault` | `query_table` (`glob` for many files) | `aggregate_vault` hidden, `query_table` routes a `glob` to it |
| Library lookup | `browse_library`, `inspect_library_item` | `browse_library` (`item_id` to inspect) | `inspect_library_item` hidden |
| Find text in files | `search_files`, `search_vault` | `search_vault` | `search_files` hidden (also dropped from the subagent prompt) |
| Write a document | `write_document`, `write_file` + `export_file` | `write_file` then `export_file` | `write_document` hidden |
| Read web pages | `fetch_url`, `research` | `fetch_url` | `research` hidden |
| Remember about a person | `update_memory` (memory.md), `memory_retain` (Hindsight) | `update_memory`; Hindsight is fed by the run itself | `memory_retain` hidden |
| Consolidate memory | `memory_reflect`, `harness_steward reflect` | `harness_steward` | `memory_reflect` hidden |
| Look something up | `memory_recall`, `recall_lessons`, `read_company_memory` | `memory_recall` (person's memories, company lessons, company memory) | the other two hidden; a recall that returns colleagues' company memory counts as outside content |
| Write a lesson or fact | `update_memory`, `record_lesson`, `write_company_memory` | `update_memory` with `scope` (`me`, `company`, `role:`, `client:`) and `when` for a lesson | the other two hidden; shared notes still go through the same checks and stay main-agent only |
| Work side by side | `delegate`, five sub-chat tools, `swarm` | `delegate` for one job, `swarm` for several | The sub-chat tools, the `/api/sessions/*` routes, the session board and the main chat's sub-chat block are removed (no longer just hidden). A chat an older box opened that way still opens, as an ordinary chat. Real-model pick check: `scripts/helpers_proof.py` |
| Work in an app | `run_plugin_action`, `invoke_connector`, `mcp.<server>.<tool>`, `run_cli_adapter`, `desktop_action` | `use_app {app, action, args}` | `run_plugin_action` hidden; the others still work by name for saved scripts. See "Reaching an app" below |

## Reaching an app

The agent says which app and what to do; Ergon picks the way (`src/app_route.rs`). The call is rewritten into the concrete tool before any rule runs, so approvals, the tripwire, spaces and read-only access are exactly as before.

1. The app's own connection: a signed-in plugin (Outlook, Gmail, Google Calendar, ...) or an outbound connector (Slack, a webhook).
2. Its MCP tools.
3. A program on this computer (`gh` for GitHub, `az` for Azure), never on a company server.
4. Its window on the person's own PC, found by its title.

"email" or "calendar" means the one this company connected, so an Outlook company is never sent to Gmail. An app the company has not connected is refused with a list of what it has, and nothing is held for a yes that could not deliver anything. A way that works is remembered for that app and tried first next time (`app_routes.json`); one that fails is put behind the others for an hour and the same ask runs through the next way at once, without asking the model again. A refusal ("said NO", "blocked") is final: it does not fall through to a way that might do the thing anyway. With no `action`, the answer lists the app's ways.
| Recurring work | routines, `schedule_task`, pipelines, the company's follow-up, morning-brief, meeting-prep and access-review clocks, growth priorities | routines, all listed together in the chat's Background work tray | the four company clocks and each growth priority are routine templates (`tpl-follow-ups`, `tpl-brief`, `tpl-meeting-prep`, `tpl-access-review`, `tpl-growth-<id>`); `schedule_task` also lists, pauses and retimes them; stored jobs keep their place in the schedule |

## Looked at and left as they are

| Job | What there is | Why it stays |
|---|---|---|
| Send email | `use_app` (app "email"), `desktop_action` | `use_app {"app": "email", "action": "send_mail"}` goes from whichever mailbox the company connected (Outlook, Gmail, or a work address), held for Approve | `desktop_action` is only for what no app connection covers |
| Save a procedure | `record_workflow`, library skills, company playbook | `build_tool` makes something runnable, `record_workflow` keeps notes, the playbook holds approved test winners. |
| Import | `import_records` | Already one door. |
| Built-in office tools | eight (`draft_brief`, `triage_inbox`, ...) | Kept until learned tools replace them in the library. |
| Settings screens | Simple/More tools mode, preference notes, pinned context | Screen work, not done here. |
| Connect an app with a web API that is not listed | `connect_app {app, docs}`, then `run_plugin_action` `app-<name>` | one door; `build_tool` and `learn_task` are not used for web-API apps. See `docs/APP-CONNECT.md` |

### Recurring work: what is and is not on the one engine

On it: personal routines (pipelines were already routines), the four company jobs, one routine per active growth priority. Goals stay goals (they run until done, not on a clock) and show in the same Background work tray beside the routines. An idea test still runs once; the priority that keeps asking for new ones is the routine.
Not on it: the box's own plumbing timers (backup tick, desk inbox poll, box watch and restore drill, import sync, the weekly improve cycle, filing, and the PC patching tick that dispatches patch jobs and judges fresh PC reports every few minutes). They are not work a person would ask for.
Limits: only the company's admins can pause or retime the company jobs; wall-clock cadences (`daily 08:30`, `weekdays 08:30`) run in UTC unless a cron time zone is given; a stored growth priority becomes a routine the next time it is saved, not at boot. Switching the scheduler off (an operator setting) now stops the company jobs along with every other routine; before, they kept running.
Found on the way: `weekdays 08:30` was accepted and stored but never ran. It does now.
