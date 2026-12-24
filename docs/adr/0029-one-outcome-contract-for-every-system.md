# ADR 0029: One outcome contract for process control on every system

Date: 2026-12-22
Status: Accepted (owner decision, 2026-12-22). Not built yet
Extended by: ADR-0032 (owner decision, 2026-12-23). How a process ended is a
closed type. The [process contract](../../tests/contract/process.spec.md#how-a-run-ended)
has the type and the added case `killed_by_signal`

## Context

The Harness controls the Engine's processes in a different way on each
system: a Job Object on Windows, a process group on Linux, and a separate
warden on macOS. Tests written for each system can all pass while the
systems promise different things. ADR-0001 wants process-tree control
tested on all three.

## Decision

1. **One page says what must be true afterwards, not how.** Each clause
   states an outcome that holds on every system, for example: "when Stop
   returns success, no process started by this run is alive". The cases are:
   - a normal exit
   - a child that ignores a polite stop
   - a grandchild
   - an orphan
   - an attempt to leave: a new session, or breakaway from the Job
   - a stop after the exit
   - a crash of the controller
   - a second reservation, which is refused
2. **Each system declares its descendants `Contained` or `Forbidden`,** and
   the test proves the declaration. macOS declares `Forbidden` (ADR-0023).
3. **One suite, written once** against the shared interface. It runs against
   the real adapter on every system. A blind Tester writes it from the
   contract. It is a protected path: a change needs a Tester and an `Audit:`
   line.
4. **One observer for all systems.** Each test process holds an exclusive
   lock on its own file. The observer waits, with a limit, until it can take
   that lock. The lock is free only when the process is gone.
5. **Every test of a kill guards against a false pass:**
   - It first proves that the child is alive and ignores the polite stop.
   - A control run without terminate must find the child still alive at the
     deadline.
   - It looks for the death while the controller is alive and still holds the
     Job handle. Otherwise kill-on-close, a parent-death signal or
     `--die-with-parent` could hide a terminate that does nothing.
   - Cleanup after a crash of the controller is a clause of its own.
6. **Each system lists the contract tests that ran,** and the list must equal
   the master list. A case that a system cannot run needs a written reason.

## Considered options

- **Separate tests for each system.** Rejected: nothing would show that they
  promise the same.
- **Recorded traces as the expected result.** Dropped by the owner.
- **A different observer on each system.** Dropped by the owner.

## Deferred

- **M1, before any real Engine runs:** a self-test at install and after
  system updates, hostile escape attempts such as processes started through
  Windows WMI or a service, a second observer that reads the process table,
  and version tracking of the contract.
- **Later:** model-based adapter tests, and checking traces of the shared
  controller logic against the TLA+ model.

## Consequences

- An outcome that one system cannot reach shows up as a failed clause or a
  written reason, not as a missing test.
- The observer sees only processes that take a lock. It cannot see a process
  that never took one. The second observer in M1 closes that.
