# Spec: `scripts/gate.sh`, one gate check with logging

`scripts/gate.sh` is a POSIX `sh` script that runs ONE named check of the gate, logs its full output, and prints one pass/fail line. The justfile's `lint` and `check` recipes call it once per check. It is run from the repo root:

```
sh scripts/gate.sh NAME
```

## Checks

`NAME` is one of the seven below. Each runs exactly this command, with every tool taken from `PATH`, in the current directory:

| NAME | command |
| --- | --- |
| `shellcheck` | `shellcheck --norc -s sh -P SCRIPTDIR -o check-set-e-suppressed,check-extra-masked-returns,deprecate-which FILES` |
| `shfmt` | `shfmt -ln posix -i 0 -d FILES` |
| `actionlint` | `actionlint -no-color WORKFLOWS` |
| `deny` | `cargo deny --locked check -D warnings` |
| `fmt` | `cargo fmt --all --check` |
| `clippy` | `cargo clippy --locked --workspace --all-targets -- -D warnings` |
| `nextest` | `cargo nextest run --locked --workspace` |

`FILES` is the list of tracked files under `scripts` and `.githooks` (as round 58 Q20 records), in the order `git ls-files` gives them. `WORKFLOWS` is the same for `.github/workflows`. Every list is read RAW, with `git ls-files -z -- PATHSPEC...`: each NUL-terminated path becomes one argument exactly as stored, so a path with non-ASCII characters (`café.sh`), a space, a tab, a double quote or a backslash is passed unchanged. Git's default quoting of such names (`"caf\303\251.sh"`) must never reach a tool. Paths contain no newline. [No inherited `GIT_*` variable](audit.spec.md#git-settings) except `GIT_INDEX_FILE` may change a list: `GIT_LITERAL_PATHSPECS=1` once emptied `TESTS`, and the check passed. The raw list may be kept in `target/gate/NAME.files` (and `target/gate/NAME-tests.files` for the test part). If `git ls-files` exits non-zero, or prints no file, the check fails without running the tool, and the log says why (`git ls-files failed`, or `no shell files` / `no workflow files`).

## Test files (round 59 Q10)

The `shellcheck` and `shfmt` checks also lint the test scripts, in a second part that runs after the first (whether the first passed or not). `TESTS` is the list of tracked files matching `git ls-files -z -- 'tests/shell/*.sh' 'tests/proof/*.sh'` (tracked `.sh` files under those two folders; `.spec.md` files and other paths are not included), read raw like `FILES`, in that order. The commands:

| NAME | test-file command |
| --- | --- |
| `shellcheck` | `shellcheck --norc -s sh -P SCRIPTDIR -o check-set-e-suppressed,check-extra-masked-returns,deprecate-which -f gcc TESTS` |
| `shfmt` | `shfmt -ln posix -i 0 -l TESTS` |

Its full stdout and stderr go to `target/gate/NAME-tests.log` (overwritten on each run, also when there is nothing to lint), and to nowhere else: the gate never prints any of its content, because only Testers read it (the implementer never sees test source). `N` is the number of non-empty lines in that log (one per finding: `-f gcc` prints one line per ShellCheck finding, `-l` one line per file shfmt would change). The test part fails when the command exits non-zero or `N` is above 0. If `git ls-files` for `TESTS` exits non-zero, the test part fails without running the tool and the log says `git ls-files failed`. If `TESTS` is empty, the tool is not run and the test part passes.

Count a final non-empty record even without a terminating LF. Test with a formatter that exits 0 on test files. One finding with LF and the same finding without LF must each fail with count 1. Empty output must pass.

