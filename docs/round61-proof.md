# Round 61: dispatch safety by induction

Author: Claude Opus 5.5 (`claude-opus-5-5`). Independent review is still required.
Scope: the disposable offline M0 controller on Linux and native Windows.
Basis: Round 61 and the 2026-12-21 owner decision in the
[design notes](grill/grill-notes.md), ADRs 0010-0012 and 0014-0016, and
[ADR 0017](adr/0017-whole-run-deadline.md).

This proves properties of those contracts under section 1. It makes no claim about
the Rust code, the operating system or any test result. Section 8 lists the evidence
still required.

- **R1.** No task dispatch precedes durable authorization of that exact binding.
- **R2.** An attempt is dispatched at most once, across any crashes and restarts.

Two supporting properties cover ADR 0017:

- **S.** Every accepted success has matching durable evidence of a timely decision.
- **F.** A recorded failure or timeout cause is the first cause its run latched. A
  delayed write cannot change it.

An attempt is the pair (epoch, attempt ID). A dispatch is creation of its pinned Engine
process by the launcher. Git, Judge, formatter and Engine descendant processes are not
dispatches.

## 1. Assumptions

- **E, epoch.** A trusted provisioner creates a private root, fresh marker and no
  attempt rows. Pins and object identities stay fixed. There is no restore, rollback,
  marker reset, or tampering by an administrator or same-user process.
- **M, marker.** At most one spend per epoch can win. A spend confirmed after the
  required flushes survives process and power failure. An unconfirmed spend may still
  land, but never undoes a confirmed one.
- **T, store.** Transactions are atomic and serialized. A confirmed WAL/FULL commit is
  durable. An unconfirmed one may have committed, or may do so while in flight.
- **L, launcher.** Each request creates at most one Engine process and is never retried,
  even if it fails, hangs or has an unknown result. Nothing else creates one.
- **C, clock and lock.** One monotonic clock serves each run. The Supervisor state lock
  puts its guarded readings, expiry, failure latches, launch authority and success
  decision in one atomic order. The lock is released before I/O.
- **O, containment.** The Supervisor is schedulable and OS containment works. Exclusion
  and quiescence checks report success only when true; otherwise they report
  uncertainty.
- **I, inert fixture.** Engine descendants do not touch the marker or store and cannot
  request a launch. This is not assumed for any real agent.
- **G, legacy import.** An older-schema epoch is imported only with a spent marker and
  no live owner, and its earlier history satisfied J1-J4 below. Otherwise its past is
  outside the theorem, although the new controller still cannot launch.

### The two exceptions, offline M0 only

1. **Stalled disk.** A nonreturning OS disk write may delay CLI exit. The proof
   therefore does not claim exit in that case. D still revokes pending authority.
2. **Windows descendants after a controller crash.** Restart cannot prove that all
   descendants are gone. Recovery there makes no such claim, and may record a guarded
   hold once live owners are excluded and writers and launchers are quiet.

No other requirement is relaxed. In particular, a success proposal still requires
verified quiescence on both platforms. Section 6 shows that neither exception affects
R1, R2, S or F.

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
- `d`: `pending`, `lost(cause)` or `timely(w, t)`. The last two are irrevocable. A cause
  is `EngineExit(code)` with a nonzero code, `JudgeRejected`, an expired limit (wall,
  command or inactivity), or `Indeterminate`.
- `D`: monotonic start before admission plus the sealed wall budget.

**Counters and history, used only in the proof**

- `p`: number of runs whose stage is `own`, `auth` or `grant` (launch potential).
- `q`: launch requests ever begun. `c`: in-flight requests that have created nothing.
  `n`: Engine processes ever created.
- `A`, `K`: authorization and claim commits for `B` were confirmed.
- `H`: timely decisions made. `Z`: first cause latched by the run that made the claim,
  if any. `X`: the row state and observation as imported, if any.

**Guarded step.** Under the state lock, read the clock and resolve any limit already
due, equality included: the earliest wins, wall first on ties. The run is **Live** if
`d` is still `pending` and the reading is strictly before `D`. A pending run is
therefore expired at `D` even if its timer is late.

**Accepted** means `r = succeeded`, `o` is empty, and `v` matches `w` and `B` with
`t < D`. Every success reader must apply this test. A bare state is never enough.

**Three separate facts.** None of these implies another:

