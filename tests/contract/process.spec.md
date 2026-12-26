# Spec: process control, one outcome contract for every system

[ADR 0029](../../docs/adr/0029-one-outcome-contract-for-every-system.md) sets the rules. This page says what must be true after each case, on Linux, Windows and macOS. It never says how. One suite runs these cases against the real code of the system it runs on.

A **run** is one program that the Harness started, with everything it started in turn. The **controller** is the Harness process that started it. **Alive** means that the operating system still executes the process. A process that has ended but was not collected yet is not alive.

## Descendants

Each system declares one of these, and the suite proves it with cases 3 to 5:

- `Contained`: a program may start others, and each clause below holds for all of them. Linux and Windows declare this.
- `Forbidden`: starting another program fails, and the program that tried it can see the failure. macOS declares this (ADR 0023, which comes with the macOS controller). Then cases 3 to 5 prove the refusal, and that the first program still ends as in cases 1 and 2.

## How a run ended

`Ending` is a closed type with three values. ADR-0032 has the decision and the lint rules. A **raw number** is the status that the system returns. Only the constructor of the type sees it, and only there may `success()` or `code()` stand. All other shipped code matches on the values. The code in `Exited` and the signal in `Killed` are not raw: the value already says what they mean.

| Value | Meaning |
|---|---|
| `Exited(code)` | The first program ended by itself with this code. |
| `Killed(signal)` | A signal ended the first program, and we did not stop the run. Only on Linux and macOS. |
| `Stopped` | We stopped the run while a process of it was alive, whatever the first program did or reported. |

A signal is never reported as a code such as `128+n`. When the system or the launcher can't tell how the program ended, that is an error and none of the three values. A program that can't be executed is an error of the start, never `Exited(127)`.

## Clauses

| Case | Name | What must be true |
|---|---|---|
| 1. Normal exit | `normal_exit` | The controller reports `Exited` with the code of the program, for 0, 1 and 101, and no process of the run is alive. |
| 2. A program that ignores the polite stop | `stubborn_child` | When stop returns success, it reports `Stopped`, and no process of the run is alive. Stop returns within the grace period plus 3 seconds. |
| 3. A grandchild | `grandchild` | As case 2, when a program that ignores the polite stop started another one that ignores it too. |
| 4. An orphan | `orphan` | The first program ends with code 0 and leaves another one alive. The controller does not report the run as ended while that one is alive. After a stop with success, it is not alive, and the report is `Stopped`. |
| 5. An attempt to leave | `leaver` | As case 2, when a program moved itself out of reach before: a new session and process group on Linux and macOS, and a start with breakaway from the Job on Windows. When the system refuses the attempt, that is proof too, and the suite says which of the two happened. |
| 6. Stop after the exit | `stop_after_exit` | Stop returns success and reports how the program had ended before. It ends no process outside the run. A process that the test started beside it is still alive. |
| 7. A crash of the controller | `controller_crash` | When the controller is killed without warning, no process of the run is alive 3 seconds later. |
| 8. A second reservation | `second_reservation` | While a reservation is held, a second one for the same place is refused and starts nothing. The first run goes on. |
| 9. Killed by a signal | `killed_by_signal` | A program that ends itself with signal 9 is reported as `Killed(9)`, one with signal 6 as `Killed(6)`. A program that exits with 137 is reported as `Exited(137)`. No process of the run is alive. |
| 10. A group signal that the program outlives | `outlived_group_signal` | A program that ignores `TERM`, sends it to its whole process group and then exits is reported as `Exited` with its code, for 0 and 1. The signal ends another process of that group, so it did arrive. No process of the run is alive. |
| 11. Killed with its group | `killed_with_its_group` | A program that sends signal 9 to its whole process group is reported as `Killed(9)`. No process of the run is alive. The case starts 20 runs, because a race can hide the fault in a single one. |

When stop cannot prove that every process is gone, it returns an error and never success.

