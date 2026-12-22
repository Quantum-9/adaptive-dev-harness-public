# What Claude Code and Codex really print

Facts for the [adapter spec](../../tests/adapter/adapter.spec.md), recorded on 2026-12-22 on Linux from Claude Code 2.1.347 and Codex 0.179.0. Both programs ran in a throwaway sandbox and talked to a local stand-in for the provider's API with an invented key. No login, model or allowance was used. A stand-in decides only what the model says. Everything else is the program's own output.

## Recordings

Each file in [recordings](recordings/) is one run's standard output. In the Claude Code files the working folder and the path of a socket are replaced by invented ones (`cwd`, `original_cwd` and `messaging_socket_path`). Nothing else is changed. The stand-in asks for one command and then answers `All done.`, except in the refused, the interrupted and the `claude-resumed` and `codex-resumed` run. The `*-read-resumed` runs ask for the command again.

The files show only standard output. The access, the exit codes, the signal and everything below about standard error, processes and files were seen during the runs. The files cannot prove them.

| File | Run | Access | Claude Code exit | Codex exit |
|---|---|---|---|---|
| `*-finished.jsonl` | the command `echo hi` works | edit | 0 | 0 |
| `*-command-failed.jsonl` | the command `exit 3` fails and the Engine goes on | edit (Codex: read) | 0 | 0 |
| `*-failed.jsonl` | the API refuses the request with status 400 | edit | 1 | 1 |
| `*-interrupted.jsonl` | SIGINT to the Engine during `sleep 20` | edit | 0 | 1 |
| `*-resumed.jsonl` | a second prompt in the session of the finished run, without a command | edit | 0 | 0 |
| `*-read.jsonl` | the command `touch wrote` is refused and the Engine goes on | read | 0 | 0 |
| `*-read-resumed.jsonl` | the same again in that session | read | 0 | 0 |

The read files used the arguments of the spec, plus the address of the stand-in. The others ran with the options of an earlier draft: without `--config=project_doc_max_bytes=0` and `--disable=apps`, and some written as two arguments instead of one with `=`. The exact form of the spec then worked in a separate run of a new and a resumed session. The Codex warning about unknown model metadata comes from the invented model name.

## Claude Code: `--print --output-format=stream-json --verbose`

One JSON object on each line, with a `type`:

| Type | Fields that matter |
|---|---|
| `system` with `subtype: init` | `session_id`, `claude_code_version`, `model`, `tools`, `permissionMode` |
| `system`, other subtypes | `ui_invalidate` can come before `init`. `task_started` and `task_notification` surround a longer command |
| `assistant` | `message.content[]`: a block `tool_use` with `id` starts a command, a block `text` is only text |
| `user` | `message.content[]`: a block `tool_result` with `tool_use_id` ends it. `is_error` is true when the command failed |
| `result` | the end event: `subtype`, `is_error`, `terminal_reason`, `result` (text), `session_id`, `usage` |

`usage` has `input_tokens` without cached ones, `cache_read_input_tokens`, `cache_creation_input_tokens` and `output_tokens`. A resumed run counts only itself.

`claude --version` prints `2.1.347 (Claude Code)`. `claude auth status` prints a JSON object with `loggedIn` and exits with 1 when nobody is signed in. Its other fields can name an account.

## Codex: `codex exec --json`

| Type | Fields that matter |
|---|---|
| `thread.started` | `thread_id`, which is the session |
| `turn.started` | none |
| `item.started`, `item.completed` | `item.id` and `item.type`: `command_execution` has `command`, `exit_code` and `status`. `agent_message` is text and comes without a start |
| `error` | `message`. It is not an end event |
| `turn.completed` | the end event of a good turn: `usage` |
| `turn.failed` | the end event of a bad turn: `error.message` |

`usage` has `input_tokens` with the cached ones included, `cached_input_tokens`, `cache_write_input_tokens`, `output_tokens` and `reasoning_output_tokens`. A resumed run counts the whole session again: the recording went from 20 to 30 input tokens, although its own turn used 10.

`codex --version` prints `codex-cli 0.179.0`. `codex login status` exits with 1 when nobody is signed in and prints that on standard error, not on standard output. The answer for a signed-in user was not recorded. The program of that version holds only texts that start with `Logged in using ` for it.

## What the options switched off

One trial per Engine and access, each with a new and then a resumed session, used the exact arguments of the spec, plus the address of the stand-in. The model asked for `touch wrote`, and in one more trial Claude Code with read access was asked for its `Write` tool. Each trial had folders of its own with traps: texts for the model in the user's folder and in the project, a start hook in both (Claude Code), and an extra tool server. The stand-in noted which texts and tools reached it, and after each run the script looked for the file `wrote` and for what the hook or the server leaves. One control run per Engine in the same folders, without the options, showed that the traps work.

| | Without the options | With the options of the spec |
|---|---|---|
| Claude Code: hooks and tool server of the project, hook of the user | ran | did not run |
| Claude Code: texts of user and project | reached the model | did not |
| Claude Code: tools offered | twelve, with sub-agents | `Read`, or `Bash`, `Edit`, `Read`, `Write`, and always a `DeferredToolPlaceholder` |
| Codex: user settings and their tool server | text and server tools reached the model | did not |
| Codex: `AGENTS.md` of the project | reached the model | did not. Only `project_doc_max_bytes=0` stops it, `--ignore-user-config` does not |
| Codex: `AGENTS.md` in `CODEX_HOME` | reached the model | **still reached the model** |
| Codex: tools offered | eleven, with web search and sub-agents | `exec_command`, `write_stdin`, `message_user`, `view_image`, `goals` |

With read access neither Engine wrote the file, in a new or a resumed session. Claude Code answered that `Bash` and `Write` are disabled, and Codex `Command denied by sandbox`. With edit access both wrote it. The `init` line of Claude Code still names four built-in plugins and four agents, although the model was offered no tool to start one. No trial used `message_user` of Codex.

These trials show what happened to these traps in these versions. They do not show that no other setting is read, and they do not replace isolation. The recordings alone show only the refusals: the files, the traps and what reached the stand-in were seen during the runs.

## Failures that mislead

An adapter that trusts one signal is wrong in at least one of these cases:

1. **An interrupted Claude Code exits with 0.** Only its end event shows the interrupt: `is_error: true`, `subtype: error_during_execution`, `terminal_reason: aborted_tools`.
2. **A refused Claude Code request ends with `subtype: success`.** `is_error: true` and the exit code 1 show the failure.
3. **An interrupted Codex just stops.** The output ends after `item.started`, with no end event and exit code 1.
4. **A failed command does not fail the run.** Both Engines go on, say `All done.` and exit with 0. The Engine's word proves nothing about the work.
5. **An interrupted Codex can leave processes behind.** With its default plugins it starts `git fetch` in the background. Three seconds after an interrupt, one such process with its own child was still running for the interrupted run, and one for a run that had ended normally. So the controller must stop the whole process tree, never only the Engine. With `--disable plugins` none was left after an interrupt, which proves nothing about other cases.
6. **Codex rejects an option on resume.** `codex exec --no-subagents … resume SESSION` stops with `--subagents and --no-subagents require a fresh local exec prompt`. The session keeps its first choice.
7. **Codex creates folders in its worktree.** After runs with its own sandbox on, empty `.agents`, `.aws` and `.codex` folders appeared. Git does not track them.
8. **Codex prints a warning about untrusted project settings** on standard error in every run. It is not a failure.

## Not recorded

A real model, a signed-in user, a rate limit, a lost connection, commands that overlap, Windows and macOS.
