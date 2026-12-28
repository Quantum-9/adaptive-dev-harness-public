# 6. Require ownership before Rust test scratch cleanup

Date: 2026-12-20 (Asia/Kolkata)
Status: Accepted (owner decision, 2026-12-28)

## Context

The two protected Rust test fixtures can accept an existing scratch root and later run recursive cleanup as if that root were owned. The fitness fixture has an additional fallible child-setup step. This conclusion is from static review, not a reproduced deletion.

## Decision

A test may only delete folders that it created itself. This holds for the whole project.

Follow the exclusive acquisition, owned cleanup, and failure reporting rules in [Rust test scratch ownership](../../tests/fitness/scratch-ownership.spec.md). This does not waive any acceptance requirement. Keep the spec, the independent red test, and the blind repair in separate commits.
