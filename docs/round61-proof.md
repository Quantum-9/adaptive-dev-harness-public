# Round 61: dispatch safety by induction

Scope: the disposable offline M0 controller on Linux and native Windows.
Basis: the Round 61 decision, ADRs 0010-0012 and 0014-0016, and proposed ADR 0017.
This proves properties of those contracts, not of the Rust code or the operating
system. Section 7 lists the evidence still required. No test result is claimed.

- **R1.** No task dispatch precedes durable authorization of that exact binding.
- **R2.** An attempt is dispatched at most once, across any crashes and restarts.
- **S (supporting).** Every accepted success has matching durable evidence of a
  timely decision.

An attempt is the pair (epoch, attempt ID). A dispatch is creation of its pinned
Engine process. Git, Judge and formatter processes are not dispatches.

## 1. Assumptions

- **E, epoch.** A trusted provisioner creates a private root, fresh marker and no
  attempt rows. Pins and object identities stay fixed. There is no restore, rollback,
  marker reset, or tampering by an administrator or same-user process.
- **M, marker.** At most one spend attempt per epoch can win. A spend confirmed after
  the required flushes survives process and power failure.
- **T, store.** Transactions are atomic and serialized. A confirmed WAL/FULL commit
  is durable. An unconfirmed one may have committed, or may do so while in flight.
- **L, launcher.** Each in-flight call creates at most one Engine process and never
  retries, even if it fails, hangs or has an unknown result. Nothing else creates one.
- **C, clock and order.** One monotonic clock serves each run. Its guarded readings,
  expiry, failure, grant consumption and success decision have one atomic order.
- **O, containment.** The Supervisor is schedulable. Exclusion and quiescence checks
  report success only when true; otherwise they report uncertainty.
- **G, legacy import.** An older-schema epoch is imported only with a spent marker
  and no live owner, and its earlier history satisfied J1-J4 below. Without this,
  its past is outside the theorem, although the new controller still cannot launch.

## 2. State

The binding `B` = (epoch, attempt, task, worktree at revision, Engine) is fixed.

**Durable**

- `m`: marker, `F` fresh, `U` spend unconfirmed, `S` spent.
- `r`: row for `B`, `absent`, `ready`, `claimed`, `failed` or `succeeded`.
- `o`: first observation, or empty.
- `w`: immutable proposal (epoch, attempt, commit), or empty.
- `v`: immutable attestation (`w`, reading `t`, deadline `D`), or empty.

**Volatile, per Controller run; lost on a crash**

- `s`: `none`, `own`, `auth`, `grant`, `run` or `stop`. `stop` permits only bounded
  shutdown and evidence recording.
- `d`: `pending`, `lost(cause)` or `timely(w, t)`. The last two are irrevocable.
- `D`: monotonic start before admission plus the sealed wall budget.

**Counters and history, used only in the proof**

- `p`: number of runs whose stage is `own`, `auth` or `grant` (launch potential).
- `q`: launcher calls ever begun. `c`: in-flight calls that have created nothing.
  `n`: Engine processes ever created.
- `A`, `K`: authorization and claim commits for `B` were confirmed.
- `H`: timely decisions made. `X`: the row was already `succeeded` at import.

**Live** means `d = pending` and a guarded reading strictly before `D`. A pending
run is expired at `D` even if its timer is late.

**Accepted** means `r = succeeded`, `o` is empty, and `v` matches `w` and `B` with
`t < D`. Every success reader must apply this test. A bare state is never enough.

## 3. Invariant J

1. `p + q <= 1`. If `p + q = 1` or `r` is not `absent`, then `m = S`.
2. `auth` implies `A`; `grant` implies `A` and `K`. If `q = 1`, both held for `B`
   before that call began.
3. `n + c <= q`.
4. If `o` is nonempty, then `r = claimed`, or `r = failed` with `o = judge-rejection`.
5. If `v` is nonempty, then `r = succeeded`, `v` matches `w`, and `v` is in `H`.
   If `r = succeeded`, exactly one of these holds: `v` is nonempty, or `X`.
