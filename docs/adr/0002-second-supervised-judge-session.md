# 2. The second supervised Judge session

Date: 2026-12-14
Status: Proposed
Extends: ADR-0001 The hand-built judge

Scope: The five scripted Judge parts that [round 54 Q3](../grill/grill-notes.md#round-54-judge-session-pre-flight-2026-12-10-fresh-eyes-grill-before-bootstrap-step-1) and [round 55 items 2–3](../grill/grill-notes.md#round-55-drift-check-2026-12-10-independently-reviewed-owners-fixes) leave to this session. One ADR covers the whole session, as [ADR-0001](0001-hand-built-judge.md) covered the bootstrap (round 57 Q3, ADR scope). The owner settled the plan in [round 60](../grill/grill-notes.md#round-60-second-judge-session-plan-decisions). Each part has a behaviour spec:

1. [Diff audit](../../tests/shell/audit.spec.md)
2. [Red-first check and red-commit marker](../../tests/shell/red-first.spec.md)
3. [Mutation testing with survivor triage](../../tests/shell/mutants.spec.md)
4. [Fitness tests](../../tests/fitness/fitness.spec.md)
5. [Claude Code command timeouts](../../tests/shell/claude-guard.spec.md); the planned guard is replaced by [agent isolation](../agent-isolation.md) (round 60, decision A)

Out of scope (round 55 item 3): cargo-shear, the file-size fitness test, the `deny_unknown_fields` audit, the duplicate-fact check, the ADR audit beyond the protected-path reference and file check (round 60, ADR use), the new-dependency `Why:` check, every M0 and M1 item (environment preflight, tool identity, OS sandbox) and the procedural-macro idea from the step 23 follow-ups.

## Context

This proposal records the design at the start of the second supervised session. Its historical gaps, provider choices and measurements do not attest to the configuration or verification status of a new checkout. The [development snapshot policy](../../README.md#review-and-release-boundary) governs the treatment of historical exceptions.

The first supervised session established the gate, hooks, CI and branch protection. At that point five gaps still required manual review:
- `clippy::allow_attributes` misses an inner `#![allow]` (round 56 E1), and reviewers check comments against G8 "until the S2 diff audit" ([good-code G8](../good-code.md#g8-no-comments)). The round 58 Q1 shadow configs can change a check's result without changing any code.
- G10 asks for red-first tests and mutation triage. Reviewers originally checked red-first evidence manually. Mutation testing had not yet been configured. Round 56 B left the red-commit bisect marker to this session.
- The `rust.md` rows for dependency direction, lint inheritance and the `harness-os` fence were scheduled for S2. Without a `harness-os` crate, checking the workspace alone could not exercise the boundary.
- Nothing in an agent's own Engine stops it from loosening a check. Native Windows has no OS sandbox ([round 55 item 2](../grill/grill-notes.md#round-55-drift-check-2026-12-10-independently-reviewed-owners-fixes)), so Claude Code's deny rules and hooks slow an agent down but do not stop it. The real boundary arrives with the M1 role sandbox. Round 60 decision A replaces that guard with OS-user isolation, the only kind of boundary the [sandboxing docs](https://code.claude.com/docs/en/sandboxing) say limits Claude Code itself.

The preceding supervised bootstrap measured 682 non-blank Judge lines, including 495 shell lines. Crossing the review alarm of about 700 lines triggers the round 59 Q15 size report, not a demand to compress code.

## Decision

PR checks use the actual PR head and base SHA with full history (`fetch-depth: 0`). Each history check runs as `sh scripts/NAME.sh BASE` through a one-line `just` recipe, with a log under `target/NAME/` and gate-style results.

1. **Diff audit (D1–D2).** Report suppressions, comments outside G8, lost tests, shadow configs and every change on a CODEOWNERS path. Each finding needs its own `Audit: KIND PATH — REASON` in the commit that introduces it. Each `protected-path` reason names an ADR present in the base or PR. Only undeclared findings fail a completed audit. An incomplete check fails closed. The declaration requests an exception. The owner approves it through review and merge and checks the ADR's substance.
2. **Red-first (D3–D4).** Each new Rust regression needs a `Red: <binary-id> <test-name>` in its introducing commit. Verify every result there and at head. Declare passing controls separately for review. Bisect skips red commits. Shell red-first evidence stays with reviewers under [G10](../good-code.md#g10-tests-prove-behaviour). Round 54 step-1 change 10 bans attribution trailers. `Why:`, `Red:` and `Audit:` are allowed.
3. **Mutation testing.** Run pinned `cargo mutants --in-diff` on the Rust diff. Require a meaningful test or unambiguous reviewed triage for every current miss. Report timeouts and unviable mutants separately as detected. Reject baseline and tool failures.
4. **Fitness (D5–D6).** Rust tests in `crates/fitness/tests/` compare Cargo's resolved internal edges against one list in both directions (F4–F5). Use `serde_json` for metadata. Pinned Cargo omitted lint tables, so use `toml` only for those. Check inheritance and the workspace forbid, and apply the [source cap](../../tests/fitness/fitness.spec.md#rules) only under `harness-os/src/`. Exercise real and fixture workspaces.
5. **Command timeouts (D8) and agent isolation (decision A).** Pin `BASH_DEFAULT_TIMEOUT_MS` and `BASH_MAX_TIMEOUT_MS` in [project settings](../../tests/shell/claude-guard.spec.md#project-settings) and prove they win over larger user and shell values in owner-supervised scratch clones. The planned guard (deny rules, PreToolUse and PostToolUse hooks, read allowlist, effect check and live loosening proof) is dropped: hook-based guards only slow an agent down. An OS boundary contains agents instead. The first plan for a separate Windows user was retired for the build. The [agent isolation plan](../agent-isolation.md) instead specifies disposable Docker Sandboxes, which require independent validation before the offline M0 rehearsal ([round 60, decision A, item 5](../grill/grill-notes.md#round-60-second-judge-session-plan-decisions)). D7's `--setting-sources user` launch is withdrawn with the guard, because it would also drop the timeout pins.

**CI placement (D9).** [ADR-0028](0028-the-harness-is-the-safety-net.md) replaces the Linux-only placement of mutation testing below. Audit and red-first run on Linux, Windows and macOS. Fitness runs on all three through nextest in `just check`. The PR workflow runs mutation testing on Linux only. **Look at this again as soon as any code is compiled only on Windows**, as much of `harness-os` will be, because a Linux run never builds its mutants. `just mutants` keeps working on Windows. The original plan omitted macOS mutation runs for cost (round 59 Q11); this is not a current pricing claim.

**Ownership.** Add `/.claude/` (the timeout pins), `/docs/agent-isolation.md`, `/crates/fitness/` and `/tests/fitness/` to CODEOWNERS, and `/docs/grill/judge-bootstrap.md`, because it lists the Judge's open bugs. Protect both the crate and the [fitness spec](../../tests/fitness/fitness.spec.md). Every Judge spec must have an owner.

## Considered options

- A PR-wide red marker can hide a second regression introduced green. Compare each commit with its parent using the same nextest listing as the audit.
- Counting `#[test]` lines misses filtered and renamed tests. Listing reflects what a particular runner can actually execute.
- Rejecting every finding would prevent legitimate Judge changes. A non-required report lets undeclared changes through.
- A Claude Code guard of deny rules, hooks and an effect check. Rejected by decision A: it slows an agent down but cannot stop one, it covers only Claude Code, and its own supervision flag (`--setting-sources user`) and nested `claude` launches bypassed it. An OS user limits every Engine.

## Consequences

- **Audit rollout.** The original advisory exception was limited to five protected-path findings that predated D1. It does not transfer to this snapshot or later changes. Require a declaration for every finding and an ADR for every protected-path declaration. An incomplete audit is a failure. Require independent review, owner approval and all audit jobs before merge.
- The Judge's known defects stand in [Open Judge bugs](../grill/judge-bootstrap.md#open-judge-bugs). All of them close before stage0 is tagged.
- **Agent identity.** The earlier bootstrap shared an identity and relied on supervised review. That arrangement is historical, not permission to reuse it. Never share the owner's credentials with agents or transfer prior approvals. Step 7 requires a separate agent identity and required code-owner review (round 54 Q2). Audit lines per week remains a possible future drift metric only.
- **Close at M1** with the Role sandbox. M1's `harness-os` work brings the isolation for users: a separate OS user plus ACLs on Windows, a separate user plus file permissions with bubblewrap or Seatbelt on Linux and macOS, and network egress limits. The guard's open items (the supervision flag, nested `claude` launches, post-hook limits and `CLAUDE_CONFIG_DIR` relocation) disappear with the guard. Required CI and branch protection remain the checks before merge for every Engine, including when local hooks are bypassed.
- Listing intermediate commits and building mutants costs CI time. Share the [listing helper and target directory](../../tests/shell/audit.spec.md#shared-rust-test-listing) with red-first. Reviewers check platform gaps and whether `harness-os` repeats the remaining lint table.
- Review the new Rust dependencies under G11, including cargo-deny. Growth beyond the round 59 Q15 alarm triggers an owner audit.
- In the docs pass, link the deciding ADR in each touched enforcement row and mark only proven checks live. Keep this ADR Proposed until the merge PR.