| Fact | Tracked by | What it does not show |
| --- | --- | --- |
| Launch | `q`, `n` | That a process is still running, or how it ended |
| Surviving descendants | Quiescence checks only | A second dispatch, or any outcome |
| Durable evidence | `m`, `r`, `o`, `w`, `v` | That a claimed attempt launched, or that a held one is quiescent |

## 3. Invariant J

1. `p + q <= 1`. If `p + q = 1` or `r` is not `absent`, then `m = S`.
2. `auth` implies `A`; `grant` implies `A` and `K`. If `q = 1`, both held for `B`
   before that request began.
3. `n + c <= q`.
4. If `o` is nonempty, then `r = claimed`, or `r = failed` with `o = judge-rejection`.
5. If `v` is nonempty, then `r = succeeded`, `v` matches `w`, and `v` is in `H`.
   If `r = succeeded`, exactly one of these holds: `v` is nonempty, or `X` was already
   `succeeded`.
6. Every `timely(w, t)` is in `H`. Every member of `H` has `t < D`, where `t` was the
   first reading after confirmed commit of `w`. All required work was complete and no
   cause had been latched.
7. For evidence not in `X`:
   - `r = failed` with empty `o` implies `Z = EngineExit(code)`;
   - `o = judge-rejection` implies `r = failed` and `Z = JudgeRejected`;
   - a timeout in `o` implies that `Z` is that limit.

   In each case `Z` was latched before the write began. `indeterminate` asserts no cause.

## 4. Base cases

**Fresh epoch.** `m = F`, `r = absent`, no run holds a stage, all evidence and history
are empty, and `p = q = c = n = 0`. J holds.

**Imported epoch.** G supplies J1-J4 and `p = 0`. Migration is atomic, preserves rows
and observations in `X`, and creates no proposal, attestation, reading or deadline.
J5 holds because any `succeeded` row is in `X` with empty `v`. `H` is empty, giving J6,
and all evidence is in `X`, giving J7. A legacy success is fenced: preserved unchanged
for reconciliation, but not accepted, downgraded or held.

## 5. Inductive step

Assume J. Variables not mentioned are unchanged. A new run starts with `s = none` and
`d = pending`, which changes nothing in J.

### Authority and launch

| Transition | Guard and effect | Why J holds |
| --- | --- | --- |
| Marker not fresh | `m` is `U` or `S` from another invocation; refuse, `s = none` | This run gains no potential |
| Expiry before own spend | Not Live; `d = lost`, `s = none` | `m` keeps whatever value it has, including `S` from another invocation; this run can never spend |
| Spend begins | Live, `m = F`; `m = U` | J1 gives `p = q = 0` and `r = absent` |
| Spend confirmed in time | Live winner; `U` to `S`, `s = own` | J1 gave `p = q = 0`, so the sum becomes 1 |
| Spend late, failed or unknown | `U` stays or settles to `F` or `S`; `s = none` | No owner arises, even if the flush later succeeds |
| Authorize confirmed | Live, `own`; unique insert of `B` as `ready`; `s = auth`, set `A` | Sum unchanged; J2 established |
| Claim confirmed | Live, `auth`, row matches `B`; `ready` to `claimed`; `s = grant`, set `K` | Sum unchanged; `A` already holds |
| Commit late, failed or unknown | Row may advance; latch a cause if pending; `s = stop` | Potential falls; the row grants nothing |
| Launch begins | Live, `grant`, live objects match `B`; atomically `s = run`, `q + 1`, `c + 1` | Potential moves from `p` to `q`; J2 supplies `A` and `K` |
| Process created | `c = 1`; `c = 0`, `n + 1` | `n + c` is unchanged |
| Request ends without creation | `c = 0` | `n + c` falls; `q` stays spent |
| Launch result unknown | No second request; `c` stays until launcher quiescence | `p = 0`, `q = 1` |

### Latching the first cause

All rows are guarded steps. They perform no I/O.

