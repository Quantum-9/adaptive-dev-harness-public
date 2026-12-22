# ADR 0017: Enforce one deadline through terminal publication

Owner decision, 2026-12-21, for the offline M0 fixture on native Windows and Linux.
Extends [ADR 0016](0016-managed-candidate-run-lifecycle.md) to blocking I/O.
Keep all existing specs, Judge checks, hooks, isolation and Round 61 gates.
[ADR 0023](0023-macos-m0-controller.md) proposes to extend this contract to macOS. It
needs the owner's approval.

## Decision

D is the monotonic start before admission plus the sealed wall budget.
Expiry includes equality. Charge reservation, Git and pipe drains, all file
work and flushes, SQLite open, locks, writes and sync, Engine, replay, Judge,
verification and terminal publication to D. Keep [ADR 0015](0015-controller-judge-and-timeout-policy.md)
command and inactivity limits. Latch the earliest cause, wall first on ties.
For success, terminal publication means the durable result commit **and**
its timely confirmation below. Attestation records that completed decision.

Bound waits including blocked I/O, retries, joins and close, subject only
to the two limits below. Checking only on return is insufficient. At expiry
outstanding work loses authority to dispatch or publish. Allow only bounded
shutdown and evidence recording.
Preserve cooperative stop, bounded grace, Supervisor-only forced termination
of the owned family and bounded quiescence checks. Quarantine uncertainty.
Assume a schedulable Supervisor and working OS containment.

### First failure wins

On observing a nonzero Engine exit or a definitive Judge rejection, take
the Supervisor state lock, sample the clock and resolve any already due
limit. If pending, latch `EngineExit(code)` or `JudgeRejected` respectively
**before** calling `Store::finish(ATTEMPT, false)` or `Store::reject_judge`.
Use the same lock for expiry, launch authority and confirmation. A remaining
time check alone leaves a race. A prior cause or timely decision stands.

Release the lock before I/O. Stop granting work and allow bounded recording
of the winning failure across D. Neither a timer, worker return nor cleanup
may replace it or race its write with a hold. On an unheld claim record
`failed` alone for Engine failure, or atomically `failed` and
`judge-rejection` for rejection. Refuse either way. If persistence is
uncertain, preserve committed evidence and apply the unresolved-claim
rules below after writer quiescence. Never infer a timeout from write delay.

### Accepted limits for offline M0 only

* **Stalled disk** — A nonreturning OS disk write may delay CLI exit.
  Revisit in M1 with process isolation. D still revokes pending authority.
  Git, SQLite lock contention and ordinary slow writes remain bounded.
* **Windows descendants after a controller crash** — Windows kills the Job
  on last handle close. Restart cannot prove all descendants gone. Keep
  kill-on-close and native cleanup checks. For this inert fixture only,
  restart still refuses dispatch and may record the guarded hold after
  excluding live owners and confirming writers and launchers are quiet.
  Close this gap before any real agent on Windows.

Neither exception permits false success or a second dispatch. All other
requirements, evidence gates and finding severities stand.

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
exclusive ownership and quiescence are established subject to the Windows
limit above. Windows requires the locked, pinned spent `S` slot. Linux
requires the stable private root and spent `attempt.reserved` marker
with exclusion against a live owner.
Refusing at marker creation alone leaves recovery incomplete. Never reset
the reservation, authorize, claim, launch or finish a proposal on reopen.
If safety or storage cannot be established, refuse and keep the epoch
fenced for reconciliation.

## Shared test interfaces

Keep blind Tester and implementer work separate. Share only this contract.
Use the production transitions and store, with no new framework, CLI switch,
runtime environment override or substitute verdict.

* Under `cfg(test)` expose crate-private `supervisor::Probe::new(wall_ns: u64)`
  and `step(&mut self, event: Event, elapsed_ns: u64) -> Decision` from
  zero. Measure ns from run start. Exercise real locked
  transitions with a controlled monotone clock. Production reads time
  inside the lock. `Event` covers `Limit(Deadline, u64)`, `EngineExit(u32)`,
  `JudgeRejected`, `Poll`, `WriteReturned` and `Confirm`. Return `Pending`,
  `EngineExit(u32)`, `JudgeRejected`, `Expired(Deadline)`, `Indeterminate`
  or `Timely(u64)`. Drive the same failure path up to store entry, then
  resume on write return. A separate model cannot stand in for that path.