`-P SCRIPTDIR` makes ShellCheck look for a sourced file next to the script that sources it (`setup.sh` sources `pins.sh` from its own folder), so it follows the source instead of reporting SC1091. `--norc` stops ShellCheck from reading any `.shellcheckrc` (in the project, its parent folders or the user's home) and EditorConfig; passing shfmt's parser and printer flags explicitly (`-ln posix -i 0`) stops shfmt from reading any `.editorconfig`. So a planted rc or EditorConfig file can never change the gate's result.

## Output

- The log is `target/gate/NAME.log` (the directory is created if missing). It is overwritten on each run and holds the command's full stdout and stderr.
- On success (every part passed): print exactly `pass NAME` to stdout, nothing to stderr, exit 0.
- When the main command fails (any non-zero exit status): print nothing to stdout; print `FAIL NAME: last 40 lines of target/gate/NAME.log` to stderr, then the last 40 lines of the log; exit 1.
- When the test part fails: print nothing to stdout; print exactly `FAIL NAME: tests lint: N findings (for the Tester)` to stderr (after the main command's failure lines, if it failed too); exit 1.
- Not exactly one argument (none, or more than one): print `gate: expected one check name` to stderr, nothing to stdout, write no log, exit 2.
- One argument that is empty or not one of the seven names: print `gate: unknown check 'NAME'` to stderr (`NAME` as given), nothing to stdout, write no log, exit 2.

The script follows the shell rules of `pins.sh` (`set -eu`, `LC_ALL=C`, `printf`, no `local`, no `eval`) and never hides a command's exit status inside a pipeline or `$(...)`.

## Test conventions

- The runner is `tests/shell/gate_test.sh`, run as `sh tests/shell/gate_test.sh` from the repo root. It runs the real script as `sh "$repo/scripts/gate.sh" NAME` (with `$repo` found from the runner's own location, `tests/shell/../..`), with the current directory set to a fresh temp project per case (`git init`, files added with `git add` so `git ls-files` sees them). Tests never open, copy or edit anything under `scripts/`.
- Before the first fixture Git command, remove the caller’s `GIT_*` settings in any letter case, including `GIT_DIR` and `GIT_INDEX_FILE`. Stop before using Git if isolation fails. Keep unrelated settings and the existing fixture-specific environment. This boundary belongs to the runner, not the [suite](shell-tests.spec.md#run). After setup a case can still choose its own index for the hook check below. See [ADR-0004](../../docs/adr/0004-gate-fixture-startup.md).
- Required named case: `fixture_starts_without_caller_git_settings`. Observe the public runner’s first fixture initialization with an inert Git recorder and no real Git on the child’s search path. Compare complete presence records for a clean caller, each of the two settings alone and both together, including empty values, a mixed-case Git setting and an unrelated control. Use only harmless non-path markers. Prove the recorder sees supplied markers directly and is reached by the runner. Stop the probe before a case body runs. A forced stop, missing record or recursive test entry never proves isolation.
- Most cases put fake `shellcheck`, `shfmt`, `actionlint` and `cargo` first on `PATH`; fakes record their exact arguments and can print chosen output and exit with a chosen status. They check: each NAME's exact command line; `FILES` (order, only files under `scripts` and `.githooks`, tracked files elsewhere such as `tests/x.sh` excluded, a path with a space kept whole, untracked files ignored); the pass and FAIL output and exit statuses; the log content and its overwrite; the tail being exactly the last 40 lines of a longer log; raw paths (required case `special_file_names_reach_the_tools_unquoted`: tracked `scripts/café.sh`, `.github/workflows/café.yml` and `tests/shell/café_test.sh` reach the fakes exactly as named, with no quotes or octal escapes; where the file system allows, also a name with a tab and one with a double quote, otherwise that part is skipped per the convention); unknown, empty and missing names and extra arguments; `git ls-files` failing and an empty file list; `WORKFLOWS` (only tracked files under `.github/workflows`) and `no workflow files`; the test part: `TESTS` (only tracked `.sh` files under `tests/shell` and `tests/proof`), its exact commands, the count line, that it runs after a failing main command and both failure lines appear in order, that it passes and runs no tool when `TESTS` is empty, and that NOTHING from the test log reaches stdout or stderr (a fake prints a marker string into the test part's output; the marker never appears in the gate's stdout or stderr, only in `target/gate/NAME-tests.log`).
- Required named case: `git_variables_do_not_change_the_file_lists` (`GIT_LITERAL_PATHSPECS`, `GIT_NOGLOB_PATHSPECS` and `GIT_DIR`; `GIT_INDEX_FILE` still names the index to list).
- Real-tool cases run the REAL `shellcheck`, `shfmt` and `actionlint` found on `PATH` (no fakes), so they prove the flags really work. When a case's tool is not on `PATH`, each such case prints `skip NAME: <tool> not on PATH` (CI installs all three, so CI never skips them). Required real-tool cases:
  - `shellcheck_ignores_a_planted_rc_file`: a tracked fixture script triggers one specific ShellCheck code; a planted `.shellcheckrc` in the project disables that code. A control run of `shellcheck` WITHOUT `--norc` (same other flags) shows the rc would silence it; the gate's `shellcheck` check still fails, and its log names that code. It may also plant an `.editorconfig`, with a control showing that file changes the result.
  - `shfmt_result_is_unchanged_by_a_planted_editorconfig`: a tracked fixture script that the gate's flags accept as formatted. A control run of `shfmt -d` WITHOUT the gate's flags shows that a planted `.editorconfig` in the project, and separately one in the user-level fallback location (`$HOME`, with `HOME` pointed at a temp dir that is a parent of the project), each change the formatting; the gate's `shfmt` check passes, with identical log content and exit status, with and without them.
  - `shellcheck_check_fails_naming_the_check_on_a_planted_error`: a tracked script with a real ShellCheck error makes the `shellcheck` check fail with its `FAIL shellcheck:` line.
  - `actionlint_check_fails_naming_the_check_on_a_planted_workflow_error`: a tracked workflow under `.github/workflows/` with a real actionlint error (e.g. an unknown key or a bad expression) makes the `actionlint` check fail with its `FAIL actionlint:` line, and the log names the problem; a valid workflow passes.
  - `tests_lint_counts_real_findings_without_showing_them`: a tracked `tests/shell/x_test.sh` with exactly one real ShellCheck finding (and a marker string in its source) makes the `shellcheck` check print `FAIL shellcheck: tests lint: 1 findings (for the Tester)`, the marker never reaches stdout or stderr, and a clean tracked script under `scripts/` does not make the main part fail.
  - `real_shellcheck_lints_a_test_file_with_a_non_ascii_name`: a clean tracked `tests/shell/café_test.sh` (and a clean `scripts/café.sh`) makes the real `shellcheck` check pass, so the name was not mangled into a file ShellCheck cannot open.
  - `shfmt_check_fails_naming_the_check_on_a_planted_formatting_difference`: a tracked, badly formatted script makes the `shfmt` check fail with its `FAIL shfmt:` line, and the log holds the diff.
- Every fake command the tests generate starts with the line `#!/bin/sh` and is made executable. On Windows, Git Bash treats a file as executable only when it starts with `#!` (or ends in `.exe`), so a fake without that line is silently skipped and the REAL `cargo.exe` or `git.exe` further down `PATH` runs instead. The "no `#!` line" rule below is about the test runner file itself, not the files it generates.
- Lint: before handing over, the Tester runs the test-file commands above on the test runner and fixes every finding (round 59 Q10).
- Output and shell rules are those of `tests/shell/pins.spec.md`'s test conventions: one `ok NAME` / `FAIL NAME: ...` / `skip NAME: reason` line per case, a summary line, exit 0 only if nothing failed; `set -eu`, `LC_ALL=C`, `printf` not `echo`, no `local`, no `eval`, `mktemp -d` + `trap` cleanup, no masked statuses, no comments, no `#!` line.
