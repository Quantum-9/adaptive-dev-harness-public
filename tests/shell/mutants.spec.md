# Spec: `scripts/mutants.sh`, mutation testing on the PR's diff

Good-code G10 says every surviving mutant is killed by a meaningful test or triaged with a reason. Round 59 Q2 keeps mutation testing in this session. A mutant is a small deliberate change to non-test code, for example replacing `a > b` with `a >= b` or a function body with `Ok(())`. A mutant **survives** (cargo-mutants calls it "missed") when every test still passes with the change in place ([ADR-0002](../../docs/adr/0002-second-supervised-judge-session.md), item 3).

```
sh scripts/mutants.sh BASE
```

## The tool

Use [cargo-mutants v27.1.0](https://github.com/sourcefrog/cargo-mutants/releases/tag/v27.1.0) as the pin for Linux and Windows (round 60 D9). Its release includes both x86_64 assets. For updates follow the [pin update procedure](../../docs/rust.md#updating-a-tool-pin), including compatibility, advisories, cooldown, provenance and hashes in `.config/pins.txt`. Verify the installed version by full path in setup. If the pin changes, recheck this contract against that version first. Skip the tool install on macOS.

CI runs the mutation job on Linux only (round 60, D9 amendment). `just mutants` still works on Windows, where the shell-only code of `crates/judge` is not covered because [its suites](#shell-suites-as-rust-tests) run on Linux. Look at this again as soon as any code is compiled only on Windows, such as `harness-os`: a Linux run never builds its mutants.

## What it runs

1. Create a fresh empty run directory RUN under `target/mutants/`. Write the output of `target/debug/judge mutants-diff BASE` to `RUN/pr.diff` and check its exit status first. That is the Judge in the script's own checkout (`target/` beside `scripts/`), whatever the current directory is. It lets M be `git merge-base BASE HEAD` and prints `git diff-tree -r -p -U3 --no-renames --ignore-submodules=none --no-ext-diff --no-textconv --text --no-color --full-index --inter-hunk-context=0 --diff-algorithm=myers --indent-heuristic M HEAD -- '*.rs'`. The Judge runs both, so [no Git setting](audit.spec.md#git-settings) changes which files, lines or hunk ranges the diff holds. The text after a hunk's second `@@` can differ, and nothing reads it. A changed prefix or pattern would otherwise end in `pass mutants: 0 mutants` or `no Rust changes`. The unquoted names matter too: the pinned tool rejects Git's quoted form of a name such as `é.rs`. Files that hold only Kani proofs are left out: ordinary `.rs` files (mode 100644 or 100755) whose text in HEAD has `#![cfg(kani)]` as its first line, once a trailing `\r` is removed. If M has the file too, it must be an ordinary file with the same first line there. No normal build compiles anything in them, so no test could catch a mutant there. [Their own check](proof-tools.spec.md) plants its own bugs. A file with that text anywhere else stays in, and so does shipped code that a change turns into a proof file.
2. A range from M to HEAD without a commit, also because BASE is ahead of HEAD, exits 2 with `mutants: no commits between BASE and HEAD. Commit the change, or name an older base`, as in the [audit](audit.spec.md#no-empty-pass). Otherwise an empty diff prints `pass mutants: no Rust changes` and exits 0 without invoking the tool. The error is a draft for rule 1 of [ADR-0032](../../docs/adr/0032-recurring-findings-become-checks.md), like `--no-config` in step 3 and the empty inventory under [Outcomes](#outcomes). Design review by another model family is pending.
3. Run `cargo mutants --no-config --in-diff RUN/pr.diff --test-tool nextest --no-shuffle --output RUN --cargo-arg=--locked`. Capture the exit status separately from the log in `RUN/mutants.log`, which holds both stdout and stderr. Read only this invocation's `RUN/mutants.out/` after it exits. Ignore prior runs, rotated output and console counts. Without `--no-config`, an untracked `.cargo/mutants.toml` with `exclude_globs = ["**"]` leaves no mutant, and the check passes.

### Outcomes

Apply the [documented exit codes](https://mutants.rs/exit-codes.html) together with the [outcome files](https://mutants.rs/mutants-out.html) and [v27.1.0 precedence](https://github.com/sourcefrog/cargo-mutants/blob/v27.1.0/src/outcome.rs).

| Exit | Meaning | Required action |
|---|---|---|
| 4 | Unmutated baseline failed or hung | Fail with `baseline failed` regardless of files. |
| 1, 5, 6, 70 | Usage, mismatched diff, invalid diff or internal error | Fail with `could not run` and status. Treat signals and unknown codes as tool failures too. |
| 3 | At least one timeout, possibly misses too | Count timeouts separately and triage **all** misses. |
| 2 | Misses, no timeout | Triage every miss. |
| 0 | No misses or timeouts | Count caught and unviable separately. |

For 0, 2 or 3 require a current `mutants.json` inventory, with one exception. When `--in-diff` leaves no mutants, the pinned tool [returns before it creates any output](https://github.com/sourcefrog/cargo-mutants/blob/v27.1.0/src/main.rs#L597-L616). It exits 0 and logs ` INFO No mutants to filter`. The line has one leading space because the tool's log format pads the level to five columns, as in ` INFO` beside `ERROR` (reproduced on v27.1.0 with a blank-line change). Treat the run as zero mutants only when all three hold: exit 0, a `RUN/mutants.log` line exactly equal to ` INFO No mutants to filter` once a trailing `\r` is stripped, and no `RUN/mutants.out/`. The unpadded text, other padding and longer lines are near misses. Then print `pass mutants: 0 mutants`, exit 0, and do not read the triage file. Any other missing or incomplete output fails, including a missing `RUN/mutants.out/` without that line and that line next to an output directory. Cite the source in an `# EXTERNAL:` note in the script. A cargo-mutants pin change must re-verify this early return (round 60, owner answers to the mutants blocker). Reject contradictory results.

Otherwise require completed `outcomes.json` with the pinned version, end time, a successful baseline and one result per inventoried mutant. Reconcile its counts and identities with `caught.txt`, `missed.txt`, `timeout.txt` and `unviable.txt` and the exit status. Reject missing, unreadable, malformed, partial or inconsistent output, and a `mutants.json` without any mutant. Baseline and tool errors exit the script with 1 and the last 40 log lines, without using any survivor counts.

**Caught means a test failed.** A `CaughtMutant` needs a last phase `Test` whose `process_status` is exactly `{"Failure": 100}`, nextest's [test run failed](https://docs.rs/nextest-metadata/latest/nextest_metadata/enum.NextestExitCode.html) code. The pinned tool says "caught" for [any failed Test phase](https://github.com/sourcefrog/cargo-mutants/blob/v27.1.0/src/outcome.rs#L248-L253), whatever the exit code. It accepts 4 (no tests ran) and 101 (build failed) [without a warning](https://github.com/sourcefrog/cargo-mutants/blob/v27.1.0/src/cargo.rs#L25-L30) and only warns about other codes. So a package without tests would count every mutant as caught. A caught mutant with any other code, another last phase or no phase results fails the check. Print `mutants: caught without a failed test: NAME` on stdout for each one, with the full location-bearing name and in `outcomes.json` order. Then fail with `FAIL mutants: N mutants caught without a failed test` and the log tail, exit 1. Report this after the consistency checks above and before triage.

A past run classified tool failure as a catch when a suite had no runnable Rust tests. A failed Test phase alone is insufficient. Require actual test failure evidence, and keep missing tests, infrastructure problems and timeouts distinct from genuine catches.

Only `missed.txt` supplies survivors. Timeouts and unviable mutants (failed to compile) count as detected under this policy. Neither counts as caught by a test.

## Shell suites as Rust tests

cargo-mutants runs only Cargo tests, and most of `crates/judge` works through Git, Cargo and files, which only the shell suites exercise. So `crates/judge/tests/shell_suites.rs` runs the runners `audit`, `red_first` and `mutants` from `tests/shell/` as Rust tests (owner decision, round 60 D9 amendment). The other suites test no code in `crates/judge`.

- One test per suite, named `NAME_suite_passes`. It runs `sh tests/shell/NAME_test.sh` at the root of the checkout and passes exactly when that exits 0.
- Linux only: the file compiles to no tests elsewhere, where the suites take minutes. CI runs `audit` and `red_first` on all three systems through `just shell-case`, and `mutants` on Linux only.
- The suite's stdout and stderr reach the test's own output, so a failure shows the failed case.
- The suites start Cargo, nextest and cargo-mutants themselves. Remove every variable whose name starts with `NEXTEST`, `RUST_` or `CARGO` from the suite's environment, except `CARGO_HOME`, so that the outer run does not steer the inner ones.
- A suite starts the Judge as `target/debug/judge` of its checkout. It must be the one built for this run, which `CARGO_BIN_EXE_judge` names. When that is another file, because the outer run sets `CARGO_TARGET_DIR` as red-first does, put a copy there first. The three tests run at the same time in separate processes, so replace the file in one step (copy to a name of its own, then rename).
- Red-first uses one target directory for many checkouts and deletes each checkout after use. So find the checkout from `CARGO_MANIFEST_DIR` at run time, never with `env!`, which would name the checkout that compiled the test.

## The triage file `.config/mutants-triage.txt`

Plain lines. Each one is a survivor key, a tab and a non-blank reason:

```
crates/harness/src/cli.rs: replace Cli::verbose -> bool with false<TAB>equivalent: verbose only changes log volume, which tests do not observe
```

- The **survivor key** is a `missed.txt` line with its `:LINE:COLUMN` removed. `crates/harness/src/cli.rs:41:9: replace Cli::verbose -> bool with false` becomes `crates/harness/src/cli.rs: replace Cli::verbose -> bool with false`. Line numbers change with every edit, so they are not part of the key.
- Compare the entire normalized key literally. A triage key matching two or more current misses is ambiguous and fails with the line number and matching locations. One reason can never discharge two misses. Use the complete location-bearing `missed.txt` line as the key to disambiguate each collision, with exactly one match per survivor. Reject overlapping matches.
- A line without exactly one tab, with an empty key or a blank reason, or with a key that repeats an earlier line, is malformed: `mutants: triage line N malformed`, exit 1. An empty or missing file means no triage. A file that exists but cannot be read as UTF-8 text fails with `mutants: cannot read .config/mutants-triage.txt: CAUSE` on stderr, exit 1, even when nothing survived.
- `.config/` is a protected path, so a triage line is a reviewed exception like a lint allowance (G15). The diff audit reports every change to the file as both `shadow-config` and `protected-path`.
- Trail of Bits (2026) warns that a test written only to kill a mutant can lock a real bug in as expected behaviour. A reason says why the survivor is acceptable: equivalent behaviour, an unobservable effect, or a deliberate fence. "Add a test later" is not a reason, and the reviewer rejects it.

## Output

- Every survivor without a triage line: `mutants: untriaged: KEY` on stdout, in `missed.txt` order.
- Success (no untriaged survivor): `pass mutants: C caught, T timeouts, U unviable, S triaged`, exit 0.
- Otherwise: the untriaged lines, then `FAIL mutants: N untriaged survivors` on stderr, exit 1.
- A triage line that matches no survivor of this run is not an error. An in-diff run sees only part of the code.
- Usage errors: `mutants: expected one base revision`, exit 2. A Git failure: `mutants: git failed: COMMAND`, exit 2, where COMMAND is the Git command that failed, such as `merge-base`.

The script follows the shell rules of `pins.sh` and never hides a command's exit status inside a pipeline or `$(...)`.

## Library interface

Public in `crates/judge` for the Rust tests in `crates/judge/tests/`, like the [audit's parts](audit.spec.md#library-interface).

```rust
// judge::mutants
pub struct Survey { pub counts: BTreeMap<&'static str, usize>, pub missed: Vec<String>, pub unproven: Vec<String> }
pub fn survey(out: &Path, status: u8, version: &str) -> std::result::Result<Survey, String>
pub fn key(line: &str) -> String
pub fn triage(text: &str, missed: &[String]) -> std::result::Result<(Vec<String>, usize), String>
```

- `survey` reads one `mutants.out` folder for an exit status of 0, 2 or 3 and the pinned version. `counts` has the keys `caught`, `missed`, `timeout` and `unviable`. `missed` follows `missed.txt`. `unproven` names the caught mutants without a failed test, in `outcomes.json` order. An error says which file or count is wrong, or that the exit status contradicts the results.
- `key` gives the survivor key. A line without `:LINE:COLUMN: ` stays as it is.
- `triage` takes the triage file's text. It returns the keys of the untriaged survivors in `missed` order and the number of triaged ones. An error starts with `triage line N`, or names the overlapping lines.

## Test conventions

- The runner is `tests/shell/mutants_test.sh`. Each case builds a fresh temporary repository and puts a fake `cargo` first on `PATH`. The fake records its arguments and writes a chosen inventory, outcome JSON and four result lists under the `--output` folder, plus a chosen exit status.
- Invoke the real script via its absolute path from each fixture root. Mirror v27.1.0 JSON. Inventory is an array of objects with a location-bearing `name`. Outcomes have `cargo_mutants_version`, non-null `end_time`, `total_mutants`, `caught`, `missed`, `timeout`, `unviable`, `success` (zero) and `outcomes`. Baseline is `{"scenario":"Baseline","summary":"Success"}`. Mutants use `{"scenario":{"Mutant":{"name":"…"}},"summary":"MissedMutant","phase_results":[…]}` or summary `CaughtMutant`, `Timeout` or `Unviable`. Each phase result is `{"phase":"Build","duration":1.5,"process_status":"Success","argv":["cargo"]}`. A process status is `"Success"`, `"Timeout"` or an object such as `{"Failure":100}`. Phases are `Build`, then `Test` when the build succeeded. Include these fields even in the fake. A fixture pin must agree with the tool. Use the project's pinned version from the script's own checkout.
- Required named cases:
  - `no_rust_changes_skip_cargo_mutants` (the fake records that it never ran)
  - `diff_holds_only_rust_files`
  - `diff_leaves_out_kani_proof_files` (new and changed ones, also with CRLF, and a diff that holds nothing else, which passes as no Rust changes. As controls, files with the line in second place, after a blank line, with other text on it, or with another condition stay in, and so does a file of M that gets the line only in HEAD, and a link whose target is named `#![cfg(kani)]`, in M or in HEAD)
  - `git_settings_do_not_change_the_mutation_diff` (the recorded `pr.diff` is the same, byte for byte, under each of the repository's and the user's `diff.srcPrefix`, `diff.dstPrefix`, `diff.noprefix`, `diff.context`, `diff.renames`, `diff.algorithm`, `diff.suppressBlankEmpty` and `core.quotePath`, under `GIT_DIFF_OPTS`, `GIT_LITERAL_PATHSPECS`, `GIT_GLOB_PATHSPECS`, `GIT_NOGLOB_PATHSPECS` and `GIT_DIR`, and with a replaced file)
  - `range_without_commits_fails` (BASE is HEAD, and BASE is ahead of HEAD). Control: a commit without Rust changes passes. To fix: `scripts/mutants.sh:15-19` and `crates/judge/src/mutants.rs:282`, which finds the merge base by itself
  - `personal_mutants_settings_do_not_empty_the_run` (real tool, `.cargo/mutants.toml` with `exclude_globs = ["**"]`: the surviving mutant is still named)
  - `empty_inventory_beside_an_output_directory_fails`
  - `untriaged_survivor_fails_naming_it`
  - `triaged_survivor_passes_even_after_its_line_moves`
  - `ambiguous_triage_key_fails_until_locations_disambiguate_it`
  - `old_output_cannot_supply_a_missing_current_result`
  - `no_mutants_to_filter_with_exit_zero_and_no_output_passes_as_zero`
  - `missing_output_without_the_no_mutants_line_fails` (also: the line beside an output directory, and a nonzero exit with the line)
  - `partial_or_inconsistent_outcomes_fail`
  - `tool_errors_fail_even_with_clean_files` (1, 5, 6, 70 and unknown)
  - `caught_without_a_failed_test_fails_naming_it` (codes 4, 101 and another nonzero code, a last phase other than `Test`, missing or empty phase results, several at once, and code 100 as the passing control)
  - `timeout_exit_does_not_hide_a_miss`
  - `timeouts_and_unviable_mutants_pass`
  - `baseline_failure_fails_even_with_no_survivors`
  - `malformed_triage_lines_fail` (no tab, two tabs, blank reason, duplicate key)
  - `stale_triage_line_is_not_an_error`
  - `unreadable_triage_file_fails_even_without_survivors`
- One real-tool case runs the pinned cargo-mutants on a tiny fixture crate with one surviving mutant. Run it on Linux and Windows only: CI runs this suite on Linux, and `just shell-case mutants` still works by hand on Windows. Missing cargo-mutants on either fails the suite. Keep fake cases portable. Omit the live case on macOS by matrix selection so it creates no skipped shell case.
- Lint, output and shell rules: those of [gate.spec.md](gate.spec.md)'s test conventions.
