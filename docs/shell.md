# Shell enforcement

These are configured commands and review requirements, not evidence that a checkout has installed hooks, run a provider or passed CI. Verify both [workflow and server settings](../README.md#review-and-release-boundary) at the destination.

The Judge uses POSIX `sh` for bootstrap, hooks and checks. On Windows, put Git for Windows' `bin` directory on PATH. Adding its entire `usr/bin` directory can shadow Windows commands. CI launches each command from Bash and runs the scripts with `sh`.

## Running the Judge

Run `sh scripts/setup.sh` at the repository root with network access. Add the printed folder to PATH. Setup installs the tools it verifies and configures the hooks for this checkout. In CI, [ci-env.sh](../scripts/ci-env.sh) first selects fresh Cargo and rustup folders and adds the tools folder to the path for later steps.

| Entry point | What it checks | Where it runs / Why |
|---|---|---|
| `just lint` | ShellCheck, shfmt, actionlint, Rust formatting and Clippy | [pre-commit](../.githooks/pre-commit), on the working tree |
| [commit-msg](../.githooks/commit-msg) | A line starting with `Why: ` followed by a non-blank reason | Git supplies the message file directly to preserve the reason for each change ([ADR-0001](adr/0001-hand-built-judge.md)). `Red:` and `Audit:` are allowed alongside `Why:`. The ban covers attribution trailers ([ADR-0002](adr/0002-second-supervised-judge-session.md)). |
| `just check` | The lint checks, with cargo-deny before compilation and nextest after Clippy | [pre-push](../.githooks/pre-push) |
| `just ci` | The full gate, then `just shell-tests` and `just proofs` | [CI](../.github/workflows/ci.yml) on PRs and pushes to main |
| `just no-skips` | Reads the shell test logs and fails for skips or unreadable logs | Linux and macOS after CI. Windows cannot reproduce some permission and filename cases. |
| `just kani`, `just tla` | The [proofs and the model](../tests/shell/proof-tools.spec.md), each with a planted bug that it must catch | `just tla`: Linux, Windows and macOS. `just kani`: Linux and macOS. CI runs `just kani` on Linux. |
| `just deny` | The supply-chain check alone | Scheduled CI on main |

The [justfile](../justfile) defines the order. [gate.sh](../scripts/gate.sh) owns the commands and writes a log per check under `target/gate/`. A failed check names the log and shows its tail. Test-file lint reports only a count to the implementer. Only a Tester reads the detailed test-lint logs. [shell-tests.sh](../scripts/shell-tests.sh) keeps suite logs under `target/shell/` and runs every suite even after a failure.

## Automated checks

| Rule | Enforcement | Why |
|---|---|---|
| G3, G15 shell errors | ShellCheck runs with `--norc -s sh -P SCRIPTDIR`, plus `check-set-e-suppressed`, `check-extra-masked-returns` and `deprecate-which`. | Check sourced files beside their callers, detect hidden failures and prefer `command -v`. Ignore local rule overrides. |
| G7 formatting | shfmt runs with `-ln posix -i 0` and reports differences with `-d`, or filenames with `-l` for tests. | Explicit flags keep EditorConfig from changing the result. |
| G10, G15 test files | The Tester lints its own file before handoff. Both gate recipes check tracked scripts and hooks, then shell tests and proofs separately. | A test must meet the same standard without revealing its source to the implementer. |
| G12 workflow | actionlint checks tracked workflow files. Reviewers check that each run step and recipe body is a single call. | Shell logic belongs in files the gate can inspect. |
| G11 installation | [Setup](../scripts/setup.sh) verifies each asset before unpacking any download, then checks the installed tools by full path. See [pin updates](rust.md#updating-a-tool-pin). | Reject corrupt downloads and failing version commands. A later PATH change is outside this check. |
| G3, G15 no empty pass | Planned (M0), draft: every check names how much it examined, and zero fails. Clippy may use only the root's settings, and each ban must catch its planted violation ([gate spec](../tests/shell/gate.spec.md#no-empty-pass)). | A check that looked at nothing, or a ban that is switched off, must not look like a pass ([ADR-0032](adr/0032-recurring-findings-become-checks.md)). |
| G15 environment | Planned (M0), draft: the [preflight](../tests/shell/gate.spec.md#the-preflight) refuses variables, config files and overrides before any recipe starts Cargo. Setup refuses the same variables first. | Some of them turn a failing test into a pass. It runs in `sh`, because Cargo would build a Rust preflight under the same environment ([ADR-0032](adr/0032-recurring-findings-become-checks.md)). |
| G14 behaviour | The [gate](../tests/shell/gate.spec.md), [pins](../tests/shell/pins.spec.md), [setup](../tests/shell/setup.spec.md), [shell suites](../tests/shell/shell-tests.spec.md) and [proofs](../tests/proof/proofs.spec.md) have executable cases. | Isolated failures must identify the intended rejecting check. |

## What reviewers check

| Rule | Review / Why |
|---|---|
| G3 errors | Start with `set -eu`. Check each command whose exit status matters, including substitutions and earlier pipeline stages. Split the pipeline when necessary. Use `${VAR:-}` for optional variables. |
| G2, G3 parsing | Use `LC_ALL=C` when parsing. Read pin fields with `IFS=' ' read -r` and an empty fifth catch-all field. Read Git paths with `-z` and preserve quoting. Paths containing a newline are outside the file-list contract. |
| G3 closed sets | Name each tool, version rule and asset type in setup. Check by inspection that the final branch rejects unknown values. The fixed lists and pin validation keep those branches unreachable from inputs. |
| G7 portability | Use `printf` for data. Avoid `echo` for paths, `local` and `eval`. Quote expansions so spaces and backslashes survive. |
| G8, G15 exceptions | Apply [G8](good-code.md#g8-no-comments). Stop and ask before adding any ShellCheck directive. The [audit](../tests/shell/audit.spec.md) makes each request visible. Only owner review and merge approve it ([ADR-0002](adr/0002-second-supervised-judge-session.md)). It counts a `#` in quoted text too, so declare one that a test needs in a fixture ([ADR-0033](adr/0033-count-marks-without-reading-around-them.md)). |
| G10 red-first | Check the shell case failing against the stub before the fix. The red-first check can identify Rust tests only ([ADR-0002](adr/0002-second-supervised-judge-session.md)). |
| G9 temporary files | Use `mktemp -d` and an exit trap. Give setup an explicit template under the selected temp directory. Extract each archive in a separate folder. On Windows, resolve the system ZIP reader independently of the tar on PATH. |

## Checks from the second Judge session

| Rule | Enforcement | Why |
|---|---|---|
| G9, G15 protected paths | Configured in CI: [audit](../tests/shell/audit.spec.md) every changed CODEOWNERS path on all three runners. | A declaration points reviewers to the ADR behind the change ([ADR-0002](adr/0002-second-supervised-judge-session.md)). |
| Command limits | Configured: [Claude Code timeout pins](../tests/shell/claude-guard.spec.md) | Require a new owner-supervised proof that the foreground wait is capped even when user settings or the shell set larger values ([ADR-0002](adr/0002-second-supervised-judge-session.md)). An OS boundary contains agents, not hooks ([round 60, decision A](grill/grill-notes.md#round-60-second-judge-session-plan-decisions)). |

The [environment preflight](../tests/shell/gate.spec.md#the-preflight) is a shell script. It runs before every recipe that starts Cargo or ShellCheck and refuses inherited tool options such as `SHELLCHECK_OPTS`. It does not refuse the [variables of `just`](../tests/shell/gate.spec.md#variables-of-just), which can skip it: that is open and waits for the owner. The tool identity checks remain planned for M0.
