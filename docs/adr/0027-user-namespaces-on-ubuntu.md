# 27. Let only the Harness create user namespaces on Ubuntu

Date: 2026-12-22
Status: Proposed. The owner approved the approach on 2026-12-22. It takes effect only when an independent reviewer has confirmed the cause
Extends: ADR-0002 The second supervised Judge session

## Context

On Linux the Harness starts the inner Judge in its own user namespace, so that it can find and end every process of that run. On GitHub's Ubuntu 26.04 runners the Harness stops after the Engine ran. A report from such a runner on 2026-12-22 shows why. `kernel.apparmor_restrict_unprivileged_userns` is 1. When the acceptance test started `unshare`, AppArmor moved it to the profile `unprivileged_userns` and denied it `sys_admin`. The same call by hand ends with `write failed /proc/self/uid_map: Operation not permitted`. Without `--map-current-user` and the PID namespace it works. `bwrap` with the namespaces of the reference Judge works too, because Ubuntu ships a profile for it. An independent reviewer has not confirmed this yet. A user on a default Ubuntu would meet the same block.

Ubuntu has this block for a reason: user namespaces give an ordinary user access to kernel code that has often had faults that lead to administrator rights.

## Decision

1. An AppArmor profile allows the Harness, and nothing else, to create user namespaces.
2. Never turn off `kernel.apparmor_restrict_unprivileged_userns`, neither in CI nor in the instructions.
3. CI installs the profile in its own workflow step. `scripts/setup.sh` does not: [setup](../../tests/shell/setup.spec.md) never needs administrator rights.
4. The README describes the profile as one manual step for an administrator on Ubuntu, done once.
5. Without the profile the Harness still refuses to run, as today.

## Considered options

- **Turn the restriction off in CI.** Rejected: CI would then prove something that a user's machine does not allow.
- **Allow `/usr/bin/unshare` for everyone.** Rejected: any program could then use it to get around the block.
- **Run the inner Judge without a namespace.** Rejected: the Harness could no longer prove that every process has ended.

## Open points before it lands

- An independent reviewer confirms the cause on a hosted runner.
- The runner has no profile for `unshare`. The step must show that the Harness's profile still applies to the `unshare` that it starts.
- A profile names a program by its path. The path in CI and the path on a user's machine differ, so both need a trial.
- `bwrap` may be a way without any new profile, and so without the manual step. The owner has not decided on it. A trial must show that it still lets the Harness find and end every process.