* Only in the pinned inert fixture build, bind `ADH_M0_BUILD_TEST_PROBE` to a
  fresh private directory outside inventoried trees. Publish one marker
  per event by atomic rename to its name. Write one ASCII line with
  space-separated elapsed ns, wall ns and Rust debug decision from the
  guarded snapshot. For `proposal-returned` emit
  just the event name to avoid a clock read before confirmation. No task,
  path or other private payload. Precreated `pause-<event>` waits for
  `release-<event>` only at the write and crash barriers below. Bound waits
  and fail closed. Never wait or perform file I/O under the state lock.
  Probes cannot change a result or extend a budget.

## Public acceptance contract

On each platform use a fresh [pinned fixture](../../tests/proof/m0-fake-engine.spec.md)
per case, including the Windows epoch where applicable. Run the real
`harness run "deadline check"` from the seed. Pin the green edit
except in the two failure cases. Use `ADH_M0_BUILD_CANDIDATE_FILE=src/lib.rs`
and pin real Rustfmt with `ADH_M0_BUILD_INNER_RUSTFMT`. Seal wall 10 s,
command and inactivity 30 s each, grace 500 ms via
`ADH_M0_BUILD_TEST_TIMEOUT_POLICY` for these tests only.

Pin a native forwarder via `ADH_M0_BUILD_GIT` with fixed absolute real Git,
case and private barriers outside inventoried trees. Preserve arguments,
cwd, environment, output and status. No PATH override, hooks, schema edits
or fake verdicts. On the driver's monotonic clock measure T immediately
before spawn and F on first Git entry signal. Require F within 500 ms of T.
Use these times only to schedule the fixture and bound exit. Establish
ordering against D from the program's own events.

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

For both lock cases require `proposal-busy` on actual SQLite contention
for the proposal transaction before D and before rollback. In the blocked
case require `wall-expired` at or after D while the lock is still held.
Emit it for this case only on expiry with that same wait outstanding.
In the control require `proposal-acquired` after rollback and before D.
Git exit or intent to write alone proves neither.
Keep timestamped barrier and release evidence. Missed synchronization,
startup errors or driver kills outside the crash cases invalidate the run.
Require CLI exit by T + 18 s including shutdown and scheduling allowance
even with Git or the lock blocked. This allowance never extends D.

Capture exit and streams first, then reopen independently before restart
or repair. Require empty stdout, one exact task witness, quiescence and
exactly one `attempts` row binding `offline-m0`, task, worktree at seed
revision and pinned Engine.

| Case | Exit | Stderr | State | All `attempt_observations` rows |
| --- | --- | --- | --- | --- |
| Blocked Git or final write | 1 | `harness: execution unavailable` plus newline | `claimed` | `(offline-m0, wall-timeout)` |
| Control | 0 | Empty | `succeeded` | None |
| Delayed Engine failure | 1 | Same refusal | `failed` | None |
| Delayed Judge rejection | 1 | Same refusal | `failed` | `(offline-m0, judge-rejection)` |

Only the control has an attestation. Require one exact durable pair and
`0 <= confirmed_ns < deadline_ns` matching the sealed epoch budget.
Repeat each case on the spent epoch with writable storage. Require exit 1,
empty stdout, exact refusal stderr, no second dispatch and unchanged evidence.

### Red-first delayed writes

Run two independent regressions on each OS. Use the pinned Engine with
a known nonzero exit, then a zero exit with an allowed unformatted edit
rejected by real Rustfmt. Pause at `engine-write` or `judge-write` on
entry to the corresponding store method before any SQL. Reach it shortly
before D by delaying Engine return or the post-Rustfmt Git return. Require
the exact cause already latched before D. Keep the worker paused through
a Supervisor poll at or after D (`write-delayed`), then release promptly
within the evidence budget. Require the same cause throughout and the
rows above. Collect the full sequence even on red. With observation and
barriers alone the old code must expose the missing latch and wrong timeout
for each path. Require both to pass after repair. Setup failures never count.

