# M0 executable acceptance: pinned fake engine

This is the private offline fixture contract for Round 40 steps 6–7. The authoritative on-disk docs, including Round 61, remain unchanged. It is not permission to run a real engine or to promote M0.

## Binding and containment

- Build and invoke the real harness binary by absolute path, not a replacement wrapper. Provision the approved absolute path of the fixture's inert executable in the isolated acceptance build through the private compile-time input ADH_BUILD_ENGINE_PIN. A normal build without an approved pin fails closed for run. Runtime environment and ambient PATH may neither select nor replace an engine. The fixture changes only the pinned executable, not the real resolver, authorization path, storage, supervisor, or policy.
- Fixture and witness paths live beneath a fresh, exclusively created private and stable sandbox parent. No escaping path, credential, network, production engine, or data outside the owned fixture may be used. Independently check the fake by invoking its non-task self-check directly; require it to leave the task witness untouched. An invalid fixture, build failure, self-check failure, or partial observation is not the intended red.

## First executable red

From a throwaway Git repository invoke the real binary as harness run with one nonblank synthetic task argument containing a space. Demand the actual task witness from the pinned fake, with the exact task received as one argument. On the existing stub, the real harness process starts and exits but produces no task witness. Require a named missing-witness assertion as red, not a compile, spawn, or fixture error. Use the same test and witness on green. Do not ignore this test or claim the missing witness is a passing control.

## Early CLI controls and eventual acceptance

Bare harness remains a silent successful smoke control. Missing, blank or extra task arguments are usage errors. A well-formed task with execution unavailable is a distinct nonzero refusal, without dispatch, false success or task echo. These controls may pass while the end-to-end case remains red; report that separation.

An eventual end-to-end green also needs real worktree, Judge, durable SQLite authorization and run state, supervisor, and restart evidence under the immutable docs. The fake merely stands in for the engine process. No task may dispatch without durable authorization, or dispatch again after a crash or restart for the same attempt. Unknown outcomes pause for reconciliation. CLI parsing, the fixture self-check, or a fake engine witness alone do not satisfy Round 61.