What a run wrote into a Git folder or a home never starts a program later: on every system the Harness follows the rule for [Git after untrusted code](linux-sandbox.spec.md#git-after-untrusted-code).

## What the end of a check means

A Judge starts a check, for example Rustfmt, and turns its end into a verdict. Exit code 1 rejects only with positive evidence: the formatter's `Diff in `. For the inner Judge the output begins with it. For the reference Judge one line begins with it and another with `FAIL fmt:`. Every other end is inconclusive. It blocks, and it never counts as a rejection.

| The check | Verdict | Attempt afterwards |
|---|---|---|
| `Exited(0)` | accepted | goes on |
| `Exited(1)` with a diff | rejected | `failed`, `judge-rejection` |
| `Exited(1)` without a diff | inconclusive | `claimed`, `indeterminate` |
| `Exited(101)` | inconclusive | `claimed`, `indeterminate` |
| `Exited` with any other code | inconclusive | `claimed`, `indeterminate` |
| `Killed`, on Linux and macOS | inconclusive | `claimed`, `indeterminate` |
| `Stopped`, on every system | inconclusive | `claimed`, the reason of the limit that ended it |

What `stop` returns is never a verdict: the limit has won by then, and the first cause stands (ADR-0017). An output of the reference Judge over 1 MiB is inconclusive, whatever it holds, unless the check ended with `Exited(0)`.

For the last four rows the check first writes what a rejection needs, so that the output alone can't decide. Every row holds for both Judges. The rows run through `harness run`, with a stand-in for the check, as in the [deadline proof](../../docs/adr/0017-whole-run-deadline.md#public-acceptance-contract). For `Stopped` the stand-in writes the diff and then runs past the command limit. On macOS they start with the macOS controller.

## The shared interface

The suite uses only this, and it is the path that the Harness itself uses for the Engine. Each system implements it. The rules of the contract stay in shared code.

```rust
// crate::containment, in crates/harness
pub(crate) enum Descendants { Contained, Forbidden }
pub(crate) const DESCENDANTS: Descendants;
pub(crate) struct Request<'a> { pub program: &'a Path, pub arguments: &'a [OsString], pub folder: &'a Path, pub stop: &'a Path }
pub(crate) enum Ending { Exited(u32), Killed(i32), Stopped } // derives Debug, Clone, Copy, Eq, PartialEq
pub(crate) struct Run;
impl Run {
    pub(crate) fn start(request: &Request<'_>, place: Arc<Reservation>, limit: Instant) -> io::Result<Self>;
    pub(crate) fn ended(&self) -> io::Result<Option<Ending>>;
    pub(crate) fn stop(self, grace: Duration) -> io::Result<Ending>;
}
```

- `start` uses `folder` for the private folders of the program, and `limit` is the time after which it must not start any more. `place` is the reservation that the run holds until its end.
- `ended` says how the first program ended once no process of the run is alive, and `None` before. It never gives `Stopped`.
- `stop` asks politely by creating the file `stop`, waits for `grace`, then ends every process of the run, and proves it. It gives `Stopped` when a process of the run was alive at the call, and otherwise what `ended` gives.
- A reservation comes from `Reservation::open(folder: &Path) -> io::Result<(Reservation, bool)>`, where the flag says that the place was never used before. The Harness calls `acquire`, which checks the pinned programs and then calls `open`. The suite needs no pinned build, so it runs with every `just check`. On Linux it needs the [sandbox](linux-sandbox.spec.md), and without one it fails with the message of the preflight.

## The test process and the observer

The suite starts its own test program, never an Engine. What it does comes from its arguments. Each test process opens its own file, takes an exclusive lock on it ([`std::fs::File::lock`](https://doc.rust-lang.org/std/fs/struct.File.html#method.lock)), then writes its process number into a second file and keeps the lock until it ends. It never passes the lock on: the file is closed in every program it starts, as Rust does by default.

**One observer for all systems.** It waits, with a limit, until it can take the lock. Only then is the process gone. It never asks the process table and never uses a process number, because the system can give that number to another process.

## Guards against a false pass

Each case that ends a process does this, in this order:

1. **Alive first.** The observer cannot take the lock of each process. For the cases that ignore the polite stop, the process also reports that it saw the stop file and goes on, and its lock is still held after that.
2. **A control without the end.** The same run, where the test asks politely and never calls `stop`: at the deadline of the case every process is still alive. So nothing else ends it.
3. **Look while the controller lives.** The observer finds the process gone while the controller is alive, and on Windows while it still holds the handle of the Job. So kill-on-close, a parent-death signal or `--die-with-parent` cannot hide a stop that does nothing. A handle that `stop` itself closes does not count: the suite keeps a second one.
4. **A limit for every wait.** A wait that reaches it fails the case with an assertion that names the process. A case never hangs, because a hang does not count as a caught fault ([ADR 0025](../../docs/adr/0025-mutation-testing-on-every-system.md)).

Case 7 has its own test: the controller is a second process that the test kills. It is the only case in which the death of the controller may end the run.

The suite cleans up after itself, also when a case fails: no test process survives it.

## Which cases ran

`tests/contract/process.cases` is the master list, one NAME from the table on each line. The suite has one test for each name, and no other tests. The test `every_case_ran_or_has_a_reason` compares the list with the tests that this system compiles. A case that a system cannot run stands in `tests/contract/process.SYSTEM.missing` as `NAME: REASON`, and the test prints it. Today these are `killed_by_signal`, `outlived_group_signal` and `killed_with_its_group` in `process.windows.missing`, because Windows has no signals. A missing case without a reason, a reason for a case that exists, and an unknown name each fail the test.

`tests/contract/` is a protected path. Only a Tester changes it.
