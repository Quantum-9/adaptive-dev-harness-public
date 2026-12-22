# 6. Require ownership before Rust test scratch cleanup

Date: 2026-12-20 (Asia/Kolkata)
Status: Proposed. [Round 65](../grill/grill-notes.md#round-65) authorization was limited to a disposable offline clone.

## Context

The two protected Rust test fixtures can accept an existing scratch root and later run recursive cleanup as if that root were owned. The fitness fixture has an additional fallible child-setup step. This conclusion is from static review, not a reproduced deletion.

## Decision

Follow the exclusive acquisition, owned cleanup, and failure reporting rules in [Rust test scratch ownership](../../tests/fitness/scratch-ownership.spec.md). This is the owner's one-time Round 65 scope under G3, G10, and G15. It does not amend existing docs, waive any acceptance requirement, or authorize a live change. Keep the spec, the independent red test, and the blind repair in separate commits.
