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
For success, terminal publication means the durable result commit **and**
its timely confirmation below. Attestation records that completed decision.

Bound every wait, including blocked I/O, retries, joins and close. Checking
only on return is insufficient. At expiry outstanding work loses authority
to dispatch or publish. Allow only bounded shutdown and evidence recording.
Preserve cooperative stop, bounded grace, Supervisor-only forced termination
of the owned family and bounded quiescence checks. Quarantine uncertainty.
Assume a schedulable Supervisor and working OS containment. Refusal cannot
depend on a stalled syscall returning.

## Success and recovery

Require a spent durable reservation, confirmed WAL/FULL authorization and
claim, and remaining time before the sole launch request. Assume at most
one launch per request and no launcher retries. No crash, late grant or
reopen permits redispatch.

1. **Provisional result.** After Judge acceptance, verified quiescence and
   all other required work, commit the complete proposed result durably in
   SQLite (WAL/FULL), identifiable by epoch, attempt and commit. This is
   the final result commit charged to D. Keep `attempts.state = claimed`
   and the proposal separate from `attempt_observations`. No reader may
   accept the proposal. Never write `succeeded` provisionally, even if
   cleanup could undo it.
2. **Decision.** Atomically order the first monotonic reading **after**
   durable commit return against expiry and failure. At that reading,
   decide success irrevocably only if still pending, strictly before D
   and free of failure. A pending run expires at D even if the timer is late.
   A commit acknowledged at or after D loses regardless of start time.
   No pre-commit sample or deferred decision using a stale reading counts.
   All result-deciding work must precede this point. A later wall expiry
   cannot revoke a timely decision or latch a timeout.
3. **Attestation.** Only the deciding Controller may durably record the
   timely reading and deadline bound to that exact epoch, attempt and
   commit. Atomically record this evidence and reflect the decided result
   as `succeeded` on the matching unheld claim (WAL/FULL). This bounded
   evidence recording may finish after D only for an already timely
   decision. It cannot complete missing work, sample time anew or override
   a hold. Require confirmed durable attestation for CLI success. An
   uncertain acknowledgement cannot justify exit 0.

Enforce pairing at the SQLite store boundary. Insert one immutable
proposal only on an unheld claim. Recheck that claim and the exact proposal
in the success transaction. Bind each immutable attestation to exactly
one proposal and allow at most one per proposal. Reject orphaned or
mismatched attestations and any ordinary completion bypass. Validate
the pair on every success read.
On migration or reopen, fence the epoch of any bare or mismatched
`succeeded` row, including legacy success. Preserve it unchanged for
reconciliation. Never accept it, downgrade it, append a claim hold or
invent an attestation.

Preserve the first observation. After cleanup record `wall-timeout` only
if wall expiry won, retaining earlier causes under ADR 0015. Interruption
before confirmation or failed attestation leaves `claimed` even without
cleanup. Refuse on failed or uncertain attestation. Resolve from durable
state after writer quiescence. Preserve a valid attested success even if
its acknowledgement was lost. Otherwise hold an unresolved claim as
`indeterminate` when writable, including loss of a timely decision before
attestation. Never infer timing from a proposal, a bare state, elapsed
time on restart or absence of an observation. Holds block ordinary
completion under [ADR 0012](0012-hold-unknown-outcomes-and-surgical-hook-fixture.md).

On either OS a repeat run refuses. Before returning, perform bounded
recovery on the existing verified database only, without creation, once
exclusive ownership and quiescence are established. Windows requires the
locked, pinned spent `S` slot. Linux requires the stable private root and
spent `attempt.reserved` marker with exclusion against a live owner.
Refusing at marker creation alone leaves recovery incomplete. Never reset
the reservation, authorize, claim, launch or finish a proposal on reopen.
If safety or storage cannot be established, refuse and keep the epoch
fenced for reconciliation.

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
* **Stalled sync** — Without a competing writer, externally stall the
  provisional commit's real WAL sync before T + 10 s. Keep it blocked
  through CLI exit or Supervisor termination of the writer. Keep subsequent
  database writes blocked through exit so no hold can persist. Leave the
  Supervisor runnable. Restore storage after exit and verify quiescence
  before inspection.

Require timestamped evidence of each barrier and scheduled release.
For both lock cases trace the actual proposal writer entering contention
before rollback and before T + 10 s. Git exit alone is insufficient.
For sync identify the writer, WAL file and flush call and prove the
stall spans D with no return before refusal or forced termination.
Missed synchronization, startup errors or driver kills invalidate the case.
Require CLI exit by T + 18 s including shutdown and scheduling allowance
even with Git or storage blocked. This allowance never extends D.

Capture exit and streams first, then reopen independently before restart
or repair. Require empty stdout, one exact task witness, quiescence and
exactly one `attempts` row binding `offline-m0`, task, worktree at seed
revision and pinned Engine.

| Case | Exit | Stderr | State | All `attempt_observations` rows |
| --- | --- | --- | --- | --- |
| Blocked Git or final write | 1 | `harness: execution unavailable` plus newline | `claimed` | `(offline-m0, wall-timeout)` |
| Stalled sync | 1 | Same refusal | `claimed` | None |
| Control | 0 | Empty | `succeeded` | None |

On first run require no attestation in the three expiry cases. Require
one matching durable attestation in the control with a post-commit
reading strictly before its sealed deadline.
Repeat each case on the spent epoch with writable storage. Require refusal,
no second dispatch and unchanged evidence except for stalled sync. There,
the proposal may or may not survive. Require the same claim, no attestation
and exactly `(offline-m0, indeterminate)` on first recovery. Repeat to
verify stable refusal and evidence. Never reconstruct a lost timeout.

### Interruption before confirmation

On each OS use a fresh control fixture. Identify every process and thread
able to decide or write, including delegated writers. Externally stop the
Controller and all such actors at successful provisional commit return,
before any deciding read or notification can race ahead. For example, use
a native execution breakpoint on the real commit return path with peers
already stopped. Capture timestamped evidence of complete coverage, the
commit, successful return and stopped instructions before T + 10 s.
While stopped, independently read the matching committed proposal, the
single bound `claimed` row, no attestation and no observations. A poll,
sleep or missing attestation alone cannot establish the interruption
point. No test branch, patched result, substitute clock or database edit.

Only in this crash case terminate all stopped processes without resuming
any. Record abnormal exits and streams, verify quiescence and one
exact task witness, then independently reopen before recovery and require
the same database evidence. Run the identical CLI on the spent epoch
with writable storage. Require exit 1, empty stdout and the exact refusal
stderr above. Independently reopen and require the same `claimed` row,
no attestation and exactly `(offline-m0, indeterminate)` in observations.
Repeat once more and require identical refusal and unchanged evidence.
Neither restart may dispatch again.
