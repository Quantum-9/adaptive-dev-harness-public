# ADR 0014: Native Windows pinned M0 fixture admission

Status: Offline M0 candidate. The live specification, normal CI,
branch protection, and M0 approval gate remain unchanged.

## Decision

A trusted offline fixture preparer provisions a fresh local NTFS scratch base
before publishing it. It creates a protected owner-only fixture tree and a
single-byte epoch slot, initially `F`, and captures the held slot's volume
serial and 128-bit file ID in the build pin. Runtime does not create or reset
that slot. The admitted image is the fixed inert fake engine, not a real
adapter. The build selects this image, the trusted Git installation and the
existing physical epoch; runtime environment values cannot substitute pins.

The controller holds the ordinary ancestors through dispatch, requires a
protected owner-only ACL on the fixture and on the pinned image, rejects
reparse points and linked fixture executables, and verifies object identity
from live handles. Git receives ordinary local DOS paths for its arguments and
configuration. Windows Job creation assigns the suspended child to the
noninherited kill-on-close Job before resume. The controller confirms assignment,
waits on the wall timer, terminates the active job as needed, and checks
quiescence before reporting the native timeout.

## Round 61 argument

Consider a sealed epoch and its sole attempt. Initially the epoch is fresh and
there is no dispatched task. All processes must open the pinned slot and take
its exclusive file lock; a conflicting process cannot spend it. The only
assignment permitting execution turns `F` into `S` and flushes that existing
file before preparing the worktree. Missing, malformed and nonmatching slots
refuse. Only the invocation that successfully spends may authorize and claim;
the claim is committed with SQLite synchronous FULL before any image can
resume. That invocation makes one launch call. Subsequent processes cannot go
from `S` back to permission. Terminal results do not alter the slot. An
ambiguous claimed attempt is marked indeterminate when reopened, and a prior
timeout observation remains unchanged; neither can launch or complete normally.

A controller crash before spending cannot have dispatched. A crash after
spending cannot produce another permission; any missing or uncertain receipt
is held, not reissued. A crash in the suspended launch or after resume closes
the private Job handle; real NTFS/Job tests must check that the engine and its
descendant become quiescent. This argument assumes working local disk flushes,
one trusted provisioner, one stable volume and no administrative or same-token
file tampering or intentional volume rollback. It does not assert M1 user
isolation, support for arbitrary restored epochs, per-command or inactivity
timeouts, or full production graceful-interrupt behavior.

The independent admission, timeout and crash/restart oracles exercise the
actual Windows controller with offline, inert inputs. They do not substitute
for Linux offline CI or owner approval.
See the updated [M0 adapter scope](../grill/grill-notes.md#m0-adapter-scope).
