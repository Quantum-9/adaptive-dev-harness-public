# 32. Recurring findings become checks

Date: 2026-12-23
Status: Accepted. The owner approved it by delegation on 2026-12-23: an independent verification wrote the final set of rules, and the owner adopted it as written
Extends: ADR-0028 The Harness is the safety net

## Context

Reviews of the M0 work found the same kinds of mistake again and again: a check that passes because it looked at nothing, a process result read wrongly, a wait without a limit, a check file that nobody protected. A reviewer who finds the same thing for the third time spends the time that a new kind of mistake needs. [G15](../good-code.md#g15-zero-tolerance) already says that a check's bug is never a rule, but no document said when a finding must become a check. The owner's standing rule of 2026-12-23 says it: a kind of finding that occurs three or more times becomes a mechanical check where it can be linted, and at the end of each phase the kinds are ranked by count. The rules below are the first ones that follow from it.

## Decision

**These thirteen rules become checks.**

### The rules

The order is the order in which they land. Each [slice](#slices-of-rules-1-to-3) of a rule lands with the fixes for the code that breaks it. The rules cover the existing code too: no baseline and no "new lines only". The [limits on open work](../grill/grill-notes.md#m0-checks-and-platforms-owner-decisions-2026-12-22) (item 14) apply, so no new production code starts now.

| Order | Rule | What it stops | Test | Home |
|---|---|---|---|---|
| 1 | **1. No empty pass.** Every check prints how many inputs it examined. Zero fails unless its spec names that case. Planted faults run every time. A warning about Clippy's own settings fails the gate. The list of bans and its planted violations match both ways. | A check that is green because it looked at nothing, and a ban that a spelling mistake or a second settings file switched off | An empty list, a misspelt ban, a shadow `.clippy.toml` | [Gate](../../tests/shell/gate.spec.md#no-empty-pass), [audit](../../tests/shell/audit.spec.md#no-empty-pass), [red-first](../../tests/shell/red-first.spec.md#no-empty-pass), [mutants](../../tests/shell/mutants.spec.md#what-it-runs), [shell test](../../tests/shell/shell-tests.spec.md#no-empty-pass) and [proof](../../tests/proof/proofs.spec.md#the-proof-runner-testsproofrunsh) specs |
| 2 | **2. The preflight refuses.** It runs in `sh` before any Cargo command and refuses variables, Cargo config files, rustup overrides and personal nextest settings that can change a result. | A failing test that passes because of the environment, for example `PROPTEST_CASES=0` or `NEXTEST_RETRIES=1` | The seven recorded cases, one for each added name, and a clean control | [Gate spec](../../tests/shell/gate.spec.md#the-preflight), and the [setup spec](../../tests/shell/setup.spec.md#what-setup-does-in-this-order) |
| 3 | **3. Protected by default.** Every tracked file is protected or matches a short list of unprotected ones. | A new check file that nobody thought of protecting | An unlisted new file fails | Tests of `owners.rs`, [audit spec](../../tests/shell/audit.spec.md#protected-by-default) |
| 4 | **4. How a process ended.** One closed type: exited with a code, killed by a signal, stopped by us. Shipped code uses no `success()`, `code()` or raw number outside its constructor. Exit 1 is a rejection only with positive evidence (the text `Diff in `). Anything else is inconclusive and blocks. | A crash or a kill that counts as an ordinary answer | 0. 1 with a diff. 1 without. 101. A signal (Unix). Stopped by us (all systems) | `process.spec.md`, where it changes `ended()`, with a pointer from ADR-0029 |
| 5 | **13. Bad bytes. Needed in M0.** Every parser of outside input runs one shared corpus, and each input has a stated result, never a crash. The corpus: empty, NUL, invalid UTF-8, BOM, CRLF, no final newline, U+200E, half a surrogate pair, `-0`, an oversized line. | A crash or a silent misreading of unusual input | A parser that is missing from the list fails | A new corpus spec. It closes the open bug "not UTF-8" |
| 6 | **12. Hostile host. Needed in M0.** A second test run on the same machine has a temp folder behind a link and with a space and `é` in its name, an empty home, hostile Git settings of the user and a linked tool. | Tests that pass only on a tidy machine | A planted test that assumes a plain temp path fails | [ADR-0028](0028-the-harness-is-the-safety-net.md) |
| 7 | **5. Error and lint settings.** `map_err_ignore` and `unused_result_ok` are on. The lints of `harness-os` equal those of the workspace except `unsafe_code`. | Lost error causes, and a crate with weaker lints | One violation for each lint, and one lint missing in `harness-os` | [Fitness spec](../../tests/fitness/fitness.spec.md) |
| 8 | **6. Bounded waits.** `Receiver::recv`, `JoinHandle::join`, `Child::wait`, `wait_with_output`, `Command::output` and `Command::status` are banned. Each crate has one launch function. The Judge's drains both pipes, has a limit from a config file and ends the whole process tree. | A check that hangs for ever | A full pipe, a hang, and a grandchild that holds the pipe | A new runner spec |
| 9 | **7. One scratch type** is the only user of `remove_dir_all`. It creates its folder exclusively and reports both the original and the cleanup error. | A deleted folder of somebody else, and a cleanup error that hides the real one | An existing folder survives. A double failure shows both errors | The scratch ownership spec, widened to shipped code |
| 10 | **8. One clock.** `Instant::now`, `Instant::elapsed`, `SystemTime::now` and `SystemTime::elapsed` are banned. | Deadlines that no test can reach exactly | One violation for each banned call, and a change exactly at the deadline | This ADR |
| 11 | **9. One full command.** `just verify BASE` runs every check on a fresh copy of the commit. Pre-push calls it for the pushed commits. There is no post-commit hook. `just audit HEAD~1` is the quick report by hand. | A complete verdict that only CI can give | An undeclared finding blocks the push. A red-first commit inside the range does not | [Shell enforcement](../shell.md), [ADR-0028](0028-the-harness-is-the-safety-net.md) |
| 12 | **10. Name what was not linted.** Clippy's check prints `not judged on SYSTEM: FILE`. | Code for another system that counts as checked | A file for another system is named | [Gate spec](../../tests/shell/gate.spec.md) |
| 13 | **11. Docs resolve.** Relative links, anchors and required test names exist. `pending` names its track, and it fails once the test exists or the milestone closes. | Specs that promise tests nobody wrote | A dead link, a stale name, an expired `pending` | [Fitness spec](../../tests/fitness/fitness.spec.md) |

Rule 10 needs the per-system file list of the mutation testing change. The scanner behind that list needs the open scanner fixes first.

**Limits of single rules.** Rule 5 does not see `map_err(|_e| …)`, `drop(result)` or `let _x = …`. Reviewers check these three. Rule 12 cannot imitate the block of [ADR-0027](0027-user-namespaces-on-ubuntu.md).

### Slices of rules 1 to 3

They land in this order. The sizes are estimates of changed production lines. The specs say what each test plants.

| Slice | Purpose | Lines | Must land before it | Tests |
|---|---|---|---|---|
| 1 | Every package is seen, and none runs code during the build | 35 | nothing | `build_script_that_changes_clippy_settings_fails`, `build_script_with_another_name_fails`, `package_outside_the_workspace_fails`, `recipes_that_compile_stop_after_failed_packages` |
| 2 | The gate says how much it checked | 50 | nothing | `empty_list_of_test_scripts_fails`, `zero_inputs_fail_even_when_the_tool_exits_zero`, `missing_or_unreadable_count_fails`, `other_actionlint_settings_change_nothing` |
| 3 | Only the root's settings files count | 25 | 2 | `misspelt_ban_fails`, `settings_file_in_a_package_fails`, `rustfmt_settings_in_a_package_fail`, `missing_root_settings_fail` |
| 4 | No empty pass in the other checks. The "no commits" error is one change in `history.rs` for the audit and red-first, and another in `mutants.rs` | 45 | nothing | `range_without_commits_fails`, `personal_mutants_settings_do_not_empty_the_run`, `runner_without_a_passed_case_fails`, `a_proof_without_a_passed_case_fails` |
| 5 | Refuse variables. `preflight-env.sh` lands with the change of setup that uses it. `preflight.sh` and its recipe land too, but until slice 6 the script only runs `preflight-env.sh` and never prints `pass preflight` | 65 | 1 | the seven recorded cases, `preflight_ignores_names_that_only_contain_a_refused_one`, `setup_refuses_the_variables_of_the_preflight_before_rustup_runs`, `recipes_that_start_cargo_stop_after_a_failed_preflight`. Cases that expect `pass preflight` come with slice 6 |
| 6 | Refuse config files and overrides. `toolchain.sh` lands with the change of setup that uses it | 130 | 5 | `preflight_rejects_a_cargo_config`, `preflight_rejects_exceptions_for_cargo_deny`, `preflight_rejects_another_source_of_the_toolchain`, `setup_refuses_a_directory_override_before_a_compiler_runs` |
| 7 | Protected by default. The commit with the tests has a stub of `Owners::unlisted`, because red-first rejects a test that does not compile | 80 | nothing | `a_new_file_that_nobody_listed_is_named`, `a_listed_link_or_submodule_is_named`, `missing_list_is_the_only_problem` |
| 8 | Bans and their planted violations. It lands with the first ban, in rule 4 | 45 | 3 | `each_ban_catches_its_own_violation`, `ban_without_a_planted_violation_fails`, the four cases `ban_switched_off_by_…_fails` |

### Rule 2 is not written in Rust

[Round 58](../grill/grill-notes.md#round-58-environment-checks-and-size-accounting) asked for a Rust preflight. A Rust preflight would be compiled by Cargo under the very environment that it must refuse, so a bad variable could change the judge of that variable. A script that needs only `sh` and `awk` has no such step. Everything else in that round still stands.

### How an exception is written

1. Put `#[expect(LINT, reason = "BANNED::PATH: WHY")]` on the smallest function that needs it. The reason names the one banned path.
2. Add an `Audit:` line to the commit, as for [every suppression](../../tests/shell/audit.spec.md#declarations).
3. Add the exception to the list below.

All bans share the lint `clippy::disallowed_methods`, so one `expect` hides every banned call in its function. In a trial an exception for the clock also hid a banned delete. So a fitness test rejects an exception whose function uses a second banned path. That test lands with the first ban.

| Rule | Allowed exceptions |
|---|---|
| 6 | `linux.rs:58`, which waits for a process whose exit was already observed. Test helpers |
| 7 | `worktree_tests.rs:716`, where the deletion is what the test is about |
| 8 | The type `Clock` itself. `linux.rs:69`, in the child before it starts the program. One shared test helper |

Line numbers are those of commit `1cb92c0`.

## Considered options

Dropped:

| Idea | Reason |
|---|---|
| One global wrapper around `Command` | Cargo needs inherited variables. Zed and TiKV ban single methods instead, as rule 6 does. |
| A ban on `sleep` | The check of its history found only bounded polls and tests of real time. |
| A second lint pass for crash paths | It gave three harmless hits and needs a second configuration. |
| A lint on integer division | It flags routine arithmetic. [Rust enforcement](../rust.md#limits-and-dependency-checks) already rejects the broader lint for that reason. |
| A report of `warn(...)` attributes | They already fail, because the gate denies warnings. |
| "No assertion reached" in a test | It gave only false alarms. Mutation testing covers the real case. |
| A check of bare paths in documents | It mostly flags examples. |
| A post-commit hook | [ADR-0001](0001-hand-built-judge.md) fixes three hooks, and a hook can be skipped. Rule 9 needs only one command. |

Deferred, each with an end point:

| Idea | Reason | End point |
|---|---|---|
| Reject a bare `is_err()` in tests | Errors have no types yet, so a test cannot name the cause in a checkable way. Clippy's `assertions_on_result_states` finds many of them, but the `unwrap_err()` that it suggests does not check the reason either. | As soon as errors are typed, and **before stage0**. Until then every new negative test names the reason that it expects. |
| Replace the hand-written scanner with `proc-macro2` | It needs a dependency review ([G11](../good-code.md#g11-dependencies-are-design-changes)). | Look at it again if the hand-written scanner shows another hole after the open Judge fixes. |

## Consequences

- Specs that contradicted a rule change with it. The gate spec let an empty list of test scripts pass (rule 1). The fitness spec lets an empty lint table in `harness-os` pass (rule 5). CODEOWNERS did not name `tests/contract/` (rule 3). Setup ran rustup and Cargo after it had refused a single variable (rule 2).
- Every rule has its own spec, design review, blind red tests with planted violations, and review by another model family, as the [M0 decisions](../grill/grill-notes.md#m0-checks-and-platforms-owner-decisions-2026-12-22), item 14, say. Their limits on open work hold here too.
- Rule 3 makes test files and `Cargo.lock` protected paths, so a change to them needs a declaration that names an ADR.
- Rule 9 is slow. The audit of the controller branch alone took 572 seconds on Windows.
- A developer with a personal Cargo or nextest config file must move it away while the checks run.

## Sources

- Trials on Windows on 2026-12-23 with the pinned tools: an always-failing property test passed under `PROPTEST_CASES=0`, a flaky test passed under `NEXTEST_RETRIES=1`, a misspelt ban and a second Clippy settings file only gave a warning, and a `clippy.toml` in a crate's own folder switched off the root's bans without a word. An `allow`, an `expect` or a lint table in the code switched a ban off too, and `-F` rejected each of them. A build script gave Clippy other settings and passed. Points about Linux and macOS come from reading.
- [Zed](https://raw.githubusercontent.com/zed-industries/zed/main/clippy.toml) and [TiKV](https://raw.githubusercontent.com/tikv/tikv/master/clippy.toml) ban single methods. [uv](https://raw.githubusercontent.com/astral-sh/uv/main/clippy.toml) bans `remove_dir_all`. [Embark](https://github.com/EmbarkStudios/rust-ecosystem/blob/main/lints.toml) turns `map_err_ignore` on.
- [nextest variables](https://nexte.st/docs/configuration/env-vars/), [nextest user settings](https://nexte.st/docs/user-config/), [Cargo configuration](https://doc.rust-lang.org/cargo/reference/config.html) and [rustup overrides](https://rust-lang.github.io/rustup/overrides.html).
- Not confirmed: Firecracker's configuration, and how Google itself rolls out new Error Prone checks.
