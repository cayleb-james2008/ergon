# One way per job

Rule (owner, Dec 7): the best single way to do each thing. Fewer tools in the agent's prompt, fewer settings for a person to weigh.
A "hidden alias" still works by name (saved scripts, old tests, stored data) but is no longer shown to the agent.

Agent tool prompt: 9 fewer lines and about 1,900 fewer bytes than main without the first change (19,117 bytes after); the helpers change (Dec 8) took it from 67 lines and 19,484 bytes to 62 lines and 18,959. A test (`tool_registry`) holds the ceiling.

## Done in this change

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
| Run helpers in parallel | `delegate`, five `spawn_sub_session`-family tools, four `swarm` tools | `delegate` for one job, `swarm` for several side by side | The five sub-session tools, the `/api/sessions/*` routes, the session board and the main-chat "sub-chats" prompt block are gone. A chat an older box opened that way still opens (it is a normal chat now). The `delegate` and `swarm` lines say which to use. Real-model pick check: `scripts/helpers_proof.py` |

## Found, not collapsed yet (needs a decision or touches other work)

| Job | Overlap | Proposed single way |
|---|---|---|
| Recall | `memory_recall`, `recall_lessons`, `read_company_memory`, memory.md block | one `memory_recall` that searches all three stores |
| Write a lesson/fact | `update_memory`, `record_lesson`, `write_company_memory` | `update_memory` with a `scope` (me / company) |
| Recurring work | `schedule_task` (agent), routines, pipelines, goal loops, duties, growth experiments | routines as the one engine; the rest become routine templates |
| Save a procedure | `record_workflow`, library skills, playbooks (growth), recorded workflows block | `build_tool` for runnable, `record_workflow` for notes only; playbooks fold into library |
| Send email | `invoke_connector work-email-send`, `run_plugin_action` google-gmail/outlook, `desktop_action` | plugin action for the person's own mailbox, connector only for system mail |
| Act in an app | `run_plugin_action`, `desktop_action`, `run_cli_adapter`, MCP tools | plugin first, then desktop, then CLI |
| Import | `import_records` (already one door; sources are csv, mail, web, db behind it) | no change |
| Built-in workflows | eight vertical tools (`draft_brief`, `triage_inbox`, ...) overlap `learn_task` output | keep until `learn_task` tools replace them in the library |
| Settings screens | Simple/More tools mode, work-preference notes vs pinned context vs memory, delegation audit sliders | frontend is owned by other work; merge preferences and pinned notes into one list |
