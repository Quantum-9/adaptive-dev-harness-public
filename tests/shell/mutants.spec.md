# Spec: `scripts/mutants.sh`, mutation testing on the PR's diff

Good-code G10 says every surviving mutant is killed by a meaningful test or triaged with a reason. Round 59 Q2 keeps mutation testing in this session. A mutant is a small deliberate change to non-test code, for example replacing `a > b` with `a >= b` or a function body with `Ok(())`. A mutant **survives** when no test fails with the change in place ([ADR-0002](../../docs/adr/0002-second-supervised-judge-session.md), item 3).

Linux, Windows and macOS each judge the code that they build ([ADR-0025](../../docs/adr/0025-mutation-testing-on-every-system.md)). [ADR-0035](../../docs/adr/0035-split-the-hosted-mutation-run.md) says which part of that decision this spec covers and why the run can be split.

```
sh scripts/mutants.sh BASE
sh scripts/mutants.sh --plan BASE
sh scripts/mutants.sh --part PACKAGE/K/N BASE
sh scripts/mutants.sh --combine BASE
sh scripts/mutants.sh --verdict PLAN PART JUDGE
```

The first form is the whole check for one system, on one computer. `just mutants BASE` runs it. The other four are the same check [in parts](#the-hosted-run-in-parts), for GitHub only.

SYSTEM is `Linux`, `Windows` or `macOS`: the system that the Judge itself was built for.

## The tool

Use [cargo-mutants v27.1.0](https://github.com/sourcefrog/cargo-mutants/releases/tag/v27.1.0) as the pin for all three systems. The release has x86_64 assets for Linux and Windows. macOS builds the publisher's source archive ([setup](setup.spec.md#assets)). For updates follow the [pin update procedure](../../docs/rust.md#updating-a-tool-pin), including compatibility, advisories, cooldown, provenance and hashes in `.config/pins.txt`. Verify the installed version by full path in setup. If the pin changes, recheck this contract against that version first.

## What it runs

1. Create a fresh empty run directory RUN under `target/mutants/`. Write the output of `target/debug/judge mutants-diff BASE` to `RUN/pr.diff` and check its exit status first. That is the Judge in the script's own checkout (`target/` beside `scripts/`), whatever the current directory is. It lets M be `git merge-base BASE HEAD` and prints `git diff-tree -r -p -U3 --no-renames --ignore-submodules=none --no-ext-diff --no-textconv --text --no-color --full-index --inter-hunk-context=0 --diff-algorithm=myers --indent-heuristic M HEAD -- '*.rs'`. The Judge runs both, so [no Git setting](audit.spec.md#git-settings) changes which files, lines or hunk ranges the diff holds. The text after a hunk's second `@@` can differ, and nothing reads it. A changed prefix or pattern would otherwise end in `pass mutants: 0 mutants` or `no Rust changes`. The unquoted names matter too: the pinned tool rejects Git's quoted form of a name such as `é.rs`. Files that hold only Kani proofs are left out: ordinary `.rs` files (mode 100644 or 100755) whose text in HEAD has `#![cfg(kani)]` as its first line, once a trailing `\r` is removed. If M has the file too, it must be an ordinary file with the same first line there. No normal build compiles anything in them, so no test could catch a mutant there. [Their own check](proof-tools.spec.md) plants its own bugs. A file with that text anywhere else stays in, and so does shipped code that a change turns into a proof file.
2. A range from M to HEAD without a commit, also because BASE is ahead of HEAD, exits 2 with `mutants: no commits between BASE and HEAD. Commit the change, or name an older base`, as in the [audit](audit.spec.md#no-empty-pass). Otherwise an empty diff prints `pass mutants: no Rust changes` and exits 0 without invoking the tool. The error is a draft for rule 1 of [ADR-0032](../../docs/adr/0032-recurring-findings-become-checks.md), like `--no-config` in step 3 and the empty inventory under [Outcomes](#outcomes). Design review by another model family is pending.
3. **List.** Run `cargo mutants --no-config --workspace --list --json --in-diff RUN/pr.diff` with stdout in `RUN/list.json` and stderr in `RUN/list.log`. This is the **full list**. It names every mutant of the change, also those in code that this system does not build. It must be a JSON array that is not empty and in which every entry is an object with the texts `name`, `package`, `file` and `genre` and a `span`. Otherwise stop with `FAIL mutants: could not list the mutants (exit STATUS)`, exit 1. Without `--no-config`, an untracked `.cargo/mutants.toml` with `exclude_globs = ["**"]` leaves no mutant, and the check passes. The one exception is [no mutant at all](#no-mutant-at-all). This failure and that of `cargo metadata` in step 5 (stderr in `RUN/metadata.log`) also print the log tail: the line `last 40 lines of LOG:` and then the last 40 lines of that log. Every log tail in this spec has this form.
4. **Find what this system does not build,** as [below](#what-this-system-does-not-build). The rest of the full list is the **judged list**. The **run list** is the judged list plus the `StructField` mutants that are not built here, for each package that has a mutant in the judged list. The pinned tool [can't leave these out](https://github.com/sourcefrog/cargo-mutants/blob/v27.1.0/src/visit.rs#L747). When the judged list is empty, no tool run follows.
5. **Run the tool once for each package P** that has mutants in the judged list, in the order of the list:

   ```
   cargo mutants --config RUN/not-built.toml --package P --in-diff RUN/pr.diff --test-tool nextest --no-shuffle --minimum-test-timeout 3000 --shard 0/1 --sharding round-robin --output RUN/P --cargo-arg=--locked --cargo-arg=--color=never --cargo-arg=--package=D
   ```

   The last argument stands once for each other package D of the workspace that depends on P, directly or through others, in byte order. `cargo metadata --locked --format-version 1` says which. When it fails, stop with `FAIL mutants: could not read the packages`, exit 1. So the tests of `harness` judge a mutant in `harness-os`, which has no tests of its own. Create `RUN/P` first. Capture the exit status separately from the log in `RUN/P/mutants.log`, which holds both stdout and stderr. Read only this invocation's `RUN/P/mutants.out/` after it exits. Ignore prior runs, rotated output and console counts.
6. Its `mutants.json` must be exactly the array of P's mutants in the run list: the same objects in the same order, with all their fields. Otherwise fail with `the run of P does not hold its share of the list`.
7. Judge each run by its [outcomes](#outcomes). A run with a failed baseline, a tool error or output that does not agree ends the check at once, without a verdict. The result of a mutant that is not built here must be `missed`, because its change reaches no compiler. Any other result fails with `FAIL mutants: tested although SYSTEM does not build it: NAME`, exit 1. Then drop these results: they are in no count and are no survivors. They stay among the mutants that are named as [not judged](#what-this-system-does-not-build). Then put the results of all packages together, in the order of the full list, and judge them once.

**Why one run for each package.** The tool runs its baseline only for [the packages that have mutants in that run](https://github.com/sourcefrog/cargo-mutants/blob/v27.1.0/src/lab.rs#L179-L191). It ignores `--test-package` there. For `harness-os` alone the baseline then finds no test and fails. `--cargo-arg` reaches the baseline and every mutant alike (tried with v27.1.0). So the baseline runs exactly the tests that judge the mutants, in a full run and in each part.

### Time limits

- nextest ends a test after [600 seconds](../../.config/nextest.toml), and the test then counts as failed. The tool ends the whole test run of a mutant after five times the baseline, and `--minimum-test-timeout 3000` keeps that above nextest's limit. The tool's default minimum is 20 seconds.
- **The tool's own limit proves nothing.** A mutant in `timeout.txt` is a survivor like one in `missed.txt`. A limit that is too short can therefore only make the check fail. It can never turn a missed mutant into a detected one, on GitHub or on one computer.
- A test that nextest ended is a failed test, so the mutant is caught. When no other test failed, only a hang noticed the change. Such a mutant is counted as a **timeout** in the output and named. [ADR-0025](../../docs/adr/0025-mutation-testing-on-every-system.md) will not accept this on terminate and kill paths. Until that rule is built, the Reviewer reads the names: on such a path a hang does not show that any test checks the kill.

A caught mutant is a timeout when the last line of its log that starts with five spaces and `Summary [` holds ` timed out` and not ` failed` (tried with the pinned nextest). A log without such a line fails like other missing output. The log is the file `log_path` of its entry in `outcomes.json`, inside `mutants.out/`. `--color=never` keeps colour codes out of it. A missing or unreadable log fails like other missing output.

### What this system does not build

The compiler decides this for each mutant. Nothing is guessed from file names or `cfg` text.

1. Write the files of HEAD into `RUN/probe` with `git -c core.autocrlf=false archive HEAD`. Every ordinary file there must have the same bytes as the file in the checkout. Otherwise stop with `FAIL mutants: PATH is not as committed`, exit 1, because the tool tests the checkout and the list describes HEAD.
2. In that copy, plant at the place of each mutant a name that exists nowhere: `judge_probe_I_`, where I is its place in the full list, counted from 0. The [table](#where-the-name-goes) says where. The file still parses.
3. Run this there, with its output in `RUN/probe.log`:

   ```
   cargo check --locked --workspace --all-targets --profile judge-probe --config 'profile.judge-probe.inherits="test"' --keep-going --message-format short --target-dir RUN/probe/target
   ```

   The profile has all settings of `test`, the profile of the test run. Another one can switch other code on, for example behind `cfg(not(debug_assertions))`. It must not be `--profile test` itself. With that name Cargo builds a program only in its test form, and `cfg(not(test))` code in it is never read, although the tests of the package start the normal program (tried with the pinned toolchain).
4. When it fails, every planted name in the output is in code that this system builds. Take these names out of the copy and go back to 3. A failure that names no planted name still in the copy is no answer. Stop with `FAIL mutants: could not find what SYSTEM builds` and the last 40 lines of the log, exit 1.
5. When it succeeds, the names that are still in the copy are in code that no compiler run has read. **This last successful build is the proof.** These mutants are not built here. Delete `RUN/probe`.

A build that is wrongly taken as "built here" can only turn the check red, because no test can notice such a mutant.

**A field that is not built here** is the one kind that the tool tests all the same. The rule that its result must be `missed` hides no mutant that is built here. The compiler alone decides above whether it is built, as for every other kind, and the result can only add a fault. So these fields are even safer than the other kinds: if one that is built were ever taken for one that is not, a test that catches it would turn the check red. A test that reads source files as text can see such a change too. That is a fault as well, never a pass.

Leave these mutants out of the tool runs with `RUN/not-built.toml`. It is one line, `exclude_re = ` and a JSON array without spaces between the entries, which TOML reads too. Each entry is `^`, the full `name`, `$`, with a `\` before each of the characters `\ . + * ? ( ) | [ ] { } ^ $ # & - ~` in the name. The entries follow the list. The file is written also when there is none, as `exclude_re = []`. Naming it with `--config` also keeps a personal `.cargo/mutants.toml` out. Write the full names to `RUN/not-built.txt`, one on each line.

**Nothing is passed over silently.** For each file with such a mutant print `mutants: not judged on SYSTEM: PATH (A of B mutants)` on stdout, where B counts all its mutants in the full list, in the order of that list. Such a mutant is no survivor, not triaged and not counted as caught. On GitHub, one that no system builds [fails the check](#--verdict-plan-part-judge).

#### Where the name goes

NAME is the planted name. A mutant's `span` is `{"start":{"line":4,"column":22},"end":{"line":4,"column":23}}`. Lines and columns count from 1, and a column counts characters, not bytes. `end` is the place just after the last character, so this span holds one character. The span of a `BinaryOperator` or `UnaryOperator` is the operator alone. Attributes in front of a match arm or a field belong to its span, and so does the closing comma of a field.

| `genre` | Place | Text |
|---|---|---|
| `FnValue` | start of the span, which is the first statement of the body | `NAME; ` |
| `BinaryOperator` `&&` or `\|\|` | after the operator | ` NAME &&` or ` NAME \|\|` |
| other `BinaryOperator` | after the operator | ` NAME +` |
| `UnaryOperator` | after the operator | `NAME + ` |
| `MatchArm` | after the attributes of the arm and a leading `\|` | `NAME::X \| ` |
| `MatchArmGuard` | start of the span | `NAME && ` |
| `StructField` | end of the field, before a closing comma | ` + NAME`, or `: NAME` when the field is a name alone |

Several names at one place stand in the order of the list: `a < judge_probe_3_ + judge_probe_4_ + b`.

Any other genre stops the check with `FAIL mutants: unknown kind of mutant: GENRE`, and a span that is missing or outside the file with `FAIL mutants: no place for mutant NAME`, exit 1.

### No mutant at all

When `--in-diff` leaves no mutants, the pinned tool [returns early](https://github.com/sourcefrog/cargo-mutants/blob/v27.1.0/src/main.rs#L597-L616). It exits 0, prints no list and logs ` INFO No mutants to filter`. The line has one leading space because the tool's log format pads the level to five columns, as in ` INFO` beside `ERROR` (reproduced on v27.1.0 with a blank-line change). The full list is empty only when all three hold: exit 0, nothing on stdout, and a line in `RUN/list.log` exactly equal to ` INFO No mutants to filter` once a trailing `\r` is stripped. The unpadded text, other padding and longer lines are near misses. Then print `pass mutants: 0 mutants`, exit 0, and do not read the triage file. Any other missing or incomplete list fails. Cite the source in an `EXTERNAL:` note. A cargo-mutants pin change must re-verify this early return (round 60, owner answers to the mutants blocker).

When there are mutants but this system builds none of them, print the `not judged` lines and `pass mutants: 0 mutants, X not judged on SYSTEM`, exit 0. This and the two cases above are the only ones in which zero is right ([ADR-0032](../../docs/adr/0032-recurring-findings-become-checks.md), rule 1).

### Outcomes

Apply the [documented exit codes](https://mutants.rs/exit-codes.html) together with the [outcome files](https://mutants.rs/mutants-out.html) and [v27.1.0 precedence](https://github.com/sourcefrog/cargo-mutants/blob/v27.1.0/src/outcome.rs) to each run.

| Exit | Meaning | Required action |
|---|---|---|
| 4 | Unmutated baseline failed or hung, or P and its users have no test | Fail with `baseline failed` regardless of files. |
| 1, 5, 6, 70 | Usage, mismatched diff, invalid diff or internal error | Fail with `could not run` and status. Treat signals and unknown codes as tool failures too. |
| 3 | At least one mutant reached the tool's own limit, possibly misses too | Triage **all** of both kinds. |
| 2 | Misses, no such limit | Triage every miss. |
| 0 | Neither | Count caught and unviable separately. |

For 0, 2 or 3 require completed `outcomes.json` with the pinned version, end time, a successful baseline and one result per mutant in `mutants.json`. Reconcile its counts and identities with `caught.txt`, `missed.txt`, `timeout.txt` and `unviable.txt` and the exit status. Reject missing, unreadable, malformed, partial or inconsistent output, and a `mutants.json` without any mutant. Baseline and tool errors exit the script with 1 and the last 40 lines of that run's log, without using any survivor counts. Their message ends with ` in package P`.

**Caught means a test failed.** A `CaughtMutant` needs a last phase `Test` whose `process_status` is exactly `{"Failure": 100}`, nextest's [test run failed](https://docs.rs/nextest-metadata/latest/nextest_metadata/enum.NextestExitCode.html) code. The pinned tool says "caught" for [any failed Test phase](https://github.com/sourcefrog/cargo-mutants/blob/v27.1.0/src/outcome.rs#L248-L253), whatever the exit code. It accepts 4 (no tests ran) and 101 (build failed) [without a warning](https://github.com/sourcefrog/cargo-mutants/blob/v27.1.0/src/cargo.rs#L25-L30) and only warns about other codes. So a package without tests would count every mutant as caught. A caught mutant with any other code, another last phase or no phase results fails the check. Print `mutants: caught without a failed test: NAME` on stdout for each one, with the full location-bearing name and in `outcomes.json` order. Then fail with `FAIL mutants: N mutants caught without a failed test` and the log tail, exit 1. Report this after the consistency checks above and before triage.

A past run classified tool failure as a catch when a suite had no runnable Rust tests. A failed Test phase alone is insufficient. Require actual test failure evidence, and keep missing tests, infrastructure problems and timeouts distinct from genuine catches.

Only `missed.txt` and `timeout.txt` supply survivors. Unviable mutants (failed to compile) count as detected under this policy, but not as caught by a test.

## The hosted run in parts

GitHub ends a job after 6 hours, so CI splits the run of each system into parts that run at the same time, and judges the parts of one system together ([ADR-0035](../../docs/adr/0035-split-the-hosted-mutation-run.md)). Every mutant is still tested, by the same command and under the same rules. A part is never a verdict.

**The split.** Each form below makes the diff, the full list, the judged list and the run list itself, as [above](#what-it-runs), in a RUN of its own. It takes none of them from another job. A package P with T mutants in the run list has N parts: T divided by 80, rounded up. The part `P/K/N`, with K from 0 to N-1, has P's mutants at the places K, K+N, K+2N and so on, counted from 0. That is the tool's `round-robin` split, so no part is empty. When the judged list is empty, there is exactly one part, `-/0/1`. So a system always has a part, and a skipped one is never right. The parts stand in the order of the run list, then by K.

### `--plan BASE`

Print `mutants: T mutants in N parts on SYSTEM, X not judged`, where T is the length of the judged list and N counts the parts of all packages. When `GITHUB_OUTPUT` is set, append one line to it: `SYSTEM=` and the objects of all parts, joined by commas, without spaces and without brackets around them:

```
Linux={"os":"ubuntu-latest","system":"Linux","part":"harness/0/2"},{"os":"ubuntu-latest","system":"Linux","part":"harness/1/2"}
```

`os` is `ubuntu-latest`, `windows-latest` or `macos-latest`. One matrix can hold [256 jobs](https://docs.github.com/en/actions/reference/limits), and three systems share it. So more than 80 parts on one system fail with `FAIL mutants: N parts on SYSTEM, more than 80`, exit 1.

### `--part PACKAGE/K/N BASE`

1. PACKAGE has only letters, digits, `_` and `-`. K and N are decimal digits without a leading zero, except K = `0`, and K is below N. Otherwise print `mutants: expected a part PACKAGE/K/N`, exit 2, before any folder is made.
2. The part must be one of this system's [split](#the-hosted-run-in-parts). Otherwise print `FAIL mutants: PACKAGE/K/N is no part of this run`, exit 1.
3. DIR is `target/mutants/parts/PACKAGE/K`. It must not exist yet: `mutants: DIR exists`, exit 2. So nothing in it is from an earlier run.
4. Run the tool for PACKAGE as in the [full run](#what-it-runs), with `--output DIR`, the log in `DIR/mutants.log` and `--shard K/N` in place of `--shard 0/1`. The part `-/0/1` runs no tool.
5. Its `mutants.json` must be exactly its share. Then apply the [outcomes](#outcomes) up to the reconciliation, read the logs for [timeouts](#time-limits), and check and drop the mutants that are not built here. All of these fail with the messages of a full run.
6. Only then write `DIR/part.json` with exactly these fields. `head` is the full SHA of HEAD, and `status` is the tool's exit status, or 0 when no tool ran.

```json
{"head":"SHA of HEAD","status":2}
```

Then print `mutants: part PACKAGE/K/N is complete on SYSTEM, not judged: C caught, M survivors, T timeouts, U unviable` and exit 0. Survivors and caught mutants without a failed test don't fail a part, and a part does not read the triage file. It never prints `pass mutants`, and no `not judged` lines, because the judgement does.

### `--combine BASE`

It runs on the same system as its parts. Check `target/mutants/parts/` and collect **all** faults. Print each as `mutants: REASON` on stdout, in the order of this table, then in the order of the parts, or by NAME in byte order. End with `FAIL mutants: N faults in the parts` on stderr, exit 1. After a fault, name no survivors and no counts.

| REASON | When |
|---|---|
| `NAME is no part of this run` | the folder holds anything else than `PACKAGE/K` of the split. NAME is the path inside the folder |
| `part PACKAGE/K/N is missing` | its folder or its `part.json` is not there |
| `part PACKAGE/K/N: malformed part.json` | it is not JSON, repeats a key, or has other fields or types than above |
| `part PACKAGE/K/N is from another commit` | `head` is not the SHA of HEAD |
| `part PACKAGE/K/N does not hold its share of the list` | its `mutants.json` is not exactly the array of its mutants in the run list. For `-/0/1`: `status` is not 0, or `mutants.out/` is there |
| `part PACKAGE/K/N: CAUSE` | `survey` refuses its `mutants.out/` for its `status`, the pinned version included, or a log is missing. A `status` other than 0, 2 or 3 is one of these |
| `part PACKAGE/K/N tested NAME, which SYSTEM does not build` | the result of such a mutant is not `missed` |

A part gives only the first of its faults.

Otherwise put the parts together in the order of the full list and judge them exactly as a full run: the same lines, the same triage file and the same exit status. Each place in the list counts by itself, also when two mutants have the same name. So a triage key that matches survivors in two parts is ambiguous, and a line that matches nothing in any part is no error. Only the log tail of a full run is left out, because each part has its own log.

After a pass, and only then, write `target/mutants/verdict/SYSTEM.json` with exactly these fields. `mutants` has the names of the full list and `not_judged` those that this system does not build, both in the order of the list. Both are empty when there are no Rust changes.

```json
{"head":"SHA of HEAD","system":"Linux","mutants":["…"],"not_judged":["…"]}
```

### `--verdict PLAN PART JUDGE`

The last word over all three systems. PLAN, PART and JUDGE are what GitHub says about the three kinds of jobs. The folder `target/mutants/verdict/` holds the files of the three systems. Collect all faults and print them like `--combine`, in the order of this table, then in the order Linux, Windows, macOS, or by NAME in byte order. End with `FAIL mutants: N faults in the hosted run`, exit 1.

| REASON | When |
|---|---|
| `the plan jobs ended with PLAN`, `the part jobs ended with PART`, `the judging jobs ended with JUDGE` | the text is not exactly `success`, also when all files are there. `failure`, `cancelled`, `skipped` and an empty text are such cases |
| `NAME is no verdict of this run` | the folder holds anything else than the three files |
| `SYSTEM gave no verdict` | its file is not there |
| `SYSTEM: malformed verdict` | it is not JSON, repeats a key, has other fields or types than above, names another system, or `not_judged` names a mutant that `mutants` does not have |
| `SYSTEM judged another commit` | `head` is not the SHA of HEAD |
| `SYSTEM listed other mutants than Linux` | the names, each as often as it stands there, are not the same. Only when both files are free of the faults above |
| `judged on no system: NAME` | all three name it as not judged. Only when there is no fault above |

Otherwise print `pass mutants: M mutants, each judged on every system that builds it`, exit 0. The last row stops code that no system builds in a normal test build. The tool counted it as missed before, so without this row it would now slip through.

### The jobs

| Job | What it does |
|---|---|
| `mutants-plan` | One job for each system. Setup, then `just mutants-plan "$BASE"`. Its outputs are `Linux`, `Windows` and `macOS`, as in `red-first` |
| `mutants-part` | Needs `mutants-plan`. One job for each part, with `include: ${{ fromJSON(format('[{0},{1},{2}]', …)) }}` over the three outputs, `runs-on: ${{ matrix.os }}`, `fail-fast: false` and `max-parallel: 16`. Setup, then `just mutants-part "$PART" "$BASE"` in a step with `timeout-minutes: 300`. Its last step has `if: ${{ always() }}` and uploads `target/mutants/parts` as `mutants-part-SYSTEM-I`, where I is `strategy.job-index`, with `if-no-files-found: error`, `overwrite: true` for a repeated job, and 7 days of retention. A failed part has no `part.json`, so its upload only shows its logs |
| `mutants-judge` | Needs both. One job for each system, `fail-fast: false`. Setup, then downloads the `mutants-part-SYSTEM-*` of this workflow run into `target/mutants/parts` with `merge-multiple: true`, then `just mutants-combine "$BASE"`, then, only after a pass, uploads `target/mutants/verdict` as `mutants-verdict-SYSTEM` with the same options |
| `mutants` | Needs all three, on Linux. Setup, then downloads `mutants-verdict-*` into `target/mutants/verdict` with `merge-multiple: true`, then `just mutants-verdict "$PLAN" "$PART" "$JUDGE"` with the three `needs.….result`. This is the required check |

- All of them check out the head of the pull request with its full history, as the other jobs do. `BASE` is the base SHA of the pull request. A Linux job that lists, tests or judges also has the sandbox step of the job `ci`, once that job has one.
- `mutants-plan` has `if: github.event_name == 'pull_request'`. On other events it is skipped, and `mutants-part` with it.
- `mutants-judge` and `mutants` have `if: ${{ always() && github.event_name == 'pull_request' }}`, and the last step of `mutants` has `if: ${{ always() }}`. A required job that is skipped [counts as passed](https://docs.github.com/en/actions/how-tos/write-workflows/choose-when-workflows-run/control-jobs-with-conditions), so it must run also when a job before it failed or someone cancelled the run. `mutants-judge` still runs then, so that the systems whose parts are complete show their survivors.
- The runner `mutants_test.sh` runs in the job `audit` on all three systems, as `just shell-case mutants`. Slice 1 moves the step there from the job `mutants`. So a planned part does not wait for it.
- The actions for uploading and downloading are pinned by their full commit hash, like `checkout`.
- GitHub shows the time of each job. 80 mutants reach the 300 minutes when they take 225 seconds each on average.
- The Reviewer compares the jobs with this section, because no test runs them.

## Shell suites as Rust tests

cargo-mutants runs only Cargo tests, and most of `crates/judge` works through Git, Cargo and files, which only the shell suites exercise. So `crates/judge/tests/shell_suites.rs` runs the runners `audit`, `red_first` and `mutants` from `tests/shell/` as Rust tests (owner decision, round 60 D9 amendment). The other suites test no code in `crates/judge`.

- One test per suite, named `NAME_suite_passes`. It runs `sh tests/shell/NAME_test.sh` at the root of the checkout and passes exactly when that exits 0.
- Linux only: the file compiles to no tests elsewhere, where the suites take minutes. CI runs all three suites on all three systems through `just shell-case`. So on Windows and macOS only Rust tests can catch a mutant in `crates/judge`. One that needs a shell suite survives there and turns the check red, until the suites run there too ([ADR-0028](../../docs/adr/0028-the-harness-is-the-safety-net.md#what-does-not-comply-yet)).
- The suite's stdout and stderr reach the test's own output, so a failure shows the failed case.
- The suites start Cargo, nextest and cargo-mutants themselves. Remove every variable whose name starts with `NEXTEST`, `RUST_` or `CARGO` from the suite's environment, except `CARGO_HOME`, so that the outer run does not steer the inner ones.
- A suite starts the Judge as `target/debug/judge` of its checkout. It must be the one built for this run, which `CARGO_BIN_EXE_judge` names. When that is another file, because the outer run sets `CARGO_TARGET_DIR` as red-first does, put a copy there first. The three tests run at the same time in separate processes, so replace the file in one step (copy to a name of its own, then rename).
- Red-first uses one target directory for many checkouts and deletes each checkout after use. So find the checkout from `CARGO_MANIFEST_DIR` at run time, never with `env!`, which would name the checkout that compiled the test.

## The triage files

`.config/mutants-triage/linux.txt`, `windows.txt` and `macos.txt`. A reason holds for one system only, so each system reads its own file and no other. The folder replaces `.config/mutants-triage.txt`, and every line of that file goes into each of the three when its reason holds there.

Plain lines. Each one is a survivor key, a tab and a non-blank reason:

```
crates/harness/src/cli.rs: replace Cli::verbose -> bool with false<TAB>equivalent: verbose only changes log volume, which tests do not observe
```

- The **survivor key** is a line of `missed.txt` or `timeout.txt` with its `:LINE:COLUMN` removed. `crates/harness/src/cli.rs:41:9: replace Cli::verbose -> bool with false` becomes `crates/harness/src/cli.rs: replace Cli::verbose -> bool with false`. Line numbers change with every edit, so they are not part of the key.
- Compare the entire normalized key literally. A triage key matching two or more current survivors is ambiguous and fails with the line number and matching locations. One reason can never discharge two of them. Use the complete location-bearing line as the key to disambiguate each collision, with exactly one match per survivor. Reject overlapping matches.
- A line without exactly one tab, with an empty key or a blank reason, or with a key that repeats an earlier line, is malformed: `mutants: triage line N malformed`, exit 1. An empty or missing file means no triage. A file that exists but cannot be read as UTF-8 text fails with `mutants: cannot read .config/mutants-triage/FILE: CAUSE` on stderr, exit 1, even when nothing survived.
- `.config/` is a protected path, so a triage line is a reviewed exception like a lint allowance (G15). The diff audit reports every change to these files as both `shadow-config` and `protected-path`.
- Trail of Bits (2026) warns that a test written only to kill a mutant can lock a real bug in as expected behaviour. A reason says why the survivor is acceptable: equivalent behaviour, an unobservable effect, or a deliberate fence. "Add a test later" is not a reason, and the reviewer rejects it.

## Output

In this order, on stdout unless it says otherwise:

1. The `not judged` lines.
2. Caught mutants without a failed test, with their failure.
3. For each timeout `mutants: only a hang noticed: NAME`, with the full location-bearing name, in the order of the list. They don't fail the check.
4. Every survivor without a triage line: `mutants: untriaged: KEY`, in the order of the list. A mutant that reached the tool's own limit gives `mutants: untriaged: KEY (stopped by the tool's time limit)`.
5. Success (no untriaged survivor): `pass mutants: C caught, T timeouts, U unviable, S triaged`, exit 0. When some mutants are not judged here, `, X not judged on SYSTEM` follows on the same line. C does not count the timeouts.
6. Otherwise `FAIL mutants: N untriaged survivors` on stderr, exit 1.

- A triage line that matches no survivor of this run is not an error. An in-diff run sees only part of the code.
- Usage errors: `mutants: expected one base revision`, exit 2, also for an unknown option or a wrong number of arguments after one. A Git failure: `mutants: git failed: COMMAND`, exit 2, where COMMAND is the Git command that failed, such as `merge-base`.

The script only passes its arguments and the pin file to the Judge, which runs every tool. It follows the shell rules of `pins.sh` and never hides a command's exit status inside a pipeline or `$(...)`.

## Library interface

Public in `crates/judge` for the Rust tests in `crates/judge/tests/`, like the [audit's parts](audit.spec.md#library-interface).

The script starts `judge mutants PINS ARG…`, with the arguments as they are. A test may start the Judge in the same way.

```rust
// judge::mutants
pub struct Survey { pub counts: BTreeMap<&'static str, usize>, pub missed: Vec<String>, pub limited: Vec<String>, pub unproven: Vec<String> }
pub fn survey(out: &Path, status: u8, version: &str) -> std::result::Result<Survey, String>
pub fn hangs(out: &Path) -> std::result::Result<Vec<String>, String>
pub fn key(line: &str) -> String
pub fn triage(text: &str, survivors: &[String]) -> std::result::Result<(Vec<String>, usize), String>
```

- `survey` reads one `mutants.out` folder for an exit status of 0, 2 or 3 and the pinned version. `counts` has the keys `caught`, `missed`, `timeout` and `unviable`, as the tool counts them. `missed` follows `missed.txt` and `limited` follows `timeout.txt`. `unproven` names the caught mutants without a failed test, in `outcomes.json` order. An error says which file or count is wrong, or that the exit status contradicts the results.
- `hangs` names the caught mutants that [only a hang noticed](#time-limits), in `outcomes.json` order. An error names the log that is missing or has no summary line.
- `key` gives the survivor key. A line without `:LINE:COLUMN: ` stays as it is.
- `triage` takes the triage file's text. It returns the keys of the untriaged survivors in the given order and the number of triaged ones. An error starts with `triage line N`, or names the overlapping lines.

```rust
// judge::probe
pub fn plant(source: &str, mutants: &[(usize, &serde_json::Value)]) -> std::result::Result<String, String>
pub fn named(output: &str) -> BTreeSet<usize>
```

- `plant` returns the source of one file with the [planted name](#where-the-name-goes) of each given mutant. The number is the mutant's place in the full list, and the slice follows the list. An error is the text after `FAIL mutants: `, `unknown kind of mutant: GENRE`, or `no place for mutant NAME` when the span is missing or outside the source.
- `named` returns the numbers of all planted names in the compiler's output.

```rust
// judge::parts
pub struct Whole { pub survey: Survey, pub hangs: Vec<String> }
pub fn split(run: &[serde_json::Value]) -> std::result::Result<Vec<String>, String>
pub fn combine(dir: &Path, run: &[serde_json::Value], not_built: &BTreeSet<String>, system: &str, head: &str, version: &str) -> std::result::Result<Whole, Vec<String>>
```

```rust
// judge::verdict
pub fn verdict(dir: &Path, head: &str, results: [&str; 3]) -> std::result::Result<usize, Vec<String>>
```

- `split` names all parts of one system as `PACKAGE/K/N`. An empty `run` gives `-/0/1`. An error is the text `N parts`, when there are more than 80.
- `combine` checks the folder of the parts and puts them together. `run` is the run list and `not_built` holds the names of all mutants that this system does not build. `combine` drops the results of `not_built`: `survey` in `Whole` then has no trace of them, also not in its counts. An error holds every REASON of its table, in order. An empty `run` gives four counts of 0.
- `verdict` checks the folder of the three systems. `results` are PLAN, PART and JUDGE. It returns the number of mutants, or every REASON of its table.

## Test conventions

- The runner is `tests/shell/mutants_test.sh`. Each case builds a fresh temporary repository and puts a fake `cargo` first on `PATH`. The fake appends the arguments of every call to a record. [Each slice](#what-each-slice-needs) says what it must answer.
- Invoke the real script via its absolute path from each fixture root. Mirror v27.1.0 JSON. The list and `mutants.json` are arrays of objects with a location-bearing `name`, `package`, `file`, `function`, `span`, `replacement`, `genre` and `diff`, for places that exist in the fixture's files. Outcomes have `cargo_mutants_version`, non-null `end_time`, `total_mutants`, `caught`, `missed`, `timeout`, `unviable`, `success` (zero) and `outcomes`. Baseline is `{"scenario":"Baseline","summary":"Success","log_path":"log/baseline.log","phase_results":[…]}`. Mutants use `{"scenario":{"Mutant":{"name":"…"}},"summary":"MissedMutant","log_path":"log/….log","phase_results":[…]}` or summary `CaughtMutant`, `Timeout` or `Unviable`. Each phase result is `{"phase":"Build","duration":1.5,"process_status":"Success","argv":["cargo"]}`. A process status is `"Success"`, `"Timeout"` or an object such as `{"Failure":100}`. Phases are `Build`, then `Test` when the build succeeded. The log of a caught mutant ends with a summary, `     Summary [   0.010s] 1 test run: 0 passed, 1 failed, 0 skipped` and `     Summary [ 600.010s] 1 test run: 0 passed, 1 timed out, 0 skipped`. Include these fields even in the fake. A fixture pin must agree with the tool. Use the project's pinned version from the script's own checkout.
- A case expects SYSTEM from `uname -s`. A code path for another system is tested through the library.
- A case about a wrong part or verdict starts from files that pass and changes one thing. It expects the REASON of the table, exit 1, and no `pass mutants` and no `untriaged` line.
- The real-tool cases run on all three systems from slice 3a on. A missing cargo-mutants fails the suite. Each uses a crate without dependencies and with few mutants, because on Linux this suite also runs again for each mutant in `crates/judge`.
- Lint, output and shell rules: those of [gate.spec.md](gate.spec.md)'s test conventions.

### Cases that stay

Each is a **control**: it passes before this change and after it. The messages stay, but for the package at the end of a baseline or tool error.

- `fixture_version_is_the_cargo_mutants_pin`
- `usage_needs_exactly_one_base_revision`
- `git_failure_names_the_command`
- `no_rust_changes_skip_cargo_mutants` (the fake records that it never ran)
- `diff_holds_only_rust_files`
- `diff_leaves_out_kani_proof_files` (new and changed ones, also with CRLF, and a diff that holds nothing else, which passes as no Rust changes. As controls, files with the line in second place, after a blank line, with other text on it, or with another condition stay in, and so does a file of M that gets the line only in HEAD, and a link whose target is named `#![cfg(kani)]`, in M or in HEAD)
- `git_settings_do_not_change_the_mutation_diff` (the recorded `pr.diff` is the same, byte for byte, under each of the repository's and the user's `diff.srcPrefix`, `diff.dstPrefix`, `diff.noprefix`, `diff.context`, `diff.renames`, `diff.algorithm`, `diff.suppressBlankEmpty` and `core.quotePath`, under `GIT_DIFF_OPTS`, `GIT_LITERAL_PATHSPECS`, `GIT_GLOB_PATHSPECS`, `GIT_NOGLOB_PATHSPECS` and `GIT_DIR`, and with a replaced file)
- `untriaged_survivor_fails_naming_it`
- `old_output_cannot_supply_a_missing_current_result`
- `no_mutants_to_filter_with_exit_zero_and_no_output_passes_as_zero`
- `missing_output_without_the_no_mutants_line_fails` (also: the line beside an output directory, and a nonzero exit with the line)
- `partial_or_inconsistent_outcomes_fail`
- `tool_errors_fail_even_with_clean_files` (1, 5, 6, 70 and unknown)
- `caught_without_a_failed_test_fails_naming_it` (codes 4, 101 and another nonzero code, a last phase other than `Test`, missing or empty phase results, several at once, and code 100 as the passing control)
- `timeout_exit_does_not_hide_a_miss`
- `baseline_failure_fails_even_with_no_survivors`
- `real_cargo_mutants_finds_the_one_surviving_mutant` (with this system's triage file from slice 3b on)

`range_without_commits_fails` (BASE is HEAD, and BASE is ahead of HEAD, with a commit without Rust changes as the passing control) is **red** and belongs to [ADR-0032](../../docs/adr/0032-recurring-findings-become-checks.md), not to a slice below.

### New and changed cases

**Red** fails on the code before its slice. **Control** passes before and after. Where a row names controls, they stand in the same case. The slices are those of [ADR-0035](../../docs/adr/0035-split-the-hosted-mutation-run.md#slices). Shell cases stand in `mutants_test.sh`, and Rust tests in the file that [the slice](#what-each-slice-needs) names.

| Slice | Case | What it shows | Kind | Mark |
|---|---|---|---|---|
| 1 | `setup_builds_cargo_mutants_on_macos_from_its_source` | the exact URL and build command, and the installed program. Replaces `setup_skips_cargo_mutants_on_macos_even_with_a_pin` | shell | red |
| 1 | `setup_fails_on_a_missing_macos_cargo_mutants_pin_after_earlier_downloads` | no command runs | shell | red |
| 1 | `setup_fails_when_the_macos_cargo_mutants_build_fails` | the command and the end of the log | shell | red |
| 1 | `setup_fails_when_the_macos_cargo_mutants_crate_has_no_cargo_lock` | no build runs | shell | red |
| 1 | `setup_rebuilds_cargo_mutants_on_macos_even_when_right_version_is_installed` | the build runs all the same | shell | red |
| 2 | `every_kind_of_mutant_gets_a_name_where_it_is` | `plant` for each row of the table: exact text, a body after characters of several bytes, two mutants at one place, attributes before an arm and a field, an arm with a leading `\|`, a field with and without comma and as a name alone | Rust | red |
| 2 | `unknown_kinds_and_places_are_refused` | another genre, a span outside the file, a missing span | Rust | red |
| 2 | `planted_names_are_read_from_the_compiler_output` | several on one line, `judge_probe_1_` beside `judge_probe_11_`, and none in other text | Rust | red |
| 2 | `real_compiler_names_exactly_what_it_builds` | the real compiler and a crate without dependencies: every kind of mutant once in code for this system and once behind an inline `cfg` for another. The rounds end in a successful build that holds exactly the second half. Also a body behind `#[cfg(not(debug_assertions))]` with `debug-assertions = false` in `[profile.test]`: it counts as built. So do a body behind `#[cfg(not(test))]` in `src/main.rs` of a package with a test in `tests/`, and one behind `#[cfg(test)]` | Rust | red |
| 3a | `each_package_runs_once_with_its_users_tests` | the exact arguments for a package with two users, one of them only through the other, and for a package without users. The packages follow the list. `RUN/not-built.toml` is `exclude_re = []` | shell | red |
| 3a | `list_errors_fail` | exit 1, 5, 6 and unknown, nothing on stdout without the exact log line, text that is not JSON, an empty array, an entry without `package`. No tool run follows | shell | red |
| 3a | `unreadable_packages_fail` | `metadata` with exit 101. No tool run follows | shell | red |
| 3a | `run_with_another_list_fails` | a mutant left out, one more, another order, and only `replacement` differs | shell | red |
| 3a | `empty_inventory_beside_an_output_directory_fails` | an empty array in `mutants.json`. This case and the next come from ADR-0032 | shell | red |
| 3a | `personal_mutants_settings_do_not_empty_the_run` | real tool, `.cargo/mutants.toml` with `exclude_globs = ["**"]`: the surviving mutant is still named | shell | red |
| 3a | `survivors_of_all_packages_are_judged_together` | survivors in two packages in the order of the list. A bad baseline in the second gives no verdict and names it | shell | red |
| 3a | `real_package_without_tests_is_judged_by_its_users` | real tool: package `os` without tests, `app` with a test of it. Its mutants are caught with status 100. Without a test in `app` the baseline fails | shell | red |
| 3b | `mutant_stopped_by_the_tool_is_a_survivor` | exit 3 with only such mutants fails and names them. A triage line covers one. Replaces `timeouts_and_unviable_mutants_pass` | shell | red |
| 3b | `unviable_mutants_pass` | the other half of that case | shell | control |
| 3b | `mutant_noticed_only_by_a_hang_passes_and_is_named` | T and C in the pass line. Controls: `1 failed, 1 timed out` is no timeout. A test's own line `    FAIL [` before the summary changes nothing | shell | red |
| 3b | `hangs_are_read_from_the_last_summary` | `hangs` on both kinds, on a log with an earlier summary in a test's output, and on several mutants in the order of `outcomes.json` | Rust | red |
| 3b | `limited_mutants_are_listed` | `survey` with exit 3: `limited` follows `timeout.txt`, and `missed` does not hold them | Rust | red |
| 3b | `missing_log_fails` | no log, no `log_path`, and a log without a summary line | shell | red |
| 3b | `triaged_survivor_passes_even_after_its_line_moves` | with this system's triage file, like the next four | shell | red |
| 3b | `ambiguous_triage_key_fails_until_locations_disambiguate_it` | as before | shell | red |
| 3b | `malformed_triage_lines_fail` | no tab, two tabs, blank reason, duplicate key | shell | red |
| 3b | `unreadable_triage_file_fails_even_without_survivors` | as before | shell | red |
| 3b | `stale_triage_line_is_not_an_error` | as before | shell | control |
| 3b | `triage_holds_for_its_own_system_only` | a line in the file of another system covers nothing. Control: the same line in this system's file does | shell | red |
| 4 | `code_of_another_system_is_named_and_left_out` | the lines for each file, `not-built.txt`, the exact line in `not-built.toml` for names with `<`, `\|\|`, `(` and `+`, and the pass line | shell | red |
| 4 | `nothing_built_here_passes_naming_it` | `pass mutants: 0 mutants, X not judged on SYSTEM`, no tool run | shell | red |
| 4 | `failed_build_without_a_name_fails` | the first round, a later round, and a name that is no longer in the copy | shell | red |
| 4 | `checkout_that_differs_from_head_fails` | a changed source file and a changed test file. Control: an untracked file | shell | red |
| 4 | `struct_field_that_is_not_built_is_run_but_not_judged` | named, in no count and no survivor, in a full run. With each of the results `caught`, `timeout` and `unviable` it fails | shell | red |
| 4 | `real_tool_leaves_out_exactly_what_is_not_built` | real tool and compiler: an inline `cfg` for another system, with a `StructField` behind it, beside a surviving mutant of this one. The first are named, the last is untriaged | shell | red |
| 5a | `split_gives_each_package_its_own_parts` | 0, 1, 80, 81 and 947 mutants give 1, 1, 1, 2 and 12 parts. Two packages. 6,400 mutants in one package pass and 6,401 fail | Rust | red |
| 5a | `plan_prints_the_exact_output_line` | and nothing in `GITHUB_OUTPUT` when it is unset | shell | red |
| 5a | `part_differs_from_the_full_run_only_in_its_share_and_folder` | the recorded arguments | shell | red |
| 5a | `part_with_survivors_is_complete_but_no_verdict` | exit 0 with misses, with a tool limit and with a caught mutant without a failed test, never `pass mutants`, also with a malformed triage file | shell | red |
| 5a | `failed_or_incomplete_part_leaves_no_part_json` | exit 4, 1 and 70, a missing list, no end time, a missing log, and a field that is not built here with the result `caught` | shell | red |
| 5a | `part_never_uses_a_folder_that_exists` | exit 2, and the folder is unchanged | shell | red |
| 5a | `wrong_part_names_are_refused` | `app/10/10`, `app/1`, `app/a/2`, `app/1/0`, `app/01/10`, `../0/1`, `/0/1` and an empty text are usage errors. `app/0/3` in a split of 2 and `other/0/1` are no part of this run. No folder is made | shell | red |
| 5a | `pinned_tool_splits_the_list_as_the_judge_does` | real tool: at least 5 mutants in one package, with a field that is not built here among them. The `mutants.json` of each of 3 shares is the places K, K+3 and so on of the run list | shell | red |
| 5b | `parts_give_the_verdict_of_the_full_run` | the same outcomes in one run and in parts give the same exit status and the same output, but for the log tail: a pass, survivors in several parts and packages, a tool limit, hangs, triaged survivors, a triage line that matches nothing, caught without a failed test, not judged code, and a field that is not built here | shell | red |
| 5b | `verdict_file_is_written_only_after_a_pass` | its exact content, and none after a survivor or a fault | shell | red |
| 5b | `triage_key_that_is_ambiguous_only_across_parts_fails` | control: it passes with the two full locations as keys | shell | red |
| 5b | `nothing_to_test_still_needs_its_one_part` | no Rust changes, 0 mutants, and nothing built here: passes with `-/0/1`, fails without it and with a `mutants.out/` in it | shell | red |
| 5b | `missing_part_fails_naming_it` | the first, the last, a folder without `part.json`, and no folder at all | Rust | red |
| 5b | `extra_part_or_file_fails_naming_it` | a folder N, a folder `01`, another package and a file | Rust | red |
| 5b | `part_of_another_commit_fails` | another `head` | Rust | red |
| 5b | `part_with_another_share_fails` | two parts in each other's folders, a mutant left out, there twice or moved to another part with matching outcomes and counts, and only `replacement` differs | Rust | red |
| 5b | `malformed_part_json_fails` | no JSON, a missing, an extra and a repeated field, a number as text | Rust | red |
| 5b | `part_with_inconsistent_outcomes_fails` | another tool version, no end time, a missing outcome, a failed baseline, a list that disagrees, a missing log, a `status` that contradicts, and 1 or 4 as `status` | Rust | red |
| 5b | `field_that_is_not_built_leaves_no_trace_in_the_whole` | the result `missed` is in no count and no list. `caught` gives the REASON with its name and system | Rust | red |
| 5b | `every_faulty_part_is_named_at_once` | in the order of the table | Rust | red |
| 5b | `mutants_with_the_same_name_count_each` | in two parts | Rust | red |
| 6 | `jobs_that_did_not_succeed_fail_with_complete_files` | each of PLAN, PART and JUDGE with `failure`, `cancelled`, `skipped`, an empty text and `Success` | Rust | red |
| 6 | `system_without_a_verdict_fails` | each of the three missing, and no folder | Rust | red |
| 6 | `extra_or_malformed_verdict_fails` | a fourth file, no JSON, a missing, an extra and a repeated field, Linux's file as `macOS.json`, a mutant only in `not_judged` | Rust | red |
| 6 | `verdict_of_another_commit_or_list_fails` | `head`, one name more, and the same name once more | Rust | red |
| 6 | `mutant_judged_on_no_system_fails_naming_it` | controls: not judged on two systems passes, and so do three empty lists | Rust | red |
| 6 | `verdict_prints_every_fault_and_the_exit_status` | starts `judge mutants PINS --verdict …` in a small repository: the lines on stdout and stderr, exit 1, and the pass line with exit 0 | Rust | red |

From slice 3a on, `RUN/not-built.toml` exists with an empty array. Slice 4 fills it.

From slice 3a on, the tool also runs with all arguments of [step 5](#what-it-runs). Until slice 3b a mutant in `timeout.txt` still counts as detected, as today, and the old triage file is read.

### What each slice needs

A Tester sees this spec and the interface, not the code. So the first commit of a slice brings its **interface**: the new public types and functions, with bodies that only fail. A function that returns a `Result` gives the error `not built yet`, `named` gives an empty set, and `limited` stays empty. Then the tests compile, and a red one fails for its own reason. A test of an error therefore compares the whole text.

| Slice | Interface before the tests | Test files | What the fake `cargo` must do |
|---|---|---|---|
| 1 | none | `setup_test.sh` | The `cargo` that the fake rustup-init installs also answers `install` with the eight exact words of [step 14](setup.spec.md#what-setup-does-in-this-order), puts a fake `cargo-mutants` into `built/bin`, and can fail. The fixture archive holds `cargo-mutants-V/` with `Cargo.toml`, with or without `Cargo.lock` |
| 2 | `judge::probe` with `plant` and `named` | `crates/judge/tests/probe.rs` | nothing. One test runs the real `cargo check` with the exact words of [step 3](#what-this-system-does-not-build) |
| 3a | none | `mutants_test.sh` | see below |
| 3b | `Survey::limited` and `hangs` | `mutants_test.sh`, `crates/judge/tests/mutants.rs` | also write a log for each outcome, with a summary line for a caught mutant |
| 4 | none. It uses `plant` and `named` | `mutants_test.sh` | also answer `check`, and leave out what the config file excludes |
| 5a | `judge::parts` and `judge::verdict` whole, and the words `--plan`, `--part`, `--combine` and `--verdict`, which end with `mutants: not built yet`, exit 2 | `mutants_test.sh`, `crates/judge/tests/parts.rs` | also write only one share |
| 5b | from 5a | `mutants_test.sh`, `crates/judge/tests/parts.rs` | nothing new. The Rust tests write the folder of the parts themselves |
| 6 | from 5a | `crates/judge/tests/verdict.rs` | nothing. The tests write the files of the three systems themselves |

The fake `cargo` of `mutants_test.sh` tells its calls apart by their words. From slice 3a on:

- `mutants` with `--list` prints the chosen full list, with a chosen log and exit status. When a case chooses no list, it is all mutants of the chosen runs.
- `metadata` prints the chosen packages and their dependencies: `workspace_members`, `packages` with `id` and `name`, and `resolve.nodes` with `id` and `deps[].pkg`. By default that is the fixture's one package without users.
- `mutants` with `--package` writes the chosen inventory, outcome JSON, logs and four result lists for that package under the `--output` folder, and exits with a chosen status.
- `mutants` without both is the old command, so that the controls pass before the slice too. It writes the inventory of the one package.

From slice 4 on, it also does this. Until a case chooses otherwise, everything is built.

- `check` looks for planted names in the `.rs` files of its working directory. For each name that the case calls built it prints an error line with `error[E0425]: cannot find value NAME in this scope`, the name in backticks, and exits 101. When none of those is left, it exits 0. A case can also choose a failure without a name.
- `mutants --package` leaves out what the file after `--config` excludes, except entries of the genre `StructField`, as the pinned tool does. The fake need not read regular expressions: the case gives it the expected content of that file, and the fake exits 1 when the file differs.

From slice 5a on, `--shard K/N` keeps the places K, K+N and so on of what is left then.
