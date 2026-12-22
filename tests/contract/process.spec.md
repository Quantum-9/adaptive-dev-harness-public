# Spec: process control, one outcome contract for every system

[ADR 0029](../../docs/adr/0029-one-outcome-contract-for-every-system.md) sets the rules. This page says what must be true after each case, on Linux, Windows and macOS. It never says how. One suite runs these cases against the real code of the system it runs on.

A **run** is one program that the Harness started, with everything it started in turn. The **controller** is the Harness process that started it. **Alive** means that the operating system still executes the process. A process that has ended but was not collected yet is not alive.

## Descendants

Each system declares one of these, and the suite proves it with cases 3 to 5:

- `Contained`: a program may start others, and each clause below holds for all of them. Linux and Windows declare this.
- `Forbidden`: starting another program fails, and the program that tried it can see the failure. macOS declares this ([ADR 0023](../../docs/adr/0023-macos-controller-for-m0.md)). Then cases 3 to 5 prove the refusal, and that the first program still ends as in cases 1 and 2.

## Clauses

| Case | Name | What must be true |
|---|---|---|
| 1. Normal exit | `normal_exit` | The controller reports the exit code of the program, and no process of the run is alive. |
| 2. A program that ignores the polite stop | `stubborn_child` | When stop returns success, no process of the run is alive. Stop returns within the grace period plus 3 seconds. |
| 3. A grandchild | `grandchild` | As case 2, when a program that ignores the polite stop started another one that ignores it too. |
| 4. An orphan | `orphan` | The first program ends with code 0 and leaves another one alive. The controller does not report the run as ended while that one is alive. After a stop with success, it is not alive. |
| 5. An attempt to leave | `leaver` | As case 2, when a program moved itself out of reach before: a new session and process group on Linux and macOS, and a start with breakaway from the Job on Windows. When the system refuses the attempt, that is proof too, and the suite says which of the two happened. |
| 6. Stop after the exit | `stop_after_exit` | Stop returns success, and it ends no process outside the run. A process that the test started beside it is still alive. |
| 7. A crash of the controller | `controller_crash` | When the controller is killed without warning, no process of the run is alive 3 seconds later. |
| 8. A second reservation | `second_reservation` | While a reservation is held, a second one for the same place is refused and starts nothing. The first run goes on. |

When stop cannot prove that every process is gone, it returns an error and never success.

## The shared interface

The suite uses only this, and it is the path that the Harness itself uses for the Engine. Each system implements it. The rules of the contract stay in shared code.

```rust
// crate::containment, in crates/harness
pub(crate) enum Descendants { Contained, Forbidden }
pub(crate) const DESCENDANTS: Descendants;
pub(crate) struct Request<'a> { pub program: &'a Path, pub arguments: &'a [OsString], pub folder: &'a Path, pub stop: &'a Path }
pub(crate) struct Run;
impl Run {
    pub(crate) fn start(request: &Request<'_>, place: Arc<Reservation>, limit: Instant) -> io::Result<Self>;
    pub(crate) fn ended(&self) -> io::Result<Option<u32>>;
    pub(crate) fn stop(self, grace: Duration) -> io::Result<()>;
}
```

- `start` uses `folder` for the private folders of the program, and `limit` is the time after which it must not start any more. `place` is the reservation that the run holds until its end.
- `ended` gives the exit code of the first program once no process of the run is alive, and `None` before.
- `stop` asks politely by creating the file `stop`, waits for `grace`, then ends every process of the run, and proves it.
- A reservation comes from `Reservation::open(folder: &Path) -> io::Result<(Reservation, bool)>`, where the flag says that the place was never used before. The Harness calls `acquire`, which checks the pinned programs and then calls `open`. The suite needs no pinned build, so it runs with every `just check`.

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

`tests/contract/process.cases` is the master list, one NAME from the table on each line. The suite has one test for each name, and no other tests. The test `every_case_ran_or_has_a_reason` compares the list with the tests that this system compiles. A case that a system cannot run stands in `tests/contract/process.SYSTEM.missing` as `NAME: REASON`, and the test prints it. There is none today. A missing case without a reason, a reason for a case that exists, and an unknown name each fail the test.

`tests/contract/` is a protected path. Only a Tester changes it.
