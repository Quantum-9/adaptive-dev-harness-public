# ADR 0017: Enforce one deadline through terminal publication

Proposed for disposable offline M0 on native Windows and Linux. Extends
[ADR 0016](0016-managed-candidate-run-lifecycle.md) to cover blocking I/O.
Keep all existing specs, Judge checks, hooks, isolation and Round 61 gates.

## Decision

D is the monotonic start before admission plus the sealed wall budget.
Expiry includes equality. Charge reservation, Git and pipe drains, all file
work and flushes, SQLite open, locks, writes and sync, Engine, replay, Judge,
verification and terminal publication to D. Keep [ADR 0015](0015-controller-judge-and-timeout-policy.md)
command and inactivity limits. Latch the earliest cause, wall first on ties.

Bound every wait, including blocked I/O, retries, joins and close. Checking
only on return is insufficient. At expiry outstanding work loses authority
to dispatch or publish. Allow only bounded shutdown and evidence recording.
Preserve cooperative stop, bounded grace, Supervisor-only forced termination
of the owned family and bounded quiescence checks. Quarantine uncertainty.
Assume a schedulable Supervisor and working OS containment. Refusal cannot
depend on a stalled syscall returning.

## Success and recovery

Success counts at the first monotonic reading **after** the final SQLite
commit publishing `succeeded` has returned durably and the Controller has
confirmed Judge acceptance, quiescence and all other required work. That
reading must be strictly before D with no latched failure. CLI exit reports
that decision.

A clock check and commit are separate events. A commit begun before D but
acknowledged at or after D loses. Until confirmed, the result is provisional.
No reader may accept it, even if cleanup never runs. Recovery requires
durable evidence of the timely post-commit observation bound to the exact
epoch, attempt and commit. Later evidence may only attest a decided fact.
Any further write that decides success is itself subject to D. A row
alone, a pre-commit timestamp or a promised undo cannot prove timing.
Unknown timing on restart always holds for reconciliation.

Require a spent durable reservation, confirmed WAL/FULL authorization and
claim, and remaining time before the sole launch request. Assume at most
one launch per request and no launcher retries. No crash, late grant or
reopen permits redispatch. Preserve the first observation. After cleanup
record `wall-timeout` for wall expiry on a claim or `indeterminate` for
unknown timing. Holds stay `claimed` and block ordinary completion. Storage
failure leaves the spent epoch fenced.

## Public acceptance contract

On each platform use a fresh [pinned fixture](../../tests/proof/m0-fake-engine.spec.md)
per case, including the Windows epoch where applicable. Run the real
`harness run "deadline check"` from the seed. Pin the green edit
with `ADH_M0_BUILD_CANDIDATE_FILE=src/lib.rs` and real Rustfmt with
`ADH_M0_BUILD_INNER_RUSTFMT`. Seal wall 10 s, command and inactivity 30 s
each, grace 500 ms via `ADH_M0_BUILD_TEST_TIMEOUT_POLICY` for these tests only.

Pin a native forwarder via `ADH_M0_BUILD_GIT` with fixed absolute real Git,
case and private barriers outside inventoried trees. Preserve arguments,
cwd, environment, output and status. No PATH override, hooks, schema edits
or fake verdicts. On the driver's monotonic clock measure T immediately
before spawn and F on first Git entry signal. Require F within 500 ms of T.
Then T + 10 s and F + 10 s bracket D.

* **Blocked Git** — After dispatch, signal entry to the seed's replay
  `rev-parse --show-object-format` and withhold return past the test limit.
  Require unaided refusal and termination of the helper and its descendants.
* **Blocked final write** — After `judge-input.receipt`, pause the second
  successful replay `status --porcelain=v1 -z --untracked-files=all` before
  returning to the Controller (post-Rustfmt). Open existing `attempts.sqlite3`
  separately without creation. Take `BEGIN IMMEDIATE` and verify one claim
  without observations. Release Git at T + 8 s and confirm its exit before
  T + 10 s. Roll back the empty writer at F + 10.25 s to permit hold recording.
* **In-time control** — Repeat the writer barrier and Git release, rolling
  back at T + 8.25 s instead.

Require timestamped evidence of each barrier and scheduled release.
Missed synchronization, startup errors or driver kills invalidate the case.
Require CLI exit by T + 18 s including shutdown and scheduling allowance,
even with Git blocked. This allowance never extends D.

Capture exit and streams first, then reopen independently before restart
or repair. Require empty stdout, one exact task witness, quiescence and
exactly one `attempts` row binding `offline-m0`, task, worktree at seed
revision and pinned Engine.

| Case | Exit | Stderr | State | All `attempt_observations` rows |
| --- | --- | --- | --- | --- |
| Either expiry | 1 | `harness: execution unavailable` plus newline | `claimed` | `(offline-m0, wall-timeout)` |
| Control | 0 | Empty | `succeeded` | None |

Repeat on the spent epoch. Require refusal, unchanged evidence and no
second dispatch. Separately interrupt between commit and timing confirmation.
Recovery must refuse and hold the claim as `indeterminate` when writable.