| Transition | Guard and effect | Why J holds |
| --- | --- | --- |
| Limit due | `d = pending`; `d = lost(earliest limit)`; an owning stage or `run` becomes `stop` | `p` cannot rise; no evidence changes |
| Nonzero Engine exit | Due limits resolved first; if still pending, `d = lost(EngineExit(code))`, `s = stop` | Same |
| Definitive Judge rejection | Due limits resolved first; if still pending, `d = lost(JudgeRejected)`, `s = stop` | Same |
| Other failure or ambiguity | Due limits resolved first; if still pending, `d = lost(Indeterminate)`, `s = stop` | Same |
| Later timer, failure, worker return or cleanup | `d` is `lost` or `timely`; no effect on `d` | The first result is irrevocable |
| In-flight write lands after a latch | Only its guarded durable effect may appear | `s` and `d` never advance |

A failure first observed at or after `D` therefore loses to expiry. One latched before
`D` keeps its cause even if its write finishes after `D`.

If launch is ordered before expiry, its one request may still create a process after
`D`. That process belongs to the family being shut down. If expiry is ordered first, no
request begins. No transition leads from `none` or `stop` back to a live grant.

### Recording evidence

Each store guard is checked inside the writing transaction. By J1 only one run can hold
the claim, so its first cause is `Z`.

| Transition | Guard and effect | Why J holds |
| --- | --- | --- |
| Engine failure write | `Z = EngineExit(code)` **already latched**; `claimed`, empty `o`; to `failed` alone | J4 is vacuous; J7 follows from the latch |
| Judge rejection write | `Z = JudgeRejected` **already latched**; `claimed`, empty `o`; atomically `failed` and `judge-rejection` | Both or neither appear: J4, J7 |
| Timeout hold | `Z` is that limit; cleanup done; `claimed`, empty `o`; append that timeout | State stays `claimed`: J4, J7 |
| Indeterminate hold | Outcome unresolved, or a failure or attestation write uncertain; writers quiescent; `claimed`, empty `o`; append `indeterminate` | J4; no cause is asserted |
| Proposal | `run`, Live, Judge accepted, quiescence verified, other required work done; `claimed`, empty `o` and `w`; insert `w` | Row **stays `claimed`**; not accepted |
| Decision | Proposal commit confirmed; first later reading is Live; atomically `d = timely(w, t)`, add to `H` | The guard is exactly J6 |
| Decision refused | That step is not Live; `d` is `lost` | `H` is unchanged |
| Attestation | Same Controller holds `timely(w, t)`; `claimed`, empty `o` and `v`, exact `w`; atomically insert `v` and set `succeeded` | J5 follows from J6 |
| Write fails or is unknown | Refuse; never exit 0; keep committed evidence; resolve after writer quiescence | Either the matching row above or no change |

The resulting order within a run is:

- always: spend, authorize, claim, launch;
- on failure: latch, then failure write;
- on timeout: latch, cleanup, then hold;
- on success: proposal commit, decision, then attestation.

While a latched failure's write is outstanding, no hold is started. If that write
proves uncertain, only `indeterminate` may follow, and only on a row that is still
`claimed` and unheld. A timeout is never inferred from write delay.

There is no direct transition to `succeeded`. Observations are append-only and never
replaced. A hold and an attestation are serialized: if the hold is first, attestation
fails its guard; if attestation is first, the row is no longer `claimed` and cannot be
held. Attestation may finish after `D`, but only for a decision already made in time.
It takes no new reading and completes no missing work. CLI success requires a confirmed
attestation.

### Crash and recovery

**Crash or exit.** Volatile state is lost, including an unwritten failure cause or an
unattested timely decision. `p` cannot rise, and `q`, `n`, `H` and `Z` are history. An
in-flight request or write may still take effect until quiescence, as covered above.
J holds.

**Repeat run on a spent marker.** It refuses dispatch. Before returning, it attempts
bounded recovery only if all of these guards hold:

- exclusion proves that there is no live owner;
- all writers and launch requests are quiescent;
- owned processes are quiescent, except under the Windows exception;
- the existing verified store opens **without creation**.

Windows uses the locked, pinned spent slot. Linux uses the stable private root and spent
marker, plus exclusion against a live owner; the marker's existence alone does not prove
exclusion. Recovery then has these cases:

| Durable state | Recovery effect |
| --- | --- |
| Accepted success | Preserve, even if its acknowledgement was lost |
| Bare or mismatched `succeeded` | Preserve, do not accept, keep fenced |
| `claimed`, empty `o`, with or without `w` | Append `indeterminate` if writable |
| `claimed` with an observation | Preserve the first observation |
| `absent`, `ready` or `failed` | No change |
| Guard, storage or schema check fails | No change; refuse and keep fenced |

