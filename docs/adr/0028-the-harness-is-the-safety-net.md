# 28. The Harness is the safety net; CI is a temporary stand-in

Date: 2026-12-22
Status: Accepted (owner decision, 2026-12-22)
Extends: ADR-0001 The hand-built judge

## Context

A user installs the Harness on one computer with one operating system. Someone who forks the project may build it on one system too. Neither has CI on three systems, and the Harness must still catch every bad change. Today several checks are complete only when CI has run on Linux, Windows and macOS, because the Harness that will run them is not built yet.

## Decision

**Every check must hold alone on a single machine, on each supported operating system. No check may rely on CI or on another operating system to catch what it misses.**

- CI stands in for the Harness until the Harness runs the checks itself. It may repeat a check. It may never be the only place where a check is complete.
- Each system protects itself. On each system, that system's checks and tests must catch every fault in the code that this system compiles.
- One machine cannot run another system's code. A check that meets a change in such code names it as not judged on this system. It never passes it silently, and never counts it as checked. Code for a system is accepted only by the checks on that system.
- A check that cannot run fails. It is never skipped, and "it passes in CI" is no reason to let it pass.
- Every later check and ADR must comply with this rule, or be changed until it does.

## First consequence: mutation testing

On each system, the tests of that system must catch every planted bug in the code that this system compiles. A bug that Windows misses fails on Windows, even when Linux catches it. [ADR-0025](0025-mutation-testing-on-every-system.md) gives the details.

## What does not comply yet

These checks were reviewed against the rule on 2026-12-22. Each fix needs its own spec, test and review.

| Check | What it needs from CI or another system | Fix |
|---|---|---|
| Mutation testing | Runs on Linux only. Setup does not install its tool on macOS. | The strict rule above, on all three systems |
| The Judge's own tests | The suites `audit`, `red_first` and `mutants` run as Rust tests on Linux only. In a sample on Windows, 12 of 37 planted bugs in the Judge went unnoticed. | Run them on every system |
| Everything beyond `just check` | The hooks run lint and `just check`. Nothing local runs the audit, red-first, mutation testing, the shell suites and the proofs together. | One command that runs every check on a fresh copy of the commit and gives one verdict. CI and later the Harness call the same command. |
| Skipped shell cases | Some cases are skipped on Windows, and `just no-skips` is not run there. | Give a case a Windows form where the situation can occur. List the others by name as impossible on Windows, and run `no-skips` everywhere against that list. |
| Red-first | Each system judges its own tests fully. Only the combined report notices a declaration for a test that no system compiles. | Report such a declaration as not judged on this system. The combined report stays an extra for this repository. |
| Audit | It compares the tests that this system compiles, so on Linux it does not notice that a Windows-only test was removed. The file rules cover every file. | Name each changed test file that this system does not compile as not judged |
| Approval of declared exceptions | The audit accepts a declaration. Only GitHub's review and branch protection turn it into an approval. | The Harness keeps the owner's approvals itself, where an Engine cannot reach them. This needs its own ADR. |
| Tools on PATH | Setup checks the installed tools once. CI hides a later change, because each run installs them again. | The planned M0 preflight rechecks each tool before it is used |
| Kani | Runs on Linux, and by its pins on macOS, which has not been tried yet. Not on Windows itself | Run it in WSL2 on Windows, and fail when WSL2 is missing. The owner approved this requirement on 2026-12-22, for Kani only. Kani cannot prove Windows-only code, so property tests and planted bugs cover that. |
| TLC | Runs on all three systems since the same day. macOS has not been tried yet. | Try it with the macOS build |
| Tests of this project that start a sandbox, when the reference Judge runs them inside its own | On restricted Ubuntu a nested sandbox is not available, so they pass only outside that Judge | Run them in a disposable VM on the same machine, and fail when the VM is missing. The owner approved this on 2026-12-23 ([ADR-0031](0031-system-bubblewrap-is-the-linux-sandbox.md)). |
| Crash and deadline proof | Runs on Linux and Windows, not on macOS | It comes with the macOS controller |

Clippy, formatting, the supply-chain check, the fitness rules and the gate already hold on one machine for the code it compiles.

## Considered options

- **Accept a fault that at least one system catches.** Rejected by the owner: a user on the other system would have no protection.
- **Keep CI as the final authority.** Rejected: users have no CI.
- **Hooks alone.** Still rejected, as in [ADR-0001](0001-hand-built-judge.md): an Engine on the same machine can skip a hook. The Harness runs the Judge from outside the Engine.

## Consequences

- Branch protection and the required CI jobs stay until the Harness runs these checks itself.
- Tests must exist on every system for the code that it compiles. Checks take longer on Windows and macOS than one Linux run did.
- D9 of [round 60](../grill/grill-notes.md#round-60-second-judge-session-plan-decisions) and the CI placement in [ADR-0002](0002-second-supervised-judge-session.md) (mutation testing on Linux only) no longer stand.
