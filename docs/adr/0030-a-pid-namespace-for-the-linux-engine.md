# ADR 0030: Run the Linux Engine in its own PID namespace

Date: 2026-12-22
Status: Accepted (owner decision, 2026-12-22). Not built yet
Supersedes: the Linux process group part of ADR 0011

## Context

ADR 0011 says: "Linux uses a process group under the existing
network-denied cleanroom; its fixture is trusted not to escape the group."
A process leaves its group with one call to `setsid`. Terminate signals only
the group. The checks for remaining processes also look only at the group.
So a process that left survives the stop, and the Harness reports that
nothing is left.

The gap was accepted because the inert test Engine is trusted. A real Engine
is not a trusted fixture, so that reason no longer holds.

## Decision

1. **Each Engine run gets its own PID namespace.** The kernel kills every
   process in it when its first process ends
   ([pid_namespaces(7)](https://man7.org/linux/man-pages/man7/pid_namespaces.7.html)).
   A new session or process group does not leave the namespace.
2. **Stop ends the first process of the namespace.** The Harness reports
   success only when the whole namespace is gone.
3. **No namespace, no launch.** When the system refuses one, the Harness does
   not start the Engine, and says why. It never falls back to the group
   alone.
4. **Ubuntu comes first.** Ubuntu restricts user namespaces, which this
   needs. The AppArmor profile that allows only the Harness to create them
   (ADR-0027) must be in place first, after an independent review confirms
   the cause. The system-wide restriction is never turned off.
5. **Red first.** A test in which a `setsid` child survives terminate must
   fail before the fix.

The rest of ADR 0011 stays. The inner Judge already starts its programs in
their own PID namespace. The design of the change comes with its own review.

## Considered options

- **Keep the process group and trust the Engine.** Rejected: this is the gap.
- **Search `/proc` for processes that left.** Rejected: a process can start
  another one between the search and the signal.

## Consequences

- A Linux system without user namespaces cannot run an Engine.
- A process that a service outside the namespace starts on request is still
  not contained. ADR-0029 defers these attempts to M1, before any real Engine
  runs.
