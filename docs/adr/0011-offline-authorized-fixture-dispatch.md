# ADR 0011: Authorize and contain the pinned inert M0 dispatch

Status: The 2026-12-20 approval covered fixture dispatch in a disposable offline clone.
No live checkout, existing specification, gate relaxation, or real Engine.
ADR 0030 supersedes the Linux process group part.

## Decision

A pinned fixture build can run only in its canonical private fixture seed.
Both the inert executable and Git are bound at build time. Normal builds
without the pins still refuse dispatch. The runtime never resolves an
Engine through PATH, arguments supplied to a shell, or runtime environment.
Use exactly one linked Git worktree, at the exact committed seed revision,
with both it and its common directory under the private fixture root.

Reserve that root once using a fresh marker outside the database, whose
creation is persisted before authorization. Any subsequent invocation,
including after an uncertain result, refuses the same root. Markers are
never garbage collected by dispatch. The cleanroom itself must preserve the
root; an externally reconstructed or restored root is not a supported
execution epoch. An unknown outcome is left claimed, not retried.
Persist task, worktree and Engine identity before a known committed SQLite
claim. A single successful claim in the unique reservation scope leads to
at most one supervisor request. No fallback on commit or launch error.

The Windows supervisor belongs behind the safe harness-os interface. Use a
private unnamed non-inherited Job Object, kill-on-close, no breakaway, and
creation-time job assignment with a suspended child checked before resume.
Wait for its ordinary exit or the bounded wall clock and verify cleanup for
the whole Job. Linux uses a process group under the existing network-denied
cleanroom; its fixture is trusted not to escape the group. Neither control
attests hostile-workload isolation. Keep separate native and Linux evidence.
The Windows fixture admission remains fail-closed until the private NTFS
root path is independently verified.

## Evidence and nonclaims

G10 retains the named pinned fake-engine witness and the separate unpinned
refusal. Native inert tests cover exact argument passing and termination of
a root plus descendant. Full production Round 61, three timeout layers,
durable timeout/reconciliation protocol, normal hook/cloud CI and verified
cross-platform runtime admission remain requirements, not waived or
substituted by the bounded fixture.
See the updated [M0 adapter scope](../grill/grill-notes.md#m0-adapter-scope).
