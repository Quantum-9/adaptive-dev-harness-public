# ADR 0010: Durable attempt state for the offline M0 controller

Status: The 2026-12-20 approval covered the store in one disposable clone.
The authoritative Round 61 and the M0 gate do not change. This slice does
not launch an engine, advertise runtime isolation, change Judge policy, or
make a copied database launchable.

## Design

Use the reviewed crates.io rusqlite 0.44.0 with bundled SQLite and its
explicit backup API available for later integration. Reuse the sealed
offline registry receipt, cooldown-eligible lock resolution and normal
supply-chain rules. The backup API is not recovery authority: an older
snapshot can lose the consumption marker and must never re-enable launch.

The store persists stable attempt IDs, task bytes represented as UTF-8 at
this private interface, worktree identity and engine identity. Insert an
authorized attempt only once. Claim only Ready with a transaction that
persists Claimed before the caller can observe success. No operation makes a
claimed or terminal ID ready again. Completion changes only a known claim,
and failed execution is not a retry. Schema version 1 is created atomically
in an empty database; do not treat unknown versions as new databases.
Require WAL and full synchronous commits on the owned private filesystem.

During the database slice the process dispatch path remains disabled.
A later caller must bind the grant to verified executable/worktree objects,
keep same-epoch interprocess exclusion across OS invocation and quarantine,
and establish process-tree termination on the native runtime. An uncertain
commit, stale restore or uncertain launch never supplies a grant. Implement
those controls and verify them before routing this store to any Engine.

## Evidence boundary

Run independent regression tests against the real Rust/SQLite implementation
in private scratch, checked offline with the existing policies. Review the
Round 61 transitions separately. Tests on SQLite alone do not satisfy the
pinned fake-engine E2E, Windows Job Objects, or the full offline M0 gate.
The ordinary RustSec hook proof and fixture/worktree wiring are separate
requirements. See the updated [M0 adapter scope](../grill/grill-notes.md#m0-adapter-scope).
