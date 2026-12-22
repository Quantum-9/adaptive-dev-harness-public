# Spec: Engine adapters

An [Adapter](../../GLOSSARY.md) drives one Engine for the [Controller](../../GLOSSARY.md). Decision: [ADR-0020](../../docs/adr/0020-engine-adapters.md). The fake Engine, Claude Code and Codex must pass the same contract tests. Real output, exit codes and known traps stand in [What Claude Code and Codex really print](../../docs/adapters/engine-output.md).

An adapter starts no process, opens no file and reads no login. The controller does the starting, keeps the limits and stops the process tree. The interface fits an Engine that takes one prompt on standard input, prints one JSON object per line and can continue a session. It promises nothing about other Engines or ACP: they may need a bridge or a change here.

## The seven operations

| Operation | Interface |
|---|---|
| Run | `Adapter::run(&Task)` gives a `Launch`: program, arguments, variables to set, standard input and how to ask for a stop |
| Resume | `Adapter::resume(&Task, session)` gives a `Launch` that continues an earlier session |
| Stream events | `Transcript::push(bytes)` gives the events in the output so far |
| Result and usage | `Transcript::finish(exit code, whole)` gives a `Report` |
| Stop | `Launch::stop`: interrupt the program, or create a marker file. `Transcript::stop` records that the controller asked for it |
| Inventory | `Adapter::probe()` names the program and the two calls of it that print the version and the login state, and `Adapter::inventory(...)` reads their answers |
| Provision | `Task` carries the role's instructions and access, and `run` and `resume` pass both to the Engine. This is not the provisioning of machines or accounts that M0 leaves out |

`adapter::by_name` returns the adapter of `claude-code` or `codex` and rejects every other name, `fake` too. Tests build `Fake { program, marker }` themselves. The controller knows only the trait.

The interface:

```rust
pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

pub enum Access { Read, Edit }
pub struct Task<'a> { pub prompt: &'a str, pub model: &'a str, pub instructions: &'a str, pub access: Access }
pub enum Stop { Interrupt, Marker(PathBuf) }
pub struct Launch {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub set: Vec<(&'static str, &'static str)>,   // variables to add
    pub stdin: String,
    pub stop: Stop,
}

pub struct Probe { pub program: PathBuf, pub version: &'static [&'static str], pub login: &'static [&'static str] }   // arguments only
pub struct Answer<'a> { pub exit: Option<i32>, pub stdout: &'a str, pub stderr: &'a str }
pub struct Inventory { pub pinned: bool, pub signed_in: bool }

pub trait Adapter: Sync {
    fn run(&self, task: &Task) -> Result<Launch>;
    fn resume(&self, task: &Task, session: &str) -> Result<Launch>;
    fn read(&self, line: &serde_json::Value, state: &mut State) -> Result<()>;   // one line of output
    fn probe(&self) -> Probe;
    fn inventory(&self, version: Answer, login: Answer) -> Inventory;
}
pub fn by_name(name: &str) -> Result<&'static dyn Adapter>;
pub struct Claude;
pub struct Codex;
pub struct Fake { pub program: PathBuf, pub marker: PathBuf }

pub enum Event { Session(String), CommandStarted(String), CommandFinished(String), Activity }
pub struct Usage { pub input: u64, pub cache_read: u64, pub cache_written: u64, pub output: u64, pub whole_session: bool }
pub enum Ending { Finished, Failed(String), Stopped, Incomplete }
pub struct Report { pub ending: Ending, pub session: Option<String>, pub usage: Option<Usage> }

impl State {   // what an adapter reports while it reads
    pub fn session(&mut self, id: &str) -> Result<()>;
    pub fn turn(&mut self);                              // a new turn: cancels an earlier end event
    pub fn start(&mut self, id: &str) -> Result<()>;     // a command started
    pub fn has_started(&self, id: &str) -> bool;         // now or earlier in this run
    pub fn finish(&mut self, id: &str) -> Result<()>;    // that command ended
    pub fn end(&mut self, error: Option<&str>, usage: Option<Usage>);
}
impl Transcript<'_> {   // shared by every adapter
    // copies the name of the session to resume
    pub fn new<'a>(adapter: &'a dyn Adapter, resumed: Option<&str>) -> Transcript<'a>;
    pub fn push(&mut self, bytes: &[u8]) -> Result<Vec<Event>>;
    pub fn stop(&mut self);                              // the controller asks for a stop, for any reason
    // exit: None when a signal ended the program. whole: standard output was read to its end without an error.
    pub fn finish(self, exit: Option<i32>, whole: bool) -> Report;
}
```

