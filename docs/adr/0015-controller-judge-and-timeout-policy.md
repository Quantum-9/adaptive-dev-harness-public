# ADR 0015: Seal offline controller Judge and timeout contracts

Status: Owner authorization covered the offline M0 candidate only. Existing authoritative
docs, normal Judge recipes, hooks, and remote CI are unchanged.

## Evaluation

A zero engine exit is not success. The controller evaluates a sealed Judge
route before writing success. Known Judge rejection stores failed and
judge-rejection atomically; interrupted or unavailable evidence holds the
claimed attempt. Audit and approval remain separate gates.

The outer Linux route uses the existing offline Judge on the exact sealed
reference. The outer native Windows route uses the pinned ordinary shell,
format, lint and unfiltered test gates, and separately checks the same sealed
offline RustSec archive and Cargo deny policy. Its acceptance runner creates
a private replay. A sealed inner fixture uses real Rustfmt on its tracked
one-file seed, not another full Judge. There is no run-time no-Judge switch.

The original proof grades frozen reference worktrees. It refuses
changed, dirty or mismatched references rather than claiming that an
agent-writable Judge is trustworthy. The import and broader production
candidate evaluation remain owner gates. [ADR 0016](0016-managed-candidate-run-lifecycle.md)
extends grading to the captured fixture edit.

## Timeout and shutdown

The protected timeout policy owns command, inactivity, wall and grace
durations. Trusted inert-fixture builds use independently pinned short
values. A full, recognized framed event resets inactivity; command boundaries
belong to the trusted adapter, not arbitrary agent text. Wall time is never
replenished. Once a deadline expires its earliest cause latches; no late
event clears it. Store the precise timeout cause after cleanup. Existing
claimed IDs and observations survive the additive schema transition.

The controller sends the inert adapter one cooperative stop request and
waits for its owned family to become quiet. It forcibly terminates only
when the grace window expires with the family still active, and then
requires quiescence. The Windows Job remains creation-time assigned and
kill-on-close. Linux checks the scoped inert process group in the disposable
runtime. An unconfirmed result does not permit replay or ordinary success.

This proof does not establish graceful interruption or event authenticity
for the [real M0 adapters](../grill/grill-notes.md#m0-adapter-scope) or
stronger adversarial process isolation. Verify real native Windows and Linux
inert traces, closed-review assumptions, and the unchanged offline CI and
protected-path audit before any owner review.

