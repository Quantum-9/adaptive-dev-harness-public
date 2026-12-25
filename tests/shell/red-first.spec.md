# Spec: `scripts/red-first.sh` and `scripts/bisect.sh`, red commits

[Good-code G10](../../docs/good-code.md#g10-tests-prove-behaviour) asks that a test commit come before the code it tests and fail at that commit. Round 56 B makes the tip of `main` after a merge the known-good point. A commit before it may hold a deliberately failing test, and `git bisect` needs to know which commits those are ([ADR-0002](../../docs/adr/0002-second-supervised-judge-session.md), item 2).

## The red-commit marker

A commit marks itself red with one line per test that it expects to fail:

```
Add the red case for an empty task name

Red: harness::cli empty_task_name_is_rejected
Red: harness::cli whitespace_task_name_is_rejected
Why: the CLI must reject a blank task before starting an Engine.
```

- A marker line starts with `Red: ` at the start of a line. Exactly two space-separated fields follow: a nextest binary ID and a test name, exactly as `cargo nextest list` prints them. Nothing else may follow.
- Any line that starts with `Red:` but breaks that form is malformed. Examples: `Red: smoke` (one field), `Red:  a b` (empty field), `Red: a b c` (three fields).
- A passing control is a new test expected to pass even against the stub. Declare each with `Why: control BINARY-ID TEST-NAME — REASON` in the introducing commit, with a non-blank reason for review. Keep the commit's own `Why:` too. A control cannot stand in for a regression. Reviewers decide whether the classification and observed failure make sense.
- A commit needs a substantive `Why:` beyond any control or availability declarations. The [commit-msg proof](../proof/proofs.spec.md#hookssh-round-58-q4b-no-lefthook) covers keyword-only messages.
- Round 54 step-1 plan change 10, clarified by round 60 D3, excludes attribution trailers such as `Co-Authored-By`. `Why:`, `Red:` and `Audit:` are allowed.

## `scripts/red-first.sh BASE`

Run at the repository root on Linux, Windows and macOS. Automate Rust only (round 60 D4). Reviewers check shell red-first evidence under [G10](../../docs/good-code.md#g10-tests-prove-behaviour).

### Identity and availability

Use the audit's [commit pairs](audit.spec.md#the-diff-it-reads) and [shared listing helper and target directory](audit.spec.md#shared-rust-test-listing). Build and list the merge base and **every** commit, including unmarked commits. On each runner compare both the compiled inventory and the runnable set at parent P and commit C. Identity is the exact pair of binary ID and test name.

- **Rename only.** Read `Audit: test-removed PATH — OLD-B OLD-T — rename to NEW-B NEW-T — REASON` from C. Build the one-to-one mapping from **compiled** inventories at the base and head of each change (P and C). Require OLD only at P and NEW only at C. Check the changed path and non-blank reason even when the audit emits no removal. Compose those mappings from the PR base to HEAD, including for earlier red markers. A runnable OLD also needs the [audit finding](audit.spec.md#removed-or-skipped-tests), which this same line declares. Never infer a rename from counts.
- **Availability only.** For an unchanged test filtered or ignored at P and runnable at C, declare `Why: availability BINARY-ID TEST-NAME — REASON` in C using the C identity. Verify both states, following any rename first. Require a runnable listing of the same logical test on this runner at the merge base or an earlier commit on the base branch. Follow validated renames backwards and record the witness SHA. A PR-only appearance, mere compilation or a declaration alone proves nothing. Without a witness the first runnable commit requires `Red:` even across a rename. A passing control cannot substitute for that evidence: it is valid only for a test that is newly runnable and not compiled at P, on at least one runner ([Platform applicability](#platform-applicability)). A failed history lookup fails the check.
- A pure rename with unchanged availability needs no new `Red:`. A filtered test renamed and made runnable together needs both declarations and the base witness to qualify for the same exemption. Reviewers verify that the test behaviour is unchanged and the stated reason explains the change. Reject ambiguous mappings, empty reasons and conflicting classifications. A changed test covering a new regression still needs its own marker.

### Platform applicability

For each marker, control or availability declaration, compare the compiled inventories at its introducing commit and HEAD on **each** of Linux, Windows and macOS (round 60 D9). Follow declared renames to the head identity. A runner that compiles the test at the introducing commit checks a rename or availability declaration in full: without the transition there, the declaration is invalid, also for a test that was runnable before. A runner that does not compile it reports `not compiled`.

- Present at both revisions means applicable. Require the results below on that runner. An ignored or filtered selection fails because it is compiled but cannot supply the required evidence.
- Absent at both means skip execution there and explicitly report `not compiled` with the OS, introducing SHA and original pair. Neither a build or listing failure nor a skipped test result qualifies.
- A control whose test was already compiled **and** runnable at P is `existing` on that runner ([ADR-0024](../../docs/adr/0024-controls-new-on-one-system.md)). It is no error there. The test must still pass at C and at HEAD. So a test that was runnable at P and is ignored or filtered at C is refused at C: it is `not runnable`. A test that was compiled at P but ignored or filtered there is not `existing`: the control is invalid.
- Present at only one revision fails there. A test must demonstrate both outcomes on the same runner.

CI combines all three reports for the same PR head, keyed by introducing SHA and original pair. Require one report per runner for each selection, at least one applicable runner per selection and success on **every** applicable runner. Missing evidence or three skips for even one marker fails the combined check. A control also needs at least one runner with `pass`, where its test is new. With only `existing` and `not compiled`, name the control and fail. A local result alone establishes only that runner's outcome. So a declaration for a test that no runner compiles, for example a misspelt one, fails the combined check like any other selection.

Each successful run writes one line of JSON to `target/red-first/report.json` and, when `GITHUB_OUTPUT` is set, appends `OS=JSON` there. Use `RUNNER_OS` (Linux, Windows or macOS, defaulting to the host) for OS. The report has exactly these fields, with full commit SHAs:

```json
{"head":"HEAD_SHA","os":"Windows","results":{"INTRO_SHA BINARY-ID TEST-NAME":"pass"}}
```

Each value is `pass`, `not compiled`, or for a control only `existing`. Run `sh scripts/red-first.sh --combine BASE` with the three JSON strings in `RED_LINUX`, `RED_WINDOWS` and `RED_MACOS`. Check each report against its expected OS, HEAD and the exact selections from Git messages in this range. Reject missing or extra entries, any other outcome and any selection with three skips. A failed job fails the combined check even if it left a report. Use the same success and violation exits as the local check.

### Results

1. Require exactly one red marker or reviewed control declaration in C for every newly runnable test left after those classifications. A later marker, a marker on a different test or deleting the new test later cannot cover it. Reject malformed, duplicate, conflicting or missing selections. A marker may also demonstrate a new regression in an existing test.
2. In that commit's clone run every applicable selected pair, even after the first failure. Use one exact filter per invocation, `cargo nextest run --locked --workspace --no-fail-fast --retries 0 -E 'binary_id(=B) & test(=T)' --tool-config-file judge:CONFIG --message-format libtest-json-plus --message-format-version 0.1 --color never --status-level pass --success-output never --failure-output never` with `NEXTEST_EXPERIMENTAL_LIBTEST_JSON=1`. Pass the filter as a single argument and reject unrepresentable names. CONFIG is the absolute path of `target/red-first/nextest.toml`. The check writes that file, and it only names `target/red-first/junit.xml` as the JUnit report of the default profile. The repository's own nextest configuration wins over it. Then no report appears at that path, and the run is not red. Delete an old report before each run. Never evaluate message text as shell code.
3. With [pinned nextest](../../.config/pins.txt), require a complete [JSON event stream](https://nexte.st/docs/machine-readable/libtest-json/) on stdout. A setup script prints to the same streams unless its configuration captures them, so other text may stand before, between and after the events. An event is the part of a line from the first `{"type":` to the end of the line. Replace invalid UTF-8 with U+FFFD. Ignore a line without an event. A setup script's own line with `{"type":` counts as an event and rejects the run. Check the suite's crate, binary and kind against the listed suite, the exact test name after the `$` separator and one terminal test result for the selected pair. Require matching suite totals. Missing, duplicate, unexpected, skipped or incomplete results fail. Keep stderr separate. Judge how the test ended by nextest's own status lines there, never by text from the test, the build or an assertion message. The last four options above keep the test's output off stderr, uncoloured, and make nextest print a line for a passing test too. A status line is optional spaces, an upper-case status such as `FAIL` or `TIMEOUT`, then ` [`, and it ends with a space and the selected pair, as in `        FAIL [   0.005s] (1/1) pkg::suite test_name`. Ignore every other line, such as those that a setup script prints or that report on one. When a setup script fails, nextest runs no test and exits 105, which rejects the run. Require at least one status line besides `SLOW`. A red test accepts only the statuses `FAIL` and `FAIL + LEAK`. A passing one accepts only `PASS` and `LEAK`. `SLOW` may accompany either. Reject every other status, such as `TIMEOUT`, `XFAIL` (could not start), `ABORT` (Windows), `ABORT SIG 35` and `SIGABRT` or `SIGSEGV` (Linux and macOS): the test did not finish normally. Reject a test result event with a `reason` too, which the pinned nextest adds to a timeout. See the [pinned status names](https://github.com/nextest-rs/nextest/blob/cargo-nextest-0.9.152/nextest-runner/src/reporter/displayer/imp.rs#L2587-L2637).
4. At introduction a red test requires [exit 100 (test run failed)](https://docs.rs/nextest-metadata/latest/nextest_metadata/enum.NextestExitCode.html) **and** its own `type: test`, `event: failed` result. Exit 101 is build failure, 4 means no tests ran, and any other status fails this red assertion. A control requires exit 0 and its own `event: ok`. When the exit status or a status line is wrong, the problem names the exit status that nextest returned. A nonzero exit alone proves nothing. The test program itself must also have ended with exit code 101, as libtest does after a failed test. A program that calls `process::exit(101)` itself looks the same. No output can tell the two apart, so a reviewer checks for that. Only the JUnit report shows the code: require exactly one `testcase` element with `name` TEST and `classname` B, and in it one `failure` element whose type is `test failure with exit code 101`, with or without ` (leaked handles)`. A program that could not start (70 from nextest's launcher on Linux and macOS) or that ended itself with another code, such as `process::exit(3)`, is not red. Neither is a run without that report, for example because the repository's own nextest configuration names another path.
5. Recheck every applicable selected pair at HEAD. Each must still be runnable, return exit 0 and report `ok`. Follow declared renames in commit order. Reject an unaccounted rename, removal or still failing selection.

Log per revision in `target/red-first/`, replacing old results. Report problems on stderr in commit and rule order with SHA, cause and affected pair. Exit 1 with `FAIL red-first: N problems` on any violation. Exit 2 for invalid arguments or Git/clone errors, naming the operation, such as `git failed: clone`, also when Git fails while the tests of a revision are being listed. Otherwise exit 0 with the [pass line](#no-empty-pass), including a range without additions or markers. Leave the real working tree, index, refs and config unchanged.

### No empty pass

**Draft, design review by another model family pending.** Rule 1 of [ADR-0032](../../docs/adr/0032-recurring-findings-become-checks.md).

What must be true: the check says how many commits and tests it judged, and a range without a commit never passes.

- The pass line is `pass red-first: N commits, T tests`. T counts the selections that passed here at both revisions. When K selections are not compiled on this runner, `, K not compiled here` follows, if K is above 0.
- `--combine` prints `pass red-first: N commits, T tests`, where T counts the selections that it checked.
- **No commit.** When the range from the merge base to HEAD is empty, also because BASE is ahead of HEAD, exit 2 with `red-first: no commits between BASE and HEAD. Commit the change, or name an older base`, with BASE as given. This holds for `--combine` too. The [audit](audit.spec.md#no-empty-pass) shares the code.
- **The one case with zero tests.** A range with commits but without a new test or marker passes with `0 tests`, for example a change to documents. A new test without a marker is already an [error](#results), so zero cannot hide one. A runner on which no selection is compiled passes with `0 tests, K not compiled here`. The combined check fails when that is so on every runner.

| Case, in `tests/shell/red_first_test.sh`, on Linux, macOS and Windows | Kind |
|---|---|
| `range_without_commits_fails`: BASE is HEAD, BASE is ahead of HEAD, and both with `--combine` | violation |
| `pass_line_counts_commits_and_tests`: exact line for one red test and one control over three commits | control |
| `tests_not_compiled_here_are_counted_apart` | control |
| `range_without_tests_or_markers_passes`: the present case, now with the exact line and `0 tests` | control |

Fix in the same change: `crates/judge/src/history.rs:68-85` accepts an empty range, and `crates/judge/src/red.rs:233` prints no count. For the Tester: `tests/shell/red_first_test.sh:304` and `:305` name the old line.

Limit: the count says how many tests were judged, not whether their markers make sense. Reviewers judge that.

## Library interface

Public in `crates/judge` for the Rust tests in `crates/judge/tests/`, like the [audit's parts](audit.spec.md#library-interface), which define `Result`, `Listing` and `declarations`.

```rust
// judge::identity
pub type Map = BTreeMap<String, String>;
pub enum Mode { Red, Control, Availability }         // derives Debug, Clone, Copy, Eq, PartialEq
pub type Selections = BTreeMap<String, Mode>;        // "BINARY-ID TEST-NAME" to its one declared mode
pub fn selections(sha: &str, message: &str, errors: &mut Vec<String>) -> Selections
pub fn renames(message: &str, paths: &BTreeMap<String, String>, old: &Listing, new: &Listing) -> Result<Map>
pub fn previous<'a>(names: &'a Map, pair: &'a str) -> &'a str
pub struct Transition<'a> { pub sha: &'a str, pub old: &'a Listing, pub new: &'a Listing, pub names: &'a Map, pub origins: &'a Map }
impl Transition<'_> {
    pub fn classify(&self, choices: &Selections, witnessed: impl Fn(&str) -> Result<bool>, errors: &mut Vec<String>) -> Result<Map>
}

// judge::events
pub struct Run<'a> { pub code: Option<i32>, pub stdout: &'a [u8], pub stderr: &'a [u8] }
pub fn validate(run: &Run, suite: &serde_json::Value, name: &str, red: bool) -> Result<()>
pub fn failed_as_a_test(junit: &str, binary: &str, name: &str) -> Result<()>

// judge::red
pub fn combine(expected: &BTreeSet<String>, head: &str, reports: [(&str, &str); 3]) -> Vec<String>
```

- `selections` adds one error per malformed, duplicate or conflicting line, starting with `sha`. A pair with a duplicate line keeps one of its modes.
- `renames` maps each declared OLD pair to its NEW pair. `paths` holds the paths this commit changed. It skips a rename whose two names are absent on both sides, because another platform compiles them, and fails on any other unmatched or ambiguous one. `previous` gives the old name of a pair, or the pair itself when it was not renamed.
- `classify` checks one commit against its parent. `names` is that commit's rename map. `origins` maps each pair compiled at the parent, when its history reaches the PR base, to its name there. It returns the same map for this commit. `witnessed` answers whether that base name was runnable on the base branch, and is called only when an availability declaration needs it. Each pair that breaks [Results](#results) 1 or a rule in [Identity and availability](#identity-and-availability) adds one error that contains the pair. A control that is `existing` on this runner adds none.
- `validate` checks one selection's run against Results 3 and 4, except for the exit code of the test program. `suite` is the listed suite object. `failed_as_a_test` checks that exit code in the JUnit report of a red run.
- `combine` gives no message exactly when the three `(OS, JSON)` reports pass the matrix. Otherwise a message names each selection that has another outcome, is missing from a report or has no pass at all, and a message names the OS of each report that is missing, unreadable or for another head, OS, set of fields or number of entries. One mistake may give more than one message. Each `expected` key is `INTRO_SHA BINARY-ID TEST-NAME`. It gets no modes, so it accepts `existing` for every key. The check itself refuses `existing` for anything but a control.

## `scripts/bisect.sh`, skipping red commits

```
sh scripts/bisect.sh step CMD [ARG...]
```

`git bisect run` calls this. It reads the message of `HEAD` with `git cat-file commit HEAD`, so that [no Git setting](audit.spec.md#git-settings) changes it. If any line starts with `Red: `, it exits 125, which `git bisect run` treats as "skip this commit". Otherwise it runs `CMD ARG...` and exits with that command's status, passing 125 through unchanged.

`git bisect run` checks out old commits, and a commit from before this script existed has no `scripts/bisect.sh`. Running the step from the working tree there would exit 127, and bisect would wrongly mark the commit bad. So the script also has:

```
sh scripts/bisect.sh run GOOD BAD CMD [ARG...]
```

It copies itself and `scripts/git-env.sh` into a fresh temporary folder, runs `git bisect start BAD GOOD`, then `git bisect run sh COPY step CMD ARG...`. It prints Git's result and leaves the bisect session for the user to inspect and end with `git bisect reset`. Example: `sh scripts/bisect.sh run v0 HEAD just check`. Usage errors print `bisect: expected step CMD... or run GOOD BAD CMD...` and exit 2.

## Test conventions

- Runners: `tests/shell/red_first_test.sh` and `tests/shell/bisect_test.sh`. Each case builds a fresh temporary repository whose commits carry chosen messages.
- `cargo` is faked first on `PATH`. A fake reads a file committed in the checked-out revision to decide what `nextest list` prints, which tests `nextest run` fails, and whether the build fails. It records its arguments and its working directory, so cases can check that the filter expression is exact and that each red commit ran in its own clone.
- For an integration binary `pkg::suite`, use the pinned list fields `binary-id`, `binary-name: suite` and `kind: test`. Its libtest-json-plus suite start and finish events carry `nextest: {"crate":"pkg","test_binary":"suite","kind":"test"}`, and the test event name is `pkg::suite$test_name`. Distinguish invalid evidence (exit 1, including failed listings) from Git or usage errors (exit 2). Run both scripts by absolute path from each temporary repository.
- Required named cases:
  - `test_that_passes_at_its_red_commit_fails_the_check`
  - `build_failure_is_not_a_red_pass`
  - `windows_only_marker_requires_windows_red_and_green_and_two_reported_skips`
  - `one_failed_applicable_runner_fails_the_matrix`
  - `marker_absent_everywhere_fails_even_if_another_marker_passes`
  - `missing_runner_report_is_not_a_platform_skip`
  - `filtered_ignored_or_missing_at_one_revision_fails`
  - `test_still_failing_at_head_fails`
  - `added_tests_without_a_marker_fail`
  - `declared_rename_needs_no_new_red_and_preserves_head_check`
  - `ambiguous_or_unmatched_rename_cannot_cover_a_new_test`
  - `declared_filter_change_makes_an_existing_test_runnable_without_red`
  - `availability_cannot_excuse_a_new_identity`
  - `availability_for_a_test_that_is_not_compiled_is_rejected`
  - `filtered_rename_becomes_runnable_with_base_witness_and_no_removal_finding`
  - `never_runnable_on_base_requires_red_even_after_rename`
  - `pr_only_evidence_does_not_prove_base_availability`
  - `one_red_does_not_cover_a_second_new_test`
  - `later_marker_does_not_cover_the_introducing_commit`
  - `declared_passing_control_passes_at_introduction_and_head`
  - `blank_or_conflicting_control_fails`
  - `control_for_a_test_that_is_new_on_one_system_passes_the_matrix` (the real check on both listings, then the combined check: `pass` on macOS, `existing` on Linux and Windows)
  - `control_for_a_test_that_is_new_nowhere_fails_the_matrix`
  - `existing_control_must_still_pass_at_introduction_and_head`
  - `control_for_a_test_that_was_ignored_before_is_rejected`
  - `red_marker_is_never_reported_as_existing` (also for an availability declaration, and in the report of each of the three systems)
  - `every_selection_must_report_once_even_after_a_failure`
  - `exit_100_without_the_named_failure_is_not_red`
  - `timeout_or_no_tests_is_not_red`
  - `assertion_text_is_not_a_status` (failing tests whose message or output starts with words such as `timeout`, `abort` or `cancel` are valid red evidence)
  - `setup_script_status_does_not_reject_a_red_test` (a passing setup script under the pinned nextest)
  - `setup_script_output_does_not_reject_a_test` (the pinned nextest with its default capture settings, for a red test and a control; the script prints a plain line, `{"level":"info"}`, a byte that is not UTF-8, and text without a line end on stdout, and `INFO [db] ready` and `ERROR [   0.005s] x` on stderr)
  - `failing_setup_script_is_not_red` (the pinned nextest, exit 105)
  - `renamed_control_that_was_runnable_before_is_existing` (never `pass`, so the combined check fails when no runner has it new)
  - `control_for_a_test_that_is_hidden_at_its_commit_is_rejected` (runnable at P, ignored or filtered at C; the reason is `not runnable`)
  - `test_that_cannot_start_or_exits_with_3_is_not_red` (exit codes 3 and 70 and a missing report; also real tests under the pinned nextest: one that calls `process::exit(3)` after printing a false report, and one whose program lost its execute permission)
  - `aborted_test_is_not_red` (`ABORT`, `SIGABRT`, `SIGSEGV` and `XFAIL` status lines, and no status line at all; also a real aborting test under the pinned nextest)
  - `audit_and_red_first_share_listing_and_target_directory`
  - `wrong_exit_status_is_named`
  - `git_failure_while_listing_exits_2` (a value that Git refuses, such as `uploadpack.allowFilter = junk` in the repository's own config, fails the clone alone)
  - `malformed_markers_fail` (one-field, three-field and empty-field forms)
  - `range_without_tests_or_markers_passes`
  - `red_first_leaves_the_repository_unchanged`
  - `bisect_step_skips_a_marked_commit` (exit 125)
  - `bisect_step_passes_the_command_status_through`
  - `bisect_run_finds_the_first_bad_commit_past_a_red_one` (a real `git bisect` over about six commits, where one red commit sits before the real regression; the result names the regression, never the red commit)
  - `bisect_run_works_on_commits_older_than_the_script`
  - `bisect_reads_the_marker_whatever_the_git_settings` (`log.showSignature` with a signed commit and a fake `gpg.program`, `i18n.logOutputEncoding`, a replaced commit and `GIT_DIR`)
- The shell suites run on Linux only. So the Rust tests cover `failed_as_a_test` on every system: exit code 101 with and without leaked handles, another code, an abort, a missing and a doubled `testcase`, no `failure` element, and assertion text that holds JUnit tags. They also cover each output of a setup script above for `validate`, and an `ABORT`, `TIMEOUT`, `TERMINATING` or `TIMEOUT-PASS` line that ends with the pair.
- Exercise the pinned tool on a tiny fixture with two failing tests and a passing control, then a green head. Compare with a deliberately broken build.
- Lint, output and shell rules: those of [gate.spec.md](gate.spec.md)'s test conventions.