6. Every `timely(w, t)` is in `H`. Every member of `H` has `t < D`, where `t` was the
   first reading after confirmed commit of `w`. All required work was complete and
   no expiry or failure had been latched.

## 4. Base cases

**Fresh epoch.** `m = F`, `r = absent`, no run holds a stage, all evidence and history
are empty, and `p = q = c = n = 0`. J holds.

**Imported epoch.** G supplies J1-J4 and `p = 0`. Migration is atomic, preserves rows
and observations, and creates no proposal, attestation, reading or deadline. Any
existing `succeeded` row therefore has `X` and empty `v`, giving J5. `H` is empty, so
J6 holds. That legacy success is fenced: preserved unchanged for reconciliation, but
not accepted, downgraded or held.

## 5. Inductive step

Assume J. Variables not mentioned are unchanged. A new run starts with `s = none`
and `d = pending`, which changes nothing in J.

### Authority and launch

| Transition | Guard and effect | Why J holds |
| --- | --- | --- |
| Expiry before spend | Not Live; `d = lost`, `s = none` | `m = F`; this run can never spend |
| Spend begins | Live, `m = F`; `m = U` | No potential yet |
| Spend confirmed in time | Live winner; `U` to `S`, `s = own` | J1 gave `p = q = 0`, so the sum becomes 1 |
| Spend late, failed or unknown | `U` stays or settles to `F` or `S`; `s = none` | No owner arises, even if the flush later succeeds |
| Authorize confirmed | Live, `own`; unique insert of `B` as `ready`; `s = auth`, set `A` | Sum unchanged; J2 established |
| Claim confirmed | Live, `auth`, row matches `B`; `ready` to `claimed`; `s = grant`, set `K` | Sum unchanged; `A` already holds |
| Commit late, failed or unknown | Row may advance; `s = stop` | Potential falls; the row grants nothing |
| Launch begins | Live, `grant`, live objects match `B`; atomically `s = run`, `q + 1`, `c + 1` | Potential moves from `p` to `q`; J2 supplies `A` and `K` |
| Process created | `c = 1`; `c = 0`, `n + 1` | `n + c` is unchanged |
| Call ends without creation | `c = 0` | `n + c` falls; `q` stays spent |
| Launch result unknown | No second call; `c` stays until quiescence | `p = 0`, `q = 1` |

### Expiry and failure

| Transition | Guard and effect | Why J holds |
| --- | --- | --- |
| Expiry or failure latches | `d = pending`; `d = lost(first cause)`, wall first on ties; an owning stage or `run` becomes `stop` | `p` cannot rise; `H` is unchanged |
| In-flight write lands after expiry | Only its guarded durable effect may appear | `s` and `d` never advance |
| Expiry signal after `timely` | No effect | The decision is irrevocable |

If launch is ordered before expiry, its one in-flight call may still create a process
after `D`. That process belongs to the family being shut down. If expiry is ordered
first, no call begins. No transition leads from `none` or `stop` back to a live grant.

### Results

Each store guard is checked inside the writing transaction.

| Transition | Guard and effect | Why J holds |
| --- | --- | --- |
| Observed failure | Failure latched first; `claimed`, empty `o`; to `failed` | J4 is vacuous; J5 is unaffected |
| Judge rejection | Rejection latched first; `claimed`, **empty `o`**; atomically `failed` and `judge-rejection` | Both or neither appear: J4 |
| Hold | Latched cause or unresolved outcome; `claimed`, empty `o`; append `o` | State stays `claimed`: J4 |
| Proposal | `run`, Judge accepted, quiescent, required work done; `claimed`, empty `o` and `w`; insert `w` | Row **stays `claimed`**; not accepted |
| Decision | Proposal commit confirmed; first later reading is Live; atomically `d = timely(w, t)`, add to `H` | The guard is exactly J6 |
| Decision refused | That reading is at or after `D`, or a cause is latched; `d` is `lost` | `H` is unchanged |
| Attestation | Same Controller holds `timely(w, t)`; `claimed`, empty `o` and `v`, exact `w`; atomically insert `v` and set `succeeded` | J5 follows from J6 |
| Attestation fails or is unknown | Refuse; never exit 0; resolve after writer quiescence | Either the row above or no change |

