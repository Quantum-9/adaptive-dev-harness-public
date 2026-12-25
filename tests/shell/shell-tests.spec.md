# Spec: `scripts/shell-tests.sh`, the shell test runs and the skip check

`scripts/shell-tests.sh` is a POSIX `sh` script that runs the shell test runners and checks their logs for skips. The justfile's `shell-tests` and `no-skips` recipes call it, so their bodies stay one line (round 58 Q20). It is run from the repo root:

```
sh scripts/shell-tests.sh run
sh scripts/shell-tests.sh no-skips
```

## The runner list

The runners are exactly `pins`, `gate`, `setup`, `shell_tests`, in that order. The list is written once in the script and used by both modes (good-code G13, one home per fact). Runner `NAME` is the file `tests/shell/NAME_test.sh`; its log is `target/shell/NAME.out`.

## `run`

1. Create `target/shell` if it is missing.
2. For each runner, in order: run `sh tests/shell/NAME_test.sh` with its stdout and stderr written to its log (overwritten), then print the log's content to stdout. Every runner runs, even after an earlier one failed.
3. Each runner's environment is the caller's, except: `http_proxy`, `https_proxy`, `HTTP_PROXY`, `HTTPS_PROXY`, `ALL_PROXY` and `all_proxy` are set to `http://127.0.0.1:9`, and `NO_PROXY` and `no_proxy` are removed (unset, not set to empty). This is a best-effort guard against accidental network use, not a network block: a program that ignores proxy variables still reaches the network.
4. If every runner exited 0, exit 0. Otherwise, after all runners, print exactly one line to stderr, `shell-tests: failed: NAMES` (the failed runners' names in list order, separated by single spaces), and exit 1.

## `no-skips`

Checks every runner's log, in list order, and does not stop at the first problem:

- a log that is missing or cannot be read: print `shell-tests: cannot read target/shell/NAME.out` to stderr;
- a log with lines starting with `skip ` (at the very start of the line): print each such line to stderr as `target/shell/NAME.out: LINE`.

If any log was missing, unreadable or had a skip line, exit 1; otherwise exit 0 with the [pass line](#no-empty-pass). CI runs this mode on Linux and macOS only (Windows cannot produce an unreadable file).

## No empty pass

**Draft, design review by another model family pending.** Rule 1 of [ADR-0032](../../docs/adr/0032-recurring-findings-become-checks.md).

- Both modes count the lines of each log that start with `ok `. A log without one fails with `shell-tests: target/shell/NAME.out shows no passed case. Check that its runner calls its cases` on stderr, exit 1. In `run` this comes after all runners and before the line of failed runners. A runner that exits 0 without a case is not in that line.
- On success, `run` ends with `pass shell-tests: 4 runners, N cases`, and `no-skips` prints `pass no-skips: 4 logs, N cases` instead of nothing. N is the sum.
- Cases, on Linux, macOS and Windows: `runner_without_a_passed_case_fails` (an empty log, and a log with only a summary line, in both modes) and the control `pass_line_counts_runners_and_cases` (exact line, in both modes).
- Fix in the same change: `scripts/shell-tests.sh:17-30` and its last line. For the Tester: every fake runner and log that expects a pass needs an `ok ` line.
- Limit: `just shell-case NAME` runs one runner without this count. Its summary line shows the number.

## Usage errors

No argument, more than one, or one that is not `run` or `no-skips`: print `shell-tests: expected run or no-skips` to stderr, nothing to stdout, run nothing, exit 2.

The script follows the shell rules of `pins.sh` (`set -eu`, `LC_ALL=C`, `printf`, no `local`, no `eval`) and never hides a command's exit status inside a pipeline or `$(...)`.

## Test conventions

- The runner is `tests/shell/shell_tests_test.sh`, run as `sh tests/shell/shell_tests_test.sh` from the repo root. It runs the real script as `sh "$repo/scripts/shell-tests.sh" MODE` (with `$repo` found from the runner's own location, `tests/shell/../..`), with the current directory set to a fresh temp project per case holding FAKE runners `tests/shell/pins_test.sh`, `gate_test.sh`, `setup_test.sh` and `shell_tests_test.sh` (small scripts that print chosen output, record their environment and exit with a chosen status) and, for `no-skips`, chosen logs under `target/shell/`. It never runs the real test runners (no recursion) and never opens, copies or edits anything under `scripts/`.
- Required named case: `no_skips_fails_when_a_log_is_missing`: three clean logs and one missing; `no-skips` exits 1 and names the missing log.
- Cover at least: the run order and that every runner runs after a failure; the failure line and exit statuses; each log overwritten and printed; the proxy variables set and `NO_PROXY`/`no_proxy` removed (not empty) in each runner's environment, other variables kept; `no-skips` passing on clean logs, failing on a skip line in any one log (and printing it), not counting `skip` that is not at the start of a line, failing on an unreadable log (skip the case where permissions are not enforced, per the convention), reporting every problem in one run; usage errors.
- Lint: before handing over, the Tester runs the gate's ShellCheck and shfmt commands for test files (see `tests/shell/gate.spec.md`) on the test runner and fixes every finding (round 59 Q10).
- Output and shell rules are those of `tests/shell/pins.spec.md`'s test conventions: one `ok NAME` / `FAIL NAME: ...` / `skip NAME: reason` line per case, a summary line, exit 0 only if nothing failed; `set -eu`, `LC_ALL=C`, `printf` not `echo`, no `local`, no `eval`, `mktemp -d` + `trap` cleanup, no masked statuses, no comments, no `#!` line in the runner itself (generated fakes start with `#!/bin/sh`, see `tests/shell/setup.spec.md`).
