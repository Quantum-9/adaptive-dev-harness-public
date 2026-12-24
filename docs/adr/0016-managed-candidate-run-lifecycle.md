# ADR 0016: Grade the managed offline candidate against one run deadline

## Decision

For the offline M0 proof, the controller captures the exact allowed inert
engine edit from its managed worktree. It admits only the pinned, bounded
fixture edit and checks the surrounding inventory before replay. The Judge
receives an independent, detached Git replay of the captured bytes and their
baseline, not the unchanged reference worktree. The controller records the
baseline and candidate identities before grading and checks the replay again
after grading. An unverified or ambiguous result cannot report success.

The same monotonic wall clock starts before admission, governs both the engine
and Judge scopes, and is checked before publishing a result. During grading,
request cooperative stop first and force the owned process tree only if the
grace interval expires; confirm quiescence before resolving a timeout. Native
Windows uses an owned Job Object. The Linux full Judge uses a private filesystem
and PID namespace so nested helpers remain in scope without weakening the
existing Judge checks. Offline Windows proof drivers stage the locked registry
archives and index, not an extracted source cache.

## Proof limits

This covers the controlled offline candidate edit and managed process trees.
The admission, replay and terminal SQLite operations are checked at boundaries;
uninterruptible controller-local I/O is not proven to obey a hard deadline.
[ADR 0017](0017-whole-run-deadline.md) extends the deadline to blocking I/O.
This proof covers neither general untrusted-candidate promotion nor hosted CI.
The [real M0 adapters](../grill/grill-notes.md#m0-adapter-scope) require separate evidence.
Existing authoritative documentation and online checks remain unchanged.

## Note, 2026-12-23

One shared launcher starts the Engine, the inner Judge and the reference
Judge on Linux. ADR-0031, System bubblewrap is the Linux sandbox, has the
decision, and the [sandbox spec](../../tests/contract/linux-sandbox.spec.md)
has the promises.