All plain data types derive `Debug`, `Clone` and `PartialEq`.

## Launch

- The prompt is the whole standard input and stands in no argument.
- The role's instructions are one argument value and cannot start another option, whatever they hold.
- `Access::Edit` lets the Engine change files and run commands in its worktree. With `Access::Read`, Claude Code is offered only its reading tool, and Codex runs with its read-only sandbox. In [the trials](../../docs/adapters/engine-output.md#what-the-options-switched-off) neither then wrote a file. The controller still has to enforce it.
- These options are tool and approval controls, not isolation. Files, processes and the network are limited only by the isolation that the controller puts around the Engine.
- A model or session name holds only ASCII letters, digits and `._:/@-` and starts with a letter or digit. `run` and `resume` reject any other name, a prompt or role text that is empty or only white space, and a role text that holds a NUL. White space means the Unicode property `White_Space` in this whole spec, except in JSON.
- Approval prompts are off: what the settings do not allow is refused. The controller closes standard input after the prompt and sends nothing more.
- The options are there to switch off user and project settings, project instruction files, added plugins, extra tool servers, automatic updates, web search and sub-agents. The trials tested some of these with planted traps, and only for the pinned versions. Claude Code still names built-in plugins and agents in its `init` line, and Codex always reads `AGENTS.md` in its own folder `CODEX_HOME`. See [What the controller must do](#what-the-controller-must-do).

### Options

The arguments are exactly these, in this order, for the pinned versions. Claude Code, program `claude`:

| Arguments | Why |
|---|---|
| `--print` `--output-format=stream-json` `--verbose` | JSON lines |
| `--safe-mode` `--strict-mcp-config` `--disable-slash-commands` | no user or project settings and instructions |
| `--permission-mode=dontAsk` `--permission-prompts=none` | no approval prompt |
| `--tools=TOOLS` `--allowed-tools=TOOLS` | TOOLS is `Read` for `Access::Read` and `Bash,Edit,Read,Write` for `Access::Edit`, so no web search and no sub-agents |
| `--model=MODEL` | |
| `--append-system-prompt=ROLE` | the role's text as it stands |
| `--resume=SESSION` | only when it resumes |

It sets the variables `DISABLE_AUTOUPDATER=1` and `CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC=1`, in this order. Codex, program `codex`, sets none:

| Arguments | Why |
|---|---|
| `exec` `--json` `--color=never` | JSON lines |
| `--strict-config` | an unknown setting is an error |
| `--ignore-user-config` `--ignore-rules` `--disable=plugins` `--disable=apps` | no user or project settings |
| `--config=approval_policy="never"` | no approval prompt |
| `--config=web_search="disabled"` | |
| `--config=project_doc_max_bytes=0` | no instructions of the project |
| `--config=developer_instructions=TOML` | the role's text as a TOML string |
| `--model=MODEL` | |
| `--sandbox=SANDBOX` | `read-only` for `Access::Read`, `workspace-write` for `Access::Edit` |
| `--no-subagents`, or `resume` `SESSION` when it resumes | Codex refuses the first in a resumed session |
| `-` | the prompt comes from standard input |

The TOML string stands in double quotes. In it `"` and `\` get a backslash. Line feed, carriage return, tab, backspace and form feed become `\n`, `\r`, `\t`, `\b` and `\f`, and every other control character up to U+001F, and U+007F, becomes `\u` with four lower-case hexadecimal digits. Every other character stands as it is.

Both Engines ask for a stop with `Stop::Interrupt`.

## Events

`Transcript` splits the output into lines, however the bytes arrive: the same bytes give the same report, whatever the split. A line is what stands before a line feed, and only then is it checked. So bytes after the last line feed are never decoded, whatever they hold: they count for the byte limit below and keep the run from being `Finished`, and nothing else. Each line holds one JSON object in UTF-8. JSON allows white space around it, so a carriage return before the line feed is fine. JSON means what `serde_json` accepts by default: of a repeated key the last one counts, and 128 nested levels, half of a surrogate pair or a number too large for a 64-bit float are errors.

Every line gives one `Activity`, and after it, in the order of the line:

- `Session(id)` when the Engine first names its session. A different name later is an error. So is a session other than the one to resume. In Claude Code output, any line with a text `session_id` names it, also one before `init`. An empty one is an error, and one that is not a text counts as missing.
- `CommandStarted(id)` and `CommandFinished(id)` around each tool call. Several may be open at once, and a new turn leaves them open. Starting an ID that `CommandStarted` named before in this run is an error, and so is ending one that is not open.

An unknown kind of event is only `Activity`, and so is an object without a `type` or with one that is not a text, such as `{}`. Text of the model or of a command never counts as an event, also when it looks like one. Claude Code's `task_started` and `task_notification` open and close nothing, although they name a tool call.

These are errors: a line that is not a JSON object, also one that is empty or only white space; invalid UTF-8; more than 16,777,216 bytes without a line feed, where a carriage return counts too, found as soon as the bytes are there and without waiting for the end of the line; a known event without a field it needs; and Claude Code's `init` naming another version than the pinned one. `push` then returns the error instead of events. The bad line changes nothing in the report, also when an earlier part of it is valid. The lines before it in the same call still count for the report, but their events are not returned. Nothing after the bad line is read, and every later `push` fails too.

These events need these fields. A field is a text that is not empty unless the table says otherwise:

| Engine | Event | Fields |
|---|---|---|
| Claude Code | `system` with `subtype: init` | `session_id`, `claude_code_version` |
| Claude Code | `assistant` | `message.content` as a list, and in a `tool_use` block `id` |
| Claude Code | `user` | `message.content` as a list or a text, and in a `tool_result` block `tool_use_id` |
| Claude Code | `result` | `is_error` as `true` or `false`, `subtype` |
| Codex | `thread.started` | `thread_id` |
| Codex | `item.started`, `item.completed` | `item.id`, `item.type` |
| Codex | `turn.failed` | `error.message`, which may be empty |

A block in `message.content` that is not an object, or has another type or none, is ignored. So is `claude_code_version` outside `init`.

A Claude Code `init`, a Codex `turn.started` and the `session` line of the fake Engine begin a turn. The end events are `result`, `turn.completed`, `turn.failed` and the fake Engine's `done`. A `result` is clean only when `is_error` is false and `subtype` is `success`, and every other valid `result` reports an error. A clean end event before the first turn of the run is only activity. One that reports an error always counts, because an Engine can fail before its first turn.

In Codex output, an item of the type `todo_list`, `reasoning`, `agent_message` or `error` opens no command, because a plan stays open for the whole turn. Its start is only activity and does not use up the ID. An item of any other type opens a command when it starts. A completion looks only at the ID, whatever type it names:

| The ID | `item.completed` |
|---|---|
| names an open command | closes it |
| named a command that is closed already | an error |
| never named a command in this run | only activity |

## Report

The first of these to happen is the cause of the run, and nothing later changes it:

1. an end event that reports an error,
2. output that `push` could not read,
3. a call of `Transcript::stop`.

A run can have several turns. As long as the cause is not an end event that reports an error, a new turn or a new command cancels the end event before it, with its usage, and another end event replaces it. An end event that is the cause is never cancelled or replaced.

The ending is the first line of this table that fits:

| Ending | When |
|---|---|
| `Failed(reason)` | the cause is an end event that reports an error |
| `Incomplete` | the cause is output that could not be read |
| `Stopped` | the cause is a stop, whatever the Engine printed after it and however it exited |
| `Failed("ended by a signal")` | there is no exit code |
| `Failed("exit code N")` | the exit code N is not 0, with or without an end event |
| `Finished` | the last end event is clean and not cancelled, the session was named, no command is open, the last line ended with a line feed and `whole` is true |
| `Incomplete` | everything else |

`Finished` never means that the task succeeded. Only the Judge decides that.

The reason of an end event is the first 500 Unicode characters (code points) of a text, for every Engine. For Claude Code it is the first of `result`, `terminal_reason` and `subtype` that is a text, is not empty and is not `success`. For Codex it is `error.message` and for the fake Engine `error`, as they stand, also when they hold JSON. When there is no such text or it is empty, the reason is `the Engine reported an error`.

`session` is the session that the Engine named, never the one that it was asked to resume.

`Usage` counts tokens: input without the cached part, input read from the cache, input written to it, and output. The fields come from `usage` of the end event:

| | `input` | `cache_read` | `cache_written` | `output` | `whole_session` |
|---|---|---|---|---|---|
| Claude Code | `input_tokens` | `cache_read_input_tokens` | `cache_creation_input_tokens` | `output_tokens` | false: it counts this run |
| Codex | `input_tokens` less `cached_input_tokens` | `cached_input_tokens` | `cache_write_input_tokens` | `output_tokens` | true: it counts the whole session with its earlier runs |
| Fake Engine | `input` | `cache_read` | `cache_written` | `output` | false |

Each field is a JSON integer from 0 to 2^64 - 1. When one is missing or is anything else, or when Codex counts more cached than input tokens, the usage is absent, never zero. Four zeros are a real count. The report has the usage of one end event:

| Cause | Whose usage |
|---|---|
| an end event that reports an error | that event, whatever comes later |
| a stop, or no cause | the last end event, clean or not, also after the stop. None when a later turn or command cancelled it |
| output that could not be read | the same, as it stood before the bad line |

## Inventory

`Probe` names the program, the same as in `Launch`, and the arguments of two calls. The controller runs both with the same program file and the same environment as the Engine.

| Engine | Program | Version arguments | Its answer | Login arguments |
|---|---|---|---|---|
| Claude Code | `claude` | `--version` | `2.1.347 (Claude Code)` | `auth status` |
| Codex | `codex` | `--version` | `codex-cli 0.179.0` | `login status` |
| Fake Engine | `Fake::program` | `--version` | `fake-engine 0.0.0` | `--login` |

- `pinned` is true only when the version command exits with 0 and its standard output is exactly the answer above as its only line, with or without a line end (LF or CRLF). Its standard error does not count.
- `signed_in` is true only when the login command exits with 0 and says so. Claude Code: standard output is one JSON object whose `loggedIn` is `true`. Codex: a line on either stream starts with `Logged in using ` and has more than white space after it. Fake Engine: standard output is `signed in` as its only line, with the line ends of the version answer. Anything else, such as broken JSON, means not signed in.
- Nothing else of the answers is kept, because they can name an account.
- A version answer shows only what a program says about itself. The controller checks the identity of the program file before it starts anything, as round 58 of the [grill notes](../../docs/grill/grill-notes.md) asks.

## The fake Engine

`fake-engine` is a small program for tests. It obeys the lines of its prompt, so contract and supervisor tests need no provider. It first names its session: the one to resume, or `fake-session`.

It reads its whole standard input first. When that is not UTF-8, it stops with exit 2 and prints nothing on standard output. Then it obeys line by line. LF or CRLF ends a line, and the last line needs no end. A carriage return elsewhere belongs to the line. The first space ends the word, and the argument is the rest of the line. Without a space, or with nothing after it, the argument is empty. It does not check the order of commands:

| Line | Effect |
|---|---|
| `start ID`, `end ID` | a command starts or ends. ID is not empty |
| `say TEXT` | text of the model, which may be empty |
| `raw TEXT` | prints the text as it is, which may be empty, and a line feed |
| `fail TEXT` | an end event with that error, which may be empty, then exit 1 |
| `exit CODE` | exits at once, without an end event. CODE is 0 to 255 |
| `wait` | waits until the marker file exists, then exits with 0 and without an end event. When it exists already, that is at once |
| `hang` | never ends and ignores the marker |
| `child MILLISECONDS` | starts `fake-engine --sleep=MILLISECONDS`, which keeps standard output and standard error open for so long and prints nothing. The next line follows at once, and nothing waits for the child or ends it. MILLISECONDS is 0 to 2^64 - 1 |

Numbers are decimal digits only, and leading zeros are fine. `wait` and `hang` need an empty argument. After the last line, also when there is none, it prints a clean end event and exits with 0. Any other line, also an empty one or an argument that does not fit, stops it with exit 2, a message on standard error and no end event. What it printed before stays.

Its arguments are those of `Fake` below. `--marker` is needed, the others may be missing, and of a repeated one the last counts. It ignores role, model and access. An unknown argument, one without `=` or with nothing after it (`--marker=`), or a missing `--marker` stops it like a wrong line, before it prints anything. `--version`, `--login` and `--sleep=MILLISECONDS` work only as the one argument.

It prints one JSON object per line and flushes each:

```
{"type":"session","id":ID}
{"type":"start","id":ID}
{"type":"end","id":ID}
{"type":"say","text":TEXT}
{"type":"done","usage":{"input":1,"cache_read":0,"cache_written":0,"output":1}}
{"type":"done","usage":{"input":1,"cache_read":0,"cache_written":0,"output":1},"error":TEXT}
```

The order of the keys does not count. For the adapter `id` is a text that is not empty, and `error`, when present, is a text.

`Fake` starts `program` with exactly `--marker=PATH --role=ROLE --model=MODEL --access=read` or `--access=edit`, and `--resume=SESSION` for a resumed run. It sets no variables. `Launch::stop` is `Stop::Marker` with the same path. `run` and `resume` reject a marker path that is empty or not UTF-8.

## Recordings

[What Claude Code and Codex really print](../../docs/adapters/engine-output.md#recordings) lists the recordings with their exit codes. The contract tests replay each one with its exit code and `whole` true. For the resumed ones they give `Transcript::new` the session of the run before (`*-finished`, `*-read`), and one more case gives another session, which is an error. Without a stop, the two interrupted ones give `Failed("aborted_tools")` for Claude Code and `Failed("exit code 1")` for Codex. When the test pushes one line at a time and calls `Transcript::stop` as soon as `push` has returned `CommandStarted`, both give `Stopped`.

## What the controller must do

- Start only a pinned and signed-in Engine, after its durable authorization, and never start a second one for the same attempt.
- Build the Engine's environment itself, from nothing: only the variables it needs, those of `Launch::set`, and `HOME`, `CLAUDE_CONFIG_DIR` and `CODEX_HOME` folders of its own. In a new run they hold the login and nothing else. In a resumed run they also hold what the Engine itself stored there in the runs of that session. Never pass on the user's environment or folders. Start the program by the full path that the inventory checked.
- Enforce `Access::Read` itself, with a worktree that the isolation makes read-only.
- Record for each run the Engine, its pinned version, the arguments, the variables and the folders. Resume only a session from the report of a run that it recorded itself, and only when all of these are the same. The arguments are compared without those that only one of the two kinds of run has: `--resume=SESSION`, `resume SESSION` and `--no-subagents`. For Codex the first run must have had `--no-subagents`, because the session keeps that choice. Refuse anything else before it authorizes or starts a run.
- Write standard input, read standard output and standard error, watch for the end of the process and keep the limits at the same time. None of them may wait for another, because a full pipe can block the Engine.
- Write `Launch::stdin` whole and then close standard input. Know how that ended before calling `Transcript::finish`. When it fails, also in part, call `Transcript::stop` and stop the Engine, so the run cannot be `Finished`.
- Ask for a stop by calling `Transcript::stop` first and then doing `Launch::stop`. The first call starts the grace period, and a later one does not move its end.
- Kill all that is left of the process tree as soon as the Engine's own process has ended, whatever its exit code, and at the latest when the grace period after a stop is over. An Engine can end normally and leave a child behind that keeps the output open.
- Read standard output and standard error until they end, but no longer than one more grace period after that kill. Only standard output decides `whole`: it is false when reading that stream fails or is given up.
- Follow the command limit for each open ID, because commands can overlap. Any event resets the inactivity limit.
- Treat an error of `push` as a failed run and stop it.
- Keep its own cause of a stop, such as a deadline. `Stopped` says only that the run was stopped.

## Not covered

- A list of models and rate limits, which needs the providers and comes with routing in M2.
- Proof that a real provider, a signed-in user, Windows or macOS behave like the recordings. A real agent starts only after a trial of its own in a sandbox.
- Cost in money. Claude Code reports an estimate, Codex reports none.