Recovery never resets the marker, authorizes, claims, launches, decides, attests, or
infers a cause or timing. Only `o` can change, and only to `indeterminate` under the
hold guard, so J holds. A second recovery finds `o` nonempty and changes nothing.

**Marker lost before confirmation.** `U` may settle to `F`. J1 then gives `p = q = 0`
and `r = absent`, so a later run may make the first spend.

**Concurrent runs.** They interleave the transitions above. M admits one winner, T
serializes writes, and stages are never shared or rebuilt from stored data.

## 6. The exceptions preserve J

**Stalled disk.** A write that never returns is never confirmed. It cannot supply `own`,
`auth`, `grant`, a decision or exit 0. Its effect may land later, which the "late or
unknown" rows already cover. While it is outstanding its writer is not quiescent, so no
`indeterminate` hold is added; a repeat run that cannot establish exclusion and writer
quiescence refuses and leaves the epoch fenced. Only exit time is lost.

**Windows descendants after a crash.** A survivor comes from the one launch already
counted in `q`. By L and I it cannot request a launch or alter the marker or store, so
`p`, `q`, `n` and all evidence are unchanged. The restarted run has `s = none`, since
`m = S`, and can append only `indeterminate`. That hold does not say the survivor is
gone. Recovery never proposes or attests, so a survivor cannot be present behind a
success that skipped the quiescence guard. Without I this argument fails, which is why
the gap must close before any real agent runs on Windows.

## 7. Conclusion

By induction, J holds in every reachable state.

- **R1.** Creation requires an in-flight request. By J2, that request followed confirmed
  authorization and claim of the same `B`.
- **R2.** By J1 and J3, `n <= q <= 1`. Unknown outcomes never increase `p`; they are
  held or fenced, not retried.
- **S.** An accepted row has matching `v`. By J5 and J6, it records a decision made
  strictly before `D`, after the proposal was durable. Proposals and fenced legacy
  successes do not qualify.
- **F.** By J7, a specific cause recorded under this contract is the first one latched,
  and it was latched before its write began. Imported evidence is outside F.

This is safety, not liveness: an epoch may stop without a dispatch or a result.

## 8. Independent conformance evidence required

The proof assumes section 1 and the guards in section 5. Before offline M0 acceptance,
independent review and automated checks must tie both to the actual Rust implementation.
ADR 0017 holds the exact cases, timings and expected rows.

**Review of the code**

1. Every launch consumes the sole grant. No path bypasses the marker, binding check or
   success pairing, and no error path advances authority or retries.
2. Expiry, both failure latches, launch authority and confirmation share one lock, with
   no I/O under it and no stale or pre-commit reading.
3. Every store guard is rechecked in its transaction. Every success read validates the
   pair. Migration preserves old evidence and never synthesizes timing.
4. Recovery implements the section 5 guards on each OS. Only the two named exceptions
   are used.

**Checks on each OS, using production transitions and the real store**

| ADR 0017 evidence | Supports |
| --- | --- |
| Blocked Git, blocked final write and in-time control, with observed SQLite contention | Bounded refusal, wall-timeout hold, S |
| Separate red-first delayed Engine and Judge writes, with the cause latched before D and polled at or after D | F; no timeout replaces a failure |
| Confirmation at `D - 1 ns`, `D` and `D + 1 ns` after a real commit, including a late timer; failures first observed at or after D | The Live guard, J6 |
| Supervisor property sequences checked at every prefix against an independent first-cause rule | Latch order, ties, irrevocability |
| Seeded, replayable worker and Supervisor interleavings, detecting either latch moved after its write | J7 ordering |
| At least 100 real Controller kills across the four named barriers, each followed by two restarts | Crash and recovery cases, R2, S |
| Repeat run on each case's spent epoch | Refusal, no second dispatch, unchanged evidence |

Setup failures and missed synchronization do not count as evidence. A separate model
cannot stand in for the production failure path.

**What remains assumed.** These checks sample behavior; they do not prove M, T, L, C, O
or I in general. Process kills do not exercise power loss, so flush durability across
power failure rests on M and T. Containment and isolation need separate evidence from
the real runtimes.

This proof does not establish Judge correctness, hostile-workload isolation, restored
epochs, automatic reconciliation or production safety.