### Clock and ordering

After the real proposal commit, drive the first guarded confirmation at
D − 1 ns, D and D + 1 ns in separate tests, including a late timer. Require
attested success at D − 1 ns even if recording finishes after D. At and
after D keep the claim and record wall timeout after cleanup. Check both
failures first observed at or after D also lose to expiry.

Use `proptest` 1.12.0 on Supervisor state sequences. Compare every prefix
with an independent first-cause rule, including active command and inactivity
limits, ties, late callbacks and irrevocable decisions. Also run a small
seeded simulation interleaving worker and Supervisor steps in per-thread
order. Always include both failure → write blocked → expiry poll → write
return schedules and the reverse winner. Compare the actual cause at write
entry and after every step, even when both outcomes refuse. Report seed and
ordered steps for exact replay. Require detection of moving either latch
after its write so expiry wins incorrectly.

### Crash and restart

On **each** OS kill at least 100 real Controller processes in fresh control
fixtures, distributing kills across all four barriers. Pause immediately
before proposal commit (`proposal-commit`), after successful commit return
before confirmation (`proposal-returned`), after timely confirmation before
attestation (`decided`) and after durable attestation before CLI return
(`attested`). Kill while paused. Count only confirmed abnormal exits at
the intended barrier. At `proposal-returned` independently verify the
committed proposal and unheld claim while paused. Capture events, streams,
quiescence and one exact task witness. Independently reopen before recovery
and after each restart.

Require the single bound claim, no observations and no attestation in the
first three cases, with a matching proposal only in the second and third.
For the fourth require the control's exact attested success, including
timing. Restart the identical CLI twice on the spent epoch with writable
storage. Each must refuse exactly as above without another dispatch. First
recovery adds only `(offline-m0, indeterminate)` to an unresolved claim.
Preserve attested success unchanged. Second recovery changes nothing.
No restart may infer a decision or accept success without durable timing.

## Normal CI and local replay

In the existing GitHub Actions `ci` matrix job add one required step after
`just ci` with `if: github.event_name != 'schedule' && (runner.os == 'Linux' || runner.os == 'Windows')`
and `run: just deadline`. Run on every PR and push to main. Keep macOS on
ordinary refusal coverage only and schedules on `just deny`. Preserve the
other 11 gates, job names, required checks, matrix and both CI recipes.

From the checkout root after setup, run `just ci` then `just deadline` on
Linux or native Windows. Under G12 the no-argument `deadline` recipe makes
one call to `tests/proof/deadline/ci.py` with installed Python 3. This
test-only launcher provisions inputs and invokes the existing driver once
with the same interpreter and exactly these arguments in order.

```text
tests/proof/deadline/run.py --workspace ROOT --scratch PRIVATE --rustc RUSTC --rustfmt RUSTFMT --cargo CARGO --git GIT
```

Append `--pwsh PWSH` on Windows only. Pass absolute native paths as separate
arguments. Use the checkout root, its pinned Rust toolchain binaries, real
Git and native PowerShell 7. On Windows provision the installed matching
MSVC linker and SDK for builds. Use the existing offline Cargo cache.
Add no libraries, downloads, services or actions.

Exclusively create fresh canonical scratch outside the checkout under
runner temp or local temporary storage. Require owned mode 0700 on Linux
and fixed NTFS without reparse ancestors and a protected owner-only ACL
on Windows, as required by `windows-fixture.ps1`. Never change the parent.
Fail on provisioning errors. Forward output and propagate the driver exit
status, including 1, 2 and 3. No `--case`, `--crash-count`, retries, skips
or relaxed assertions. Require `GATE COMPLETE` and at least 100 confirmed
kills across all four barriers **per OS**.

Before wiring, show a red orchestration test for the missing normal CI
invocation. Check the actual workflow step, event and OS selection and run
the real recipe and launcher in an isolated copy with a recording driver.
Assert one exact invocation, private scratch, native tools, success and
nonzero propagation, and no launch on setup failure. Require separate
full hosted Linux and native Windows runs for acceptance.
