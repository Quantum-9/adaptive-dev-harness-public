# 35. Each system judges its own mutants, and GitHub does it in parts

Date: 2026-12-26
Status: Proposed
Extends: ADR-0002 The second supervised Judge session, ADR-0025 Mutation testing judges each operating system on its own

## Context

Two things stop pull request #15 from getting an honest mutation verdict.

- **Time.** GitHub stops a hosted job after [6 hours](https://docs.github.com/en/actions/reference/limits). The 1,093 mutants reached that limit. They were tested steadily and none hung, but the job ended without a verdict.
- **The wrong system.** Only Linux judges. 216 of the mutants are in files that only Windows builds, so no test there can notice them. An earlier full run counted 148 of them as missed, and refused 123 in `harness-os`, because that package has no tests of its own.

The reviewer of record decided on 26 December 2026: [ADR-0025](0025-mutation-testing-on-every-system.md) goes before #15, but only the part that #15 needs for an honest verdict on Linux, Windows and macOS. The rest stays in M0, after the critical path. There are no exclusions, and code that a system does not build is named, never passed silently.

## Decision

The exact rules stand in the [mutation spec](../../tests/shell/mutants.spec.md).

1. **One command gives the verdict of one system.** `just mutants BASE` judges every mutant that this computer's system builds, as [ADR-0028](0028-the-harness-is-the-safety-net.md) demands. It is never split and needs no GitHub.
2. **The compiler decides for each mutant what a system builds.** The check copies HEAD and puts a name that exists nowhere at the place of every mutant. The compiler complains about each one that it reads. Those are taken out, and the build runs again. The last, successful build proves that this system does not read the places that still hold a name. It uses the settings of the test build.
3. **Code that a system does not build is named and not judged there.** On GitHub a mutant that no system builds fails the check.
4. **The tests of a package and of everything that uses it judge its mutants.** So `harness` judges `harness-os`. The tool runs once for each package, and its baseline runs exactly the same tests.
5. **No time limit can hide a missed mutant.** nextest ends a hanging test after 600 seconds, before the tool's own limit of at least 3,000 seconds. If the tool's limit is reached all the same, the mutant is a survivor.
6. **On GitHub each system's run is split into parts of at most 80 mutants.** A part is never a verdict. A job on the same system makes the list again, trusts no other job for it, demands that every part holds exactly its share, and judges all parts together. The required check `mutants` then needs a pass from all three systems.

## What of ADR-0025 is built now, and what later

Later means in M0, after the critical path. "Today" is the check on Linux before this change.

| Point of ADR-0025 | When | What an honest reader must know until the rest is built |
|---|---|---|
| 1. Each system judges itself | now | Each has its own tests, parts and verdict |
| 2. The compiler says what a system builds | now, for each mutant | |
| 3. A file belongs to one system as a whole | later | #15 has many inline `cfg`s, and forbidding them needs a large change to its code. The verdict does not depend on it, because point 2 works for each mutant and not for each file. On Windows it found 102 mutants behind inline `cfg`s |
| 4. Code that is not built is named | now | One line for each file with counts, and a file with all names |
| 5. No exclusions, a reason names its systems | now | One triage file for each system. No new line is needed for code of another system |
| 6. A timeout is caught and listed | now | Each mutant that only a hang noticed is named. The tool's own limit no longer counts as caught at all, which is stricter than the point |
| 6. On terminate and kill paths only a failed assertion counts | later | A planted bug that breaks a kill can make a test hang, and that still counts as caught. **This is no proof that a test checks the kill.** Today has the same gap and does not even name these mutants. For #15 the Reviewer must read the list for `harness-os`, `process_group`, `sandbox`, `sandbox_init`, `containment`, `supervisor`, `lifecycle` and `native_launch`, and ask for an assertion where one is missing |
| 7. Hand-made planted bugs | later | The tool changes no constants, flags or lists. A wrong flag for the Job or the process group can survive unseen, as today. A pass says nothing about it |
| 8. A package without tests fails | now | It fails at the baseline, when neither the package nor a user of it has a test |

**None of the later points allows a false pass that today's check does not have.** A point that does was moved to "now": without the last row of the final check, code that no system builds would slip through, where today it counts as missed. The same holds for the time limit: in a part without a slow package, the old rule would have turned missed mutants into detected ones.

The draft on the branch `strict-4` has more, which also comes later: triage of code that is no longer built, rules for macros and for files that are read into the source, `--skip-calls-defaults=false`, and a demand that every package has a test of its own.

## What binds the parts to one run

The commit, the tool's version, and the part's exact share of the full list with the text of each planted change. An old, mixed-up or incomplete result fails on one of them. GitHub's download adds that the files come from the same workflow run. A part that passed stays valid when someone repeats only the failed ones. The base and the part's number need no field of their own, because another base or place gives another share.

This does not stop code that forges a result on purpose. Every part runs the change's own tests, and they can write any file on that runner. That was already so in the single job. The reviewer of the diff is the check there.

## What was tried

All with the pin, v27.1.0, on Windows. Linux and macOS have not been tried.

- **The code of #15, for point 2.** Windows builds 760 of the 1,093 mutants. The other 333 are the 231 in the five files that only Linux builds, and 102 behind inline `cfg`s in shared files. Three builds were enough and took about a minute together, dependencies included, with exactly the command of the spec. In a copy with missing files the last build failed, and the check ended red instead of guessing.
- **A small crate with every kind of mutant,** half of them for another system: exactly that half was found.
- **`--package os --cargo-arg=--package=app`:** the baseline and each mutant run the tests of both. The form in `strict-4`, `--test-package`, fails at the baseline for `harness-os`, because [the baseline ignores it](https://github.com/sourcefrog/cargo-mutants/blob/v27.1.0/src/lab.rs#L179-L191).
- **A hang** that nextest ends is recorded as caught with exit status 100. Only the log shows that it was a hang, and nextest's own summary says so exactly: `1 timed out`, or `1 failed, 1 timed out`.
- **`cargo check --profile test`** does not read `cfg(not(test))` code in a program, although the test run builds it. Without that profile, `cfg(not(debug_assertions))` code can be missed. A profile that inherits from `test` reads both.
- **A deleted field** can't be left out: v27.1.0 adds this kind [without asking `exclude_re`](https://github.com/sourcefrog/cargo-mutants/blob/v27.1.0/src/visit.rs#L747). Fields behind an inline `cfg` for another system were tested and came out as missed. #15 has 13 mutants of this kind. All are built on Windows, 12 on Linux and none on macOS, by the `cfg` lines.

Read in the source:

- The list has a fixed order: [package by package, file by file](https://github.com/sourcefrog/cargo-mutants/blob/v27.1.0/src/visit.rs#L61-L128). The share is taken [after the diff filter](https://github.com/sourcefrog/cargo-mutants/blob/v27.1.0/src/main.rs#L596-L611), and `--list` writes [the same JSON](https://github.com/sourcefrog/cargo-mutants/blob/v27.1.0/src/list.rs#L67-L73) as a run.
- [`round-robin`](https://github.com/sourcefrog/cargo-mutants/blob/v27.1.0/src/shard.rs#L54-L82) gives mutant `i` to part `i % N`. So the parts are disjoint and complete, and none is empty while N is not above the number of mutants. The default, `slice`, can leave parts empty.

## Time on GitHub

An estimate for #15, not a measurement. Known are the 6 hours for fewer than 1,093 mutants on Linux, so at least 20 seconds each, and the 760 on Windows.

| System | Judged mutants | Parts | Assumed for each mutant | Machine hours |
|---|---|---|---|---|
| Linux | about 850 | 12 | 25 s | 6 |
| Windows | 760 | 12 | 50 s | 11 |
| macOS | about 100 | 3 | 60 s | 2 |
| Setup, build and baseline of 27 parts | | | 12 min for each part | 5 |

That is 24 machine hours. Each mutant that hangs adds about 10 minutes, so 50 of them add 8 hours. The free plan runs 20 jobs at once, 5 of them on macOS. With 16 slots for parts this gives 1.5 to 2 hours, plus about 15 minutes each for the plan and for the judgement: **about 2 to 2.5 hours,** and about 3 when many mutants hang.

To stay below three hours:

- 80 mutants a part, so that the slowest part takes about 80 minutes on Windows and one with several hangs about two hours.
- 16 parts at once. The other jobs of the pull request are mostly done when the parts start.
- GitHub shows the time of each job. When the slowest part takes more than 120 minutes, lower the 80 in a reviewed change.
- If hangs cost most of the time, let nextest stop the other tests as soon as one fails. That is not built now, because nobody has measured it.

## What is reused from `strict-4`

It is a draft of about 5,500 changed lines that was never reviewed. The reused code gets the same review as new code.

| Reused | Lines | Change |
|---|---|---|
| `scripts/setup.sh`, the macOS build from source, and its pin | 21 | none, it applies as it is |
| The cases for it in `setup_test.sh` and `setup.spec.md` | 75 | by hand, because both files changed since |
| `workspace.rs`: `Refusal`, `refuse`, `text`, `Tool` | 50 | `build` goes away |
| `workspace.rs`: `Package`, `list`, `reaching`, `packages` | 65 | `folder` goes away |
| `mutation.rs`: `plant`, `mutate`, `fail` | 60 | other arguments, no list of built files |

Not used: `systems.rs`, `hunks.rs`, `macros.rs`, `evidence.rs`, `faults.rs`, and in `workspace.rs` `build` and `without_test`. The planted names replace the first two. New are the planted names, the list and its comparison, the parts, the final check and the workflow.

## Slices

Each is one pull request and is reviewed alone. Lines are changed lines with tests, estimated. The [spec](../../tests/shell/mutants.spec.md#what-each-slice-needs) names the cases of each slice, the interface that comes first, and what the stand-in for `cargo` must do.

| # | Slice | Lines | Files |
|---|---|---|---|
| 1 | Tool on macOS. The job `audit` runs `just shell-case mutants` on all three systems | 110 | `scripts/setup.sh`, `.config/pins.txt`, `setup_test.sh`, `ci.yml` |
| 2 | `judge::probe` | 330 | `src/probe.rs`, `src/lib.rs`, `tests/probe.rs` |
| 3a | The list, one run for each package, its share, survivors of all packages together | 350 | `src/mutants.rs`, new `src/mutants/workspace.rs`, `scripts/mutants.sh`, `mutants_test.sh` |
| 3b | Time limits, hangs, one triage file for each system | 290 | `src/mutants.rs`, `tests/mutants.rs`, `mutants_test.sh`, `.config/mutants-triage/` |
| 4 | What this system does not build | 310 | `src/mutants.rs`, new `src/mutants/built.rs`, `mutants_test.sh` |
| 5a | `split`, `--plan`, `--part`, and the real tool's split | 290 | `src/lib.rs`, `src/mutants.rs`, new `src/parts.rs` and `tests/parts.rs`, `src/verdict.rs` as interface, `mutants_test.sh` |
| 5b | `--combine` and the verdict file | 330 | `src/parts.rs`, `tests/parts.rs`, `mutants_test.sh` |
| 6 | Final check and jobs, with the wording of `docs/rust.md`, ADR-0028 and ADR-0025 | 300 | `src/verdict.rs`, new `tests/verdict.rs`, `ci.yml`, `justfile`, the three documents |

`src/` and `tests/` without a folder in front are those of `crates/judge`. The `*_test.sh` files are in `tests/shell/`.

**That is about 2,310 lines, not below 1,200.** More than half are tests. Every way in which a part, a system or a build can be missing or wrong needs its red case, and three systems need the plan and the final check on top of the split. Leaving out slices 5a and 5b saves 620 lines, but then no system finishes #15 within 6 hours. Leaving out slices 2 and 4 saves 640 lines, but then each system fails for the code of the others.

**At the same time.** These slices touch different files, so different people can work on them at once:

- Slice 1 beside 2, 3a, 3b, 4, 5a and 5b. Only slice 6 changes `ci.yml` too, so it comes after 1.
- Slice 2 beside 3a and 3b. It must be done before 4.
- Slice 6 beside 5b, once 5a is merged. It is merged after 5b, because its jobs call `--combine`.

The rest is one line: 3a, 3b, 4, 5a, 5b. They all change `mutants_test.sh`, and most of them `src/mutants.rs`. So the shortest way is 3a with 1 and 2 beside it, then 3b, 4, 5a, and at the end 5b with 6 beside it.

Slices 1 to 5b are judged by the single job on Linux, which must stay below 6 hours. Each mutant there that no Rust test catches runs the shell suites. So the spec gives `probe`, `split`, `combine` and `verdict` Rust tests. Slice 6 switches the three systems on.

## Considered options

- **Compare the list with the compiler's list of source files,** as ADR-0025 says and `strict-4` does. Rejected for now: it works for whole files only, so the 102 mutants behind inline `cfg`s on Windows alone would count as missed until #15 is rewritten.
- **Leave a field that is not built here in the judged list.** Rejected: no test can notice it, so #15 could never pass on Linux or macOS. Now it runs, its result must be `missed`, and it is named as not judged. This hides no mutant that is built here, because only the compiler decides that, and the result can only add a fault.
- **Test everything and ask the compiler only about the survivors.** Rejected: about 23 more machine hours for #15, 16 of them on macOS.
- **Read the `cfg` text.** Rejected: that is a guess, and ADR-0025 forbids it.
- **Only raise the minimum time limit and refuse a part whose baseline takes more than 600 seconds.** That closes the gap that the review of the first draft found: a part without a slow package had a lower limit, and a missed mutant counted as detected. Rejected as the only guard, because the limit still decides then. Now each part of a package has the same baseline tests as the full run, and reaching the tool's limit never counts as caught. A slow machine can turn a verdict red, never green, and the check on 600 seconds is not needed. The higher minimum stays, so that a hang ends by nextest's limit and counts the same everywhere.
- **Keep the tool's 20 seconds for hanging mutants, which is faster.** Rejected: that is the gap above. A hang now costs up to 10 minutes instead of about one.
- **Each part judges itself.** Rejected: no part sees an ambiguous triage key across parts, and a person would collect survivors from many logs.
- **One final job on Linux judges all parts of all systems.** Rejected: it can't ask the compilers of the other systems what they build, so it would have to trust the parts.
- **`slice`,** which may build faster because neighbours stay together. Rejected for the empty parts, and because one slow file would fill one part.
- **One baseline for all parts, with `--baseline=skip`.** Rejected: each part must show that the unchanged code passes on its own runner.
- **No job when there is nothing to test.** Rejected: then a skipped part could be right or wrong.

## Consequences

- **#15 will probably be red at first.** The missed mutants in Linux code still need tests, and nobody has seen the misses on Windows and macOS yet.
- **Judge changes need Rust tests on every system.** The shell suites run as Rust tests on Linux only, so a mutant that only they catch survives on Windows and macOS. This also holds for the 19 mutants in `identity.rs` in #15, and for each later change to the Judge. The check is then red, not silent.
- A checkout with changes that are not committed is refused. Before, the tool tested it although the list described HEAD.
- `just mutants` takes longer: a build of the copy, and up to 10 minutes for each mutant that hangs.
- Each pull request gets more jobs, at least 3 plans, 3 parts, 3 judgements and the final check, also without Rust changes. With more baselines, one flaky test fails the check more often. Only that job has to run again. The flaky test is the fault to fix.
- Code that the tool plants nothing in stays unseen, as today: macros, `unsafe fn`, constants and flags.
- Setup on macOS builds the tool from source each time, which takes minutes.
- The names of mutants that only a hang noticed stand in the three `mutants-judge` jobs, not in the final one. The Reviewer opens those.
- A part that is cut off still uploads its logs, which show how far it got.
