# ADR 0009: Offline CI evidence for the M0 candidate

Status: The 2026-12-20 approval covered one disposable offline clone.
This is not precedent, normal CI, an acceptance waiver, or permission to modify the live checkout.

## Why

Ordinary CI refreshes RustSec over the network. The cleanroom denies network access.
An explicit entry can collect comparable local evidence without changing that gate.

## Decision

Run `just ci-offline ABSOLUTE_SNAPSHOT_PATH` only in the network-denied Linux cleanroom,
after the normal cleanroom setup. It uses the existing shell, workflow, formatting,
Clippy, unfiltered M0 acceptance, shell-test, proof, Judge wiring, and Linux no-skips
checks. Ordinary `just ci`, `just check`, hooks, workflow and deny policy are unchanged.
The sole substitution is a separate advisory step, with the same locked
`cargo deny --offline --locked check -D warnings` checks and no online or ambient fallback.
A failure in any step stops the lane; a green lane is offline evidence only.

The approved public RustSec export comes from the pre-existing local mirror of
`https://github.com/RustSec/advisory-db`, with HEAD equal to its cached origin/main and
Git connectivity verified. The export is pinned to SHA-256
`6ddb9a8db5e07c223d8cc2b34ced4b5318d3b9fe90a0e1b732eb89984022f350`,
Git HEAD `79da0be5562ad9d0ef2455b2ec0144c376375db4`, tree
`826f2118ae0f855cb0d297ba55683a8e6423f66f`, commit UTC epoch `1797513823`.
This is a locally verified historical origin receipt, not a fresh fetch or signature.
A missing, different, future-dated, or more than seven days old snapshot is rejected
before the checker. Verification uses the same staged bytes that it extracts.
Only the cleanroom's pre-installed registry cache can supply locked Cargo metadata;
the checker gets a new private Cargo home containing the verified advisory DB.
No dependency, vulnerability policy, acceptance oracle, test filter or hook changes.

The cleanroom operator establishes the network boundary. This recipe does not
establish sandbox isolation or prove operating-system runtime isolation. M0 stays on HOLD.
See the updated [M0 adapter scope](../grill/grill-notes.md#m0-adapter-scope).
