# 1. The hand-built judge

Date: 2026-12-10
Status: Accepted
Extended by: ADR-0002 (second supervised Judge session), ADR-0028 (every check holds on one machine)

Scope: The whole Judge bootstrap through the step 24 merge ([rounds 54–59](../grill/grill-notes.md#round-54-judge-session-pre-flight-2026-12-10-fresh-eyes-grill-before-bootstrap-step-1)), including [CI's fresh Cargo and rustup homes and PATH before `just`](../../scripts/ci-env.sh) and [`multiple-versions-include-dev = true`](../../deny.toml) so duplicate crate checks cover dev dependencies.

## Context
Agents will write almost all of this repo's code. If an agent can write or loosen the checks that judge its work, a green result means nothing: self-improving agents reward-hack their own checks. The design record makes the judge part of the immutable core ([grill notes](../grill/grill-notes.md), rounds 40-42, 49, 54, 55).

## Decision
The owner supervises the Judge's construction and approves the changes after review. Once built, the Judge is part of the immutable core. Agents can propose changes to the owner.

- [Rust](../rust.md) and [shell](../shell.md) have separate enforcement pages. The [justfile](../../justfile) exposes the full gate as `just check`.
- Three [Git hooks](../../.githooks/) split the work by cost. Pre-commit runs `just lint`, commit-msg checks for a non-blank `Why:` reason and pre-push runs `just check`. Keeping tests out of pre-commit allows a red-first commit.
- [CI](../../.github/workflows/ci.yml) runs `just ci` on Windows, macOS and Linux for every PR and push to main. It includes the full gate, shell tests and proofs. Linux and macOS also reject skipped shell cases. Superseded runs are cancelled. A separate daily run checks dependencies on main.
- [CODEOWNERS](../../.github/CODEOWNERS) names the owner on protected paths.
- The [toolchain file](../../rust-toolchain.toml) selects Rust. [Setup](../../scripts/setup.sh) maps each supported host to release assets, checks the Windows MSVC host and installs the hooks. Local and CI installs verify the same [plain-line pins](../../.config/pins.txt) before unpacking or executing downloads. The [pin update procedure](../rust.md#updating-a-tool-pin) records provenance in the bump commit.

Two parts are GitHub repository settings, not files:
- branch protection on `main`: PR required, CI on all three OS required, PR branches up to date with `main` before merging, no force-push, no deletion, linear history, applied to admins;
- rebase-merge only, so every commit's `Why:` and the red-first test commit survive on `main`.

## Considered options
- **Agents build the judge from a spec.** Rejected: they would write what grades them.
- **Tests in the pre-commit hook.** Rejected: it blocks red-first commits.
- **Squash merge.** Rejected: it erases each commit's `Why:` and the red-first commit.
- **Linux CI per PR, Windows and macOS nightly.** Proposed in round 51, overridden by the owner in round 52. Technical reason to keep all three: process-tree control (Job Objects on Windows, process groups on POSIX) is OS-specific, and `harness-os` is tested on all three runners.
- **Hooks only, no server-side protection.** Rejected: agents run on the same machine, and hooks can be skipped.
- **A lint ratchet.** Rejected: it adds nothing to a repo that is clean from its first commit.

## Consequences
- GitHub requires zero approvals until bootstrap step 7: the owner authors the judge PRs, and GitHub doesn't let authors approve their own PR. Drawback: GitHub records no approval; the owner's in-session approval is the only human check until agents open PRs under their own bot identity and code-owner review is switched on.
- Every PR uses runners on three operating systems. Requiring up-to-date branches adds CI runs after each rebase onto `main`.
- Every Judge change needs the owner's approval. After this PR merges, each Judge change also needs its own ADR under [round 57 Q3, ADR scope](../grill/grill-notes.md#round-57-owner-decisions-2026-12-10-closing-the-first-judge-session).
- Pre-commit and pre-push check the working tree, which can differ from the staged files or the commit being pushed. Required CI checks the committed revision.
