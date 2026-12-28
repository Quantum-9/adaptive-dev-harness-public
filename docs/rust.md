# Rust enforcement

How each rule in [good-code.md](good-code.md) is enforced in Rust. Config files carry no comments (G8), so the reason for every setting lives here. Numbers live in their config file, not on this page (G13).

These are rules and configured checks, not proof of a recent pass. The [snapshot policy](../README.md#review-and-release-boundary) distinguishes recorded configuration, manual review and server-side enforcement.

Status:
- **configured**: present in the named tool, hook or workflow; verify it in the target checkout;
- **reviewer-checked**: a reviewer must verify the rule for the change.
- **planned (S2)**: built in the second supervised judge session, before slice 1;
- **planned (Mn)**: arrives at that milestone;
- **not scheduled**: agreed as a goal, with no session or milestone yet; the owner moves it into S2 explicitly.

## Toolchain and build

| Setting | Home | Why | Status |
|---|---|---|---|
| Exact toolchain pin with rustfmt + clippy | `rust-toolchain.toml` | Every machine and CI runner uses the same compiler and lints. | configured |
| `rust-version` equals the pin | workspace `Cargo.toml` | Keeps the declared minimum compiler in sync with the pinned toolchain. | reviewer-checked, automatic check planned (M0) under round 58 Q2 (pinned tools) and round 59 Q1 (shell hardening moves to M0) |
| Edition 2024 | workspace `Cargo.toml` | The current edition; starting fresh costs nothing. | configured |
| Committed `Cargo.lock` and `--locked` for deny, clippy and nextest | [gate](../scripts/gate.sh) | Dependency changes require an explicit lockfile update (G11). | configured |
| Tool release and SHA-256 per platform | [pins](../.config/pins.txt) and the bump commit's `Why:` | Local setup and CI verify the same downloads before running them (G12, G13). | configured |
| `newline_style = "Unix"` | `rustfmt.toml` | Matches `.gitattributes` `eol=lf`; without it the Windows runner's formatting check fails. | configured |
| `cargo fmt --all --check` | [gate](../scripts/gate.sh) | Formatting is never a review topic. | configured |

### Updating a tool pin

1. Check the official release date, compatibility and published advisories. Wait seven days from publication, including for security fixes. The owner reviews the cooldown at bump time. Setup checks the bytes on every run.
2. For each platform in [setup](../scripts/setup.sh), verify the exact asset. Prefer build provenance (`attestation` via `gh attestation verify`), then a publisher's SHA-256 file (`checksum`), then the release API's asset SHA-256 (`digest`). A release attestation alone does not establish build provenance. Compare the downloaded bytes with the chosen digest and cross-check an independent source where available.
3. For the [proof tools](../tests/shell/proof-tools.spec.md) Kani has no Windows asset, so it has no Windows pin. TLC is one file for all systems and publishes no SHA-256. Cross-check it with its release's SHA-1 list and the [nixpkgs hash](https://github.com/NixOS/nixpkgs/blob/master/pkgs/by-name/tl/tlaplus/package.nix).
4. For rustup-init use `https://static.rust-lang.org/rustup/archive/<version>/<triple>/rustup-init[.exe].sha256` with the Windows suffix only on Windows. Cross-check Linux against [docker-rust](https://github.com/rust-lang/docker-rust) and Windows against the [WinGet manifests](https://github.com/microsoft/winget-pkgs). Record the lack of an independent macOS checksum when applicable.
5. Update each affected line in the pin file. Record the publication date, verification method, release and checksum or digest URLs, and cross-checks in the commit's `Why:`. Keep the Rust compiler pin in the toolchain file aligned with the workspace's `rust-version`.
6. Run `sh scripts/setup.sh` with network access. Add the printed folder to PATH and run `just ci`. Verify all three platforms on the PR. Setup checks installed versions by full path. Verification of tools later found on PATH is planned for M0.

## Lints

Clippy runs on all targets with warnings denied, so every warning below is an error. Lint levels live in `[workspace.lints]`; thresholds live in `clippy.toml`.

### Groups
| Lint | Group | Rule | Why | Status |
|---|---|---|---|---|
| `clippy::pedantic` (all) | pedantic | G7 | Strictest standard group; it is set at a lower priority so single lints below can override it. | configured |
| `clippy::missing_errors_doc` = allow | pedantic | G8 | It demands an `# Errors` doc comment; G8 bans doc comments. Error variants are self-describing types (G2). | configured |
| `clippy::missing_panics_doc` = allow | pedantic | G8 | It demands a `# Panics` doc comment; G8 bans them, and G3 bans the panics it would document. | configured |

### Picked individually (restriction lints are off unless named)
| Lint | Group | Rule | Why | Status |
|---|---|---|---|---|
| `unsafe_code` = forbid | rustc | G3 | Unsafe code only in `harness-os` (see below). `forbid` can't be overridden inside a crate. | configured |
| `clippy::unwrap_used` | restriction | G3 | An unwrap crashes on a recoverable error; use `?`. | configured |
| `clippy::expect_used` | restriction | G3 | Same as unwrap, with a message. | configured |
| `clippy::panic` | restriction | G3 | No crash path in non-test code. | configured |
| `clippy::todo` | restriction | G3 | Unfinished code never merges. | configured |
| `clippy::unimplemented` | restriction | G3 | Same as `todo`: a placeholder that panics when reached. | configured |
| `clippy::unreachable` | restriction | G2, G3 | A case that "can't happen" panics if it does; make it unrepresentable or return a typed error. | configured |
| `clippy::exit` | restriction | G3 | `process::exit` outside `main` skips destructors, so the supervisor's Job Object handles and temp dirs are never released; return an error to `main` instead. | configured |
| `clippy::string_slice` | restriction | G3 | `&s[a..b]` panics when an index falls inside a multi-byte character, which engine output can contain anywhere. | configured |
| `clippy::dbg_macro` | restriction | G12 | Debug output goes through `tracing` to logs, not to the terminal. | configured |
| `clippy::print_stdout` | restriction | G3 | Output goes through `writeln!` on a locked handle, so a closed pipe is an error, not a panic. | configured |
| `clippy::print_stderr` | restriction | G3, G12 | Same as `print_stdout`; diagnostics go through `tracing`. | configured |
| `clippy::allow_attributes` | restriction | G15 | Use `#[expect]` for a reviewed suppression so an obsolete expectation fails. An inner `#![allow(...)]` escapes this lint ([ADR-0001](adr/0001-hand-built-judge.md), [ADR-0002](adr/0002-second-supervised-judge-session.md)). | configured for outer attributes; the diff audit reports inner ones |
| `clippy::allow_attributes_without_reason` | restriction | G15 | Every `#[expect]` carries `reason = "…"`. That string IS G15's required `Why:` for the suppression, kept next to it; it is an attribute the compiler checks, not a comment, so it doesn't breach G8. | configured |
| `clippy::wildcard_enum_match_arm` | restriction | G3 | A `_` arm hides a new variant; every case is a decision. | configured |
| `clippy::let_underscore_must_use` | restriction | G3 | `let _ = fallible()` silently drops an error. | configured |
| `clippy::mod_module_files` | restriction | G7 | No `mod.rs`: a file's name says which module it is. | configured |
| `clippy::clone_on_ref_ptr` | restriction | G7 | `Arc::clone(&x)` shows a cheap pointer copy; `x.clone()` looks like a deep copy. | configured |
| `clippy::redundant_clone` | nursery | G1 | Move a value when the original is no longer needed. | configured |
| `clippy::indexing_slicing` | restriction | G3 | Use fallible access such as `get` and handle a missing element, invalid range or absent map key. | configured |
| `clippy::undocumented_unsafe_blocks` | restriction | G8 | Every unsafe block carries its `// SAFETY:` note. | configured |
| `clippy::multiple_unsafe_ops_per_block` | restriction | G8 | One unsafe operation per block, so each `SAFETY:` note covers exactly one claim. | configured |
| `clippy::cognitive_complexity` | restriction (formerly nursery) | G5, G7 | Off by default in either group; without enabling it, its threshold in `clippy.toml` does nothing. Drawback: clippy's docs call it an imperfect metric, so it is a backstop, not a target. | configured |
| `clippy::too_many_lines` | pedantic | G5, G7 | Long functions hide several jobs. Threshold in `clippy.toml`. | configured |

### In tests
[Clippy settings](../clippy.toml) permit unwrap, expect, panic, indexing and slicing in test contexts such as `#[test]` functions and `#[cfg(test)]` modules. A failure there fails the test. A helper outside a test context still needs fallible access and error handling.

### Limits and dependency checks

| Rule | Enforcement and reason | Status |
|---|---|---|
| G5, G7 function length and complexity | `too-many-lines-threshold` and `cognitive-complexity-threshold` in [clippy.toml](../clippy.toml) flag long or hard-to-follow functions. Reviewers judge cohesion. | configured |
| G3 overflow | [Workspace profiles](../Cargo.toml) enable overflow checks in dev and release. A panic exposes unintended wrapping. Use checked arithmetic when overflow should return an error. The broad `arithmetic_side_effects` lint would also flag routine arithmetic. | configured for both profiles, reviewer for recoverability |
| G11, G15 supply chain | `just deny` and `just check` run cargo-deny with `--locked` and `-D warnings` ([gate spec](../tests/shell/gate.spec.md#checks)). CI also schedules `just deny` daily on `main`. The rules below live in [deny.toml](../deny.toml). | configured |
| Advisories | Reject yanked releases, unsoundness throughout the graph, unmaintained direct dependencies and stale advisory exceptions. An urgent exception needs owner approval and a recorded reason. | configured, approval by owner |
| Licences | Apply the permissive allow-list to dependencies including dev-dependencies. The workspace uses `publish = false` for registry publication, not repository privacy. The private-crate exemption in `deny.toml` does not supply a project licence. Unused allowed licences may remain for future dependencies. | configured |
| Bans | Reject duplicate versions including dev-dependencies to limit duplicate builds and audit work. Review every exception. Wildcard versions would admit unreviewed future releases. | configured |
| Sources | Deny unknown registries and Git sources. The default registry is crates.io. | configured |

The [panic-safety proofs](../tests/proof/proofs.spec.md#panic_safetysh-round-58-q13-panic-safety) exercise access checks, test allowances and overflow. Passing them does not establish that all code is panic-free.

## Rules beyond lints

| Rule | How / Why | Status |
|---|---|---|
| G1 dead code | rustc `dead_code` under denied warnings. | configured |
| G1 unused dependencies | `cargo-shear`. | not scheduled |
| G2 newtypes | Domain values (ids, paths, durations) are newtypes, never bare `String`/`u64`; state machines use typestate where a wrong transition must not compile. Prose: the reviewer checks it. | prose |
| G2 config parsing | Every `Deserialize` type has `#[serde(deny_unknown_fields)]`, so a typo in a config key is an error, not a silently ignored field. | not scheduled |
| G3 errors | `thiserror` enums in every library crate. | prose (reviewer) |
| G3 `anyhow` crate | Banned everywhere today. Add `wrappers = ["harness"]` to the ban in the same commit that first adds the dependency to the binary. | configured ban, no wrapper yet |
| G3 `anyhow` in `main` only | Inside `harness`, `anyhow` is used only in `main`; everything else returns typed errors. cargo-deny sees crates, not functions. | prose (reviewer) |
| G5 file size | About 800 lines per file at most; split well before. No lint exists. | not scheduled |
| G5 dependency direction | Compare Cargo's resolved edges with the allowed set in both directions so unused permissions surface too ([ADR-0002](adr/0002-second-supervised-judge-session.md)). | configured: fitness test |
| G8, G9, G15 diff audit | Flag comments outside [G8](good-code.md#g8-no-comments), outer and inner lint allowances, ignored or skipped tests, deleted tests, test-count drops and protected-path changes. Require one declaration per finding in the introducing commit so reviewers can locate the request ([ADR-0002](adr/0002-second-supervised-judge-session.md)). Keep [G8 exemptions](good-code.md#g8-no-comments). Every commit that changes a Rust file declares each suppression in it again, because the audit does not judge what a change does to its reach ([ADR-0033](adr/0033-count-marks-without-reading-around-them.md)). | configured for CI; no historical exception applies to a new change ([audit rollout](adr/0002-second-supervised-judge-session.md#consequences)) |
| G11 new dependencies | The diff audit rejects a new dependency whose commit has no `Why:`. | not scheduled |
| Lint inheritance | Every crate except `harness-os` has `[lints] workspace = true` to inherit the workspace forbid ([ADR-0002](adr/0002-second-supervised-judge-session.md)). | configured: fitness test |
| `harness-os` fence | Limit the unsafe exception to `harness-os` and [cap its Rust source](../tests/fitness/fitness.spec.md#rules) so the exception stays reviewable without penalising tests ([ADR-0002](adr/0002-second-supervised-judge-session.md)). | configured: fitness test on fixtures; no `harness-os` crate yet |
| G10 test runner | The [nextest slow timeout](../.config/nextest.toml) terminates a hung test. Compilation and the overall gate are outside its scope. | configured |
| G10 red-first | Each new regression fails in its own introducing commit and passes at head. Declare passing controls for review so they cannot silently replace a regression ([ADR-0002](adr/0002-second-supervised-judge-session.md)). | configured in CI |
| G10 mutation | `cargo mutants` on the diff, in CI on Linux only, with the Judge's shell suites run as Rust tests there. Next, each system judges the code that it builds ([ADR-0035](adr/0035-split-the-hosted-mutation-run.md), proposed). Every current survivor needs a meaningful test or unambiguous reviewed triage so one reason cannot excuse two misses ([ADR-0002](adr/0002-second-supervised-judge-session.md)). | configured in CI |
| G10 property and contract tests | `proptest` for parsers and the supervisor state machine; the stub engine and every adapter pass one shared contract suite. | planned (M0 slices) |
| G10 bounded proofs | Kani proves the small pure decisions for every input within stated sizes. Each proof quotes its rule, shows that its case can happen and catches its planted bug, on every run ([ADR-0026](adr/0026-kani-and-tla-in-ci.md)). | configured in CI on Linux |
| G10 design model | TLC checks one TLA+ model of the M0 dispatch rules, each action must happen, and each property must catch its planted bug ([ADR-0026](adr/0026-kani-and-tla-in-ci.md)). | planned (M0): the runner exists, the model and its `tla` job come with the M0 controller |
| G10 snapshots | `insta` snapshot diffs are read and accepted one by one by the reviewer, never blind-accepted; CI fails on any pending or mismatched snapshot. | planned (first snapshot test) |
| G10 kind tags | parser → `cargo-fuzz`; concurrent → deterministic simulation with seeded replay; algorithmic → differential test; unsafe → Miri. | planned (when a tagged component exists) |
| G12 entry point | [Shell enforcement](shell.md) covers bootstrap, the commit message check and the `just` recipes for validation. | configured |
| G13 duplicate facts | Duplicate-fact fitness function. | not scheduled |
| G15 lint config: owned | [CODEOWNERS](../.github/CODEOWNERS) names the owner for Judge paths, including tool, lint, workflow, hook and test files. | configured patterns only; not proof of required code-owner review |
| G15 protected by default | The audit fails for a file at HEAD that CODEOWNERS does not protect and the [short list](../tests/shell/audit.spec.md#protected-by-default) does not name, so that a new check file cannot be forgotten ([ADR-0032](adr/0032-recurring-findings-become-checks.md)). | planned (M0), draft |
| G15 lint config: owner review enforced | Require code-owner review once agents can open PRs under their own identity so exception requests receive independent approval ([ADR-0001](adr/0001-hand-built-judge.md), [ADR-0002](adr/0002-second-supervised-judge-session.md)). | planned (bootstrap step 7, with the agents' bot identity) |
| G15 Judge changes | Every Judge change needs owner approval. After the bootstrap PR merges, each Judge change also needs its own ADR under [round 57 Q3, ADR scope](grill/grill-notes.md#round-57-owner-decisions-2026-12-10-closing-the-first-judge-session). | reviewer-checked |
| G15 ADR audit | Require an ADR reference for each protected-path declaration and verify the file exists in the base or PR so reviewers can inspect the decision ([ADR-0002](adr/0002-second-supervised-judge-session.md)). | reference and file check configured in the diff audit, content reviewer-checked, broader audit not scheduled |

## The `harness-os` exception

`harness-os` is the one crate allowed to contain unsafe code, because killing a process tree means calling the OS (Windows Job Objects through `windows-sys`, `killpg` through `libc`). It repeats the workspace lint table with `unsafe_code` allowed, since Cargo can't partly override workspace lints. Every unsafe block has one `// SAFETY:` note, and the crate exports only safe functions.

Miri can't execute foreign OS calls, so this crate is tested by integration tests against the real OS on all three CI runners instead. Status: planned (M0, supervisor slice).

## Working rules for agents
- Run `just` recipes, never raw `cargo`, for anything that gates.
- Fix the first compiler error first; later errors are often caused by it.
- Never accept a snapshot without reading its diff.
