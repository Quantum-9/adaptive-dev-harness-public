# 23. The macOS M0 controller

Date: 2026-12-22
Status: Proposed. **Needs the owner's approval** before any merge.
Extends: [ADR-0015](0015-controller-judge-and-timeout-policy.md),
[ADR-0016](0016-managed-candidate-run-lifecycle.md),
[ADR-0017](0017-whole-run-deadline.md)
Replaces: the macOS rules in [ADR-0018](0018-self-contained-acceptance.md)
("macOS has no M0 controller", pinned refusal, and the macOS meaning of
`task.ok`), and "Keep macOS on ordinary refusal coverage only" in ADR-0017.

## Context

The owner put macOS back into M0 on 2026-12-22. The two rules stay the same:

1. **No false success.** The run reports success only for a finished, accepted
   and durably recorded result.
2. **No second dispatch.** One attempt starts the Engine at most once, also
   after a crash or a restart.

macOS lacks what the other two controllers rely on:

| Need | Linux | Windows | macOS |
|---|---|---|---|
| Hold every descendant | PID namespace, process group | Job Object | Only process groups and sessions, which a process can leave with `setsid` |
| Kill the family when the controller dies | Parent-death signal, `bwrap` | Kill on last handle close | Nothing built in |
| See orphans | Subreaper, `/proc` | Job accounting | Orphans go to `launchd` |

## Decision

Two kinds of family, one warden for both, and refusal whenever the evidence is
incomplete. The code is in `crates/harness/src/mac_launch.rs`. It adds no unsafe
code.

### Sealed family: the Engine and the inner Rustfmt

