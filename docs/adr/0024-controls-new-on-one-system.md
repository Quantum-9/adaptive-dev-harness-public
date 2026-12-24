# 24. Accept a control for a test that is new on one system only

Date: 2026-12-22
Status: Accepted. The owner approved the rule on 2026-12-22, on the condition below. A Tester of another model family met it on 2026-12-23
Extends: ADR-0002 The second supervised Judge session

## Context

A commit can make existing tests compile on one more system. Turning on the macOS controller (ADR-0023, which merges later) does that to 31 tests. They are new on macOS, so [red-first](../../tests/shell/red-first.spec.md) asks for a declaration there. They pass at once, because the code they test exists, so `Red:` is wrong and `Why: control` is right. But Linux and Windows refuse the same line, because there the tests already ran. No commit can satisfy all three.

What the present rule protects: a control must not stand in for a regression, so it is valid only for a test that did not exist before. Each runner judges that alone. A commit that makes a test new on one system only was never considered.

## Decision

On a runner where the test was already compiled and runnable before the commit, a control declaration is not an error there. That runner reports `existing`, which it never does for a `Red:` line. The combined check accepts `existing` only when at least one runner reports the same control as `pass`, which means newly compiled there. On that runner every rule for a control still applies in full. On an `existing` runner the test must still pass at its commit and at HEAD.

**Condition.** The failure was read from the code and never observed. A Tester of the other model family must first write a test that reproduces it. Only then does the change land.

## Considered options

- **Accept every control for an existing test.** Rejected: a declaration on a test that is new nowhere would say nothing and could hide a missing `Red:`.
- **Let the tests compile on macOS earlier with a stand-in process type.** Rejected: it adds code only to satisfy the check.
- **Leave the tests out on macOS.** Rejected: it hides coverage that the controller needs.
- **A separate marker with the system's name.** Rejected: the reports already show where a test is new.

## Consequences

- One runner alone can no longer reject a control on a test that is new nowhere. The combined check, which is required, does.
- **For the reviewer to check:** one commit can change an existing test so that it covers a bug, fix that bug, turn the test on for one more system and declare a control. Linux and Windows then report `existing`, macOS reports `pass`, and nothing asks for the missing `Red:` line. So when a commit declares such a control, check that it changes neither the test nor the code that the test covers.
- An ignored or filtered test that becomes runnable still needs an availability declaration.