There is no direct transition to `succeeded`. Observations are append-only and never
replaced. A hold and an attestation are serialized: if the hold is first, attestation
fails its guard; if attestation is first, the row is no longer `claimed` and cannot be
held. Attestation may finish after `D`, but only for a decision already made in time.
It takes no new reading and completes no missing work. CLI success requires a
confirmed attestation.

### Crash and recovery

**Crash or exit.** Volatile state is lost, including an unattested timely decision.
`p` cannot rise, and `q`, `n` and `H` are history. An in-flight call or write may still
take effect until quiescence, as covered above. J holds.

**Repeat run on a spent marker, either OS.** It refuses dispatch. Before returning, it
attempts bounded recovery only if all of these guards hold:

- exclusion proves that there is no live owner;
- all writers, launcher calls and owned processes are quiescent;
- the existing verified store opens **without creation**.

Windows uses the locked, pinned spent slot. Linux uses the stable private root and
spent marker, plus exclusion against a live owner; the marker's existence alone does
not prove exclusion. Recovery then has these cases:

| Durable state | Recovery effect |
| --- | --- |
| Accepted success | Preserve, even if its acknowledgement was lost |
| Bare or mismatched `succeeded` | Preserve, do not accept, keep fenced |
| `claimed`, empty `o`, with or without `w` | Append `indeterminate` if writable |
| `claimed` with an observation | Preserve the first observation |
| `absent`, `ready` or `failed` | No change |
| Guard, storage or schema check fails | No change; refuse and keep fenced |

Recovery never resets the marker, authorizes, claims, launches, decides, attests or
reconstructs timing. Only `o` can change, under the Hold guard, so J holds.

**Marker lost before confirmation.** `U` may settle to `F`. J1 then gives
`p = q = 0` and `r = absent`, so a later run may make the first spend.

**Concurrent runs.** They interleave the transitions above. M admits one winner, T
serializes writes, and stages are never shared or rebuilt from stored data.

## 6. Conclusion

By induction, J holds in every reachable state.

- **R1.** Creation requires an in-flight call. By J2, that call followed confirmed
  authorization and claim of the same `B`.
- **R2.** By J1 and J3, `n <= q <= 1`. Unknown outcomes never increase `p`; they are
  held or fenced, not retried.
- **S.** An accepted row has matching `v`. By J5 and J6, it records a decision made
  strictly before `D`, after the proposal was durable. Proposals and fenced legacy
  successes do not qualify.

This is safety, not liveness: an epoch may stop without a dispatch or a result. A hold
records uncertainty; it does not itself prove quiescence.

## 7. Independent conformance evidence required

The proof assumes section 1 and the guards in section 5. Before offline M0 acceptance,
independent review and automated checks of the actual Rust implementation must show:

1. **Paths.** Every launch consumes the sole grant. No path bypasses the marker,
   the binding check or the success pairing.
2. **Errors.** Late, failed and unknown spends, commits and launches never advance
   authority or trigger a retry.
3. **Ordering.** Expiry and grant consumption are atomically ordered, with no gap that
   lets a stalled thread start a call after losing. The deciding read and decision are
   one ordered step, with no stale or pre-commit reading.
4. **Store guards.** Proposal, hold, failure, rejection and attestation recheck their
   guards in the transaction. Evidence is immutable and append-only.
5. **Readers and migration.** Every success read validates the pair. Migration
   preserves old rows and observations and never synthesizes timing.
6. **Recovery.** Both platforms implement live-owner exclusion, quiescence and
   opening without creation before recording a hold.

Separate evidence from the real runtimes must support M, T, L, C and O. This includes
flush durability, object identity, single creation per call, process containment, and
bounded refusal while I/O is blocked. ADR 0017's acceptance cases supply part of that
evidence only once they have been run and reviewed.

This proof does not establish Judge correctness, hostile-workload isolation, restored
epochs, automatic reconciliation or production safety.