Run the program under `/usr/bin/sandbox-exec` with a fixed profile that denies
`process-fork`. The kernel applies the seal to the process itself, `exec` keeps
it, and no process can remove it. `fork` and `posix_spawn` share one kernel
path, `fork1`, which [makes this check](https://github.com/apple-oss-distributions/xnu/blob/main/bsd/kern/kern_fork.c).
The family is therefore exactly one process, so `setsid` leads nowhere. The
profile also denies job creation, Mach service lookup, the network and signals
to other processes, because each could make another process act for the Engine.

A small shell inside the seal writes the receipt `S` and then becomes the
program by `exec`. Without exactly this one byte the result is uncertain.

**Check the seal on every run.** Before the reservation, start a sealed shell
that tries to fork. Continue only if the receipt arrives and the fork fails. If
`sandbox-exec` is missing, changed, without effect, or refused because the
Harness already runs in a sandbox, refuse. Nothing is reserved or created.

### Trusted family: the pinned Git

Git needs child processes, so it is not sealed. It is a trusted, pinned tool
and never runs content from the candidate. Start it with automatic maintenance
off, because that can move to a session of its own.

### The warden

Each command runs under a fixed `/bin/bash` script, the warden, in a new process
group. The warden is the direct child of the controller.

- **Channel.** A socket pair is the warden's standard input. The warden and
  everything below it inherit one end. The controller holds the only copy of
  the other.
- **Start.** The warden starts nothing until it reads `GO`. The controller sends
  `GO` only after it has recorded the family under the Supervisor lock and the
  deadline has not passed.
- **Controller death or forced stop.** The channel closes. The warden kills the
  command by PID and by group, then itself.
- **Normal end.** The warden waits for the command and for its group to empty.
  It passes on exit codes 0 to 125. For a signal, a code of 126 or more, or a
  failed `exec`, it kills itself, so the controller sees an abnormal end.
- **Quiet** means that the warden has ended **and** the channel reports end of
  file. A process that left the group still holds the channel, so it blocks
  this proof. It cannot be named or killed safely, so the run waits for its
  limit and then refuses.

### Durable state

Use the Linux reservation: an exclusive `attempt.reserved` marker and two file
locks. The warden and everything below it inherit the locked marker, so a
restart cannot take the lock while any holder lives. It refuses and changes
nothing. Once the lock is free it records `indeterminate`, as on Linux.

On macOS `fsync` does not flush the drive. Rust's `sync_all` uses
`F_FULLFSYNC`. Set and read back SQLite's `fullfsync` and
`checkpoint_fullfsync` on every connection.

### Judge

Only the sealed inner Rustfmt check runs on macOS. Exit 0 accepts, 1 rejects and
anything else is uncertain. The full reference Judge starts many processes and
cannot be sealed, so a build that pins it refuses on macOS before the
reservation.

## Why the two rules hold

**No second dispatch.** The Engine starts only after `GO`. `GO` needs a claim,
the claim needs the marker, and the marker can be created only once and is
flushed first. No path deletes it. A crash before the marker has dispatched
nothing. After the marker, every later run finds it and can only refuse or
record a hold. A warden whose controller died before `GO` starts nothing. One
whose controller died after `GO` belongs to the one permitted dispatch.

**No false success.** Success needs, in this order: a certain exit 0 of the
Engine with its receipt, a quiet Engine family, captured and replayed bytes, a
certain exit 0 of the sealed Rustfmt, an unchanged replay, no live family, and
the proposal, timely decision and attestation of ADR-0017. Each missing or
uncertain step returns an error. Errors never write `succeeded`.

**Recorded cause.** Only a certain nonzero exit records an Engine failure and
only Rustfmt exit 1 records a rejection. All other ends stay `claimed`, with a
hold for a passed limit or `indeterminate`.

This assumes a working kernel, Seatbelt and local APFS disk, one user, a
trusted preparer and pinned tools, and no tampering by an administrator or by
another process of the same user.

## What macOS cannot guarantee

The owner decides on each of these. None allows a false success or a second
dispatch.

1. **An Engine that starts processes.** The seal forbids them, and macOS offers
   no supported way to hold them all. A real Engine needs them, so
   **no real Engine may run through this controller on macOS**. That needs its
   own design, for example a virtual machine.
2. **The warden itself.** If something outside the run kills or stops only the
   warden, a sealed command can keep running until it ends by itself. The run
   refuses, and so does every restart while that process holds the marker.
3. **A Git helper that hides.** A helper that leaves the group **and** closes
   every inherited descriptor would not be seen. The pinned Git does not do
   this. A different Git needs this checked again.
4. **`sandbox-exec` is marked deprecated by Apple.** If a macOS update removes
   or changes it, the check on every run refuses. macOS support then stops
   until there is a new design.
5. **No nesting.** Inside another Seatbelt sandbox the Harness refuses.
6. **Stalled disk.** The limit accepted in ADR-0017 for the other systems.

## Proof obligations

The same as on Linux and Windows, on real hosted macOS, with tests by a blind
Tester:

- **Acceptance.** The Linux and Windows requirements of ADR-0018: one real
  supervised dispatch, exact witness, sealed Rustfmt Judge, linked worktree, one
  `succeeded` row, and a refused replay that changes nothing.
- **Deadline.** The complete ADR-0017 table, both delayed-write regressions,
  properties, seeded simulation, and at least 100 confirmed controller kills
  across all four barriers, each with two restarts. `just deadline` then runs
  on all three systems and `ci.py` accepts macOS.
- **Seal.** `fork`, `posix_spawn`, `setsid` followed by a fork, and a `launchd`
  job each fail inside it. With a seal that has no effect, the run refuses and
  creates nothing.
- **Warden.** Kill the controller before `GO` and while the Engine, Git and
  Rustfmt run. No process survives 3 seconds, there is at most one witness, and
  every restart refuses.
- **Escape.** A Git forwarder that leaves a helper in its own session makes the
  run refuse. While the helper lives, a restart changes nothing. Afterwards it
  records `indeterminate`.
- **Certain ends only.** A signal, exit 126 and above, a missing program, and a
  missing or longer receipt never give success, `failed` or a rejection.
- **Durability.** Both SQLite settings read back as on.
- **Terminal.** One run from an interactive terminal, because the warden uses
  shell job control.

Mutation tests run on Linux, where this module is not built. It needs the same
mandatory review as Windows-only code
([round 60, D9](../grill/grill-notes.md#round-60-second-judge-session-plan-decisions)).

## Considered options

- **Keep the refusal.** Safe, but macOS stays outside M0.
- **Process group only.** A process leaves it with one `setsid` call.
- **Follow descendants by polling.** A short-lived parent between two polls
  hides its child.
- **A `launchd` job per run.** It holds descendants better, but registers jobs
  on the user's machine and outlives the controller.
- **Private kernel interfaces** (coalitions, asking which sandbox a process is
  in). Undocumented, and they need unsafe code that `harness-os` has no room for.
- **Endpoint Security.** Needs an Apple entitlement and administrator rights.
- **A virtual machine.** The strongest choice and the likely one for real
  Engines, but far too large for this inert fixture.
