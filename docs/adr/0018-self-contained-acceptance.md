# ADR 0018. Self-contained M0 acceptance

Owner decision for the offline M0 candidate. Supersedes the preparation order and fixture
handoff in [ADR 0008](0008-offline-m0-dual-acceptance.md). Keep the production
CLI, controller, Judge policy, hooks and isolation intact.
[ADR 0023](0023-macos-m0-controller.md) proposes to replace the macOS rules below. It
needs the owner's approval.

## Entry points

Restore `(gate "nextest")` after Clippy in both check recipes. Keep the
ordered checks, offline advisory substitution, logs and exactly one
`cargo nextest run --locked --workspace`. Keep both CI proof chains. Plain
`cargo nextest run` needs only the installed tools and cached locked
dependencies. Remove the preparation recipe and `ADH_M0_JUDGE_ROOT` contract.
No setup script, nested test run, filter, skip or timeout change.

## One fixture per test

Keep all three names in `crates/harness/tests/m0_acceptance.rs`. At test
execution, exclusively create a private base under verified stable local
scratch and just the selected mode beneath it. Guard ownership immediately,
reject links, redirects, escapes and stale files, and report setup and cleanup
failures. Remove only acquired trees after children and handles close. Use
owned 0700 directories on Unix. Seed a standalone clean Git `repo` on `main`
with committed, formatted `src/lib.rs`, empty template, `home/hooks` and
`home/m0-test.gitconfig`, synthetic identity and private `tmp`. Clear child
environments and allow only required tool and system inputs. Run the CLI from
the seed with the existing minimal environment.

Only positive compiles `tests/proof/m0_fake_engine.rs` with pinned native Rust
into `positive/bin/m0-fake-engine` with the platform suffix. Resolve sources
from the executing package's manifest directory, including in history and
mutant copies. Never depend on checkout Git metadata, clone HEAD or reuse the
caller's output. Build that workspace's real `harness` binary once with locked
offline Cargo, explicit native host and dev profile. Give each build fresh
private target, build and temp directories. Exclude inherited target settings,
wrappers, flags, jobserver and coordinator variables. Set only the child
build's `ADH_BUILD_ENGINE_PIN`, `ADH_M0_BUILD_GIT` and
`ADH_M0_BUILD_INNER_RUSTFMT` to verified absolute paths, plus the Windows epoch
below. Use the pinned sysroot's Rustfmt. Detach Cargo's hard link by verified
byte copy. Require ordinary, owned, single-link executable artifacts inside
the base, mode 0700 on Unix. Replace the descriptor with the verified native
artifact path. Parallel processes share no mutable fixture.

On native Windows reuse the provisioning rules in
[m0-windows-acceptance.ps1](../../tests/proof/native/m0-windows-acceptance.ps1)
in a test-only helper without invoking its replay or gate. Discover and
validate installed MSVC and SDK inputs for the pinned host. Use canonical DOS
paths on fixed NTFS, no reparse ancestors. Protect the base, mode, bin, repo,
home and tmp individually with one owner-only inheritable allow ACE and
protect files separately without inheritance. Exclusively create and flush
`positive/native-epoch.slot` containing one byte `F`. Pin the held handle's
volume and file ID as `ADH_M0_BUILD_NATIVE_EPOCH` per
[ADR 0014](0014-disposable-native-m0-controller.md), then close it before dispatch.
Never reset it or relax admission.

## Required observations

Keep the unpinned-build guard, Cargo binary for all four usage cases and
unpinned refusal, and every diagnostic, exit, no-echo and witness check.
Positive always runs the exact inert self-check and proves no witness, then
invokes the pinned CLI with the same single task argument.

* Linux and native Windows require real supervised dispatch, the named
  missing-witness failure, exact witness bytes, success through the frozen
  inner Rustfmt Judge, linked worktree and common Git directory, matching HEAD
  and exactly one durable succeeded SQLite row. Keep the saved-witness replay
  refusal and unchanged row, HEAD, pointer and absent second witness.
* macOS has no M0 controller. Even pinned, require exit 1, empty stdout,
  exactly `harness: execution unavailable` plus LF on stderr, no echo,
  witness, worktree or store. This proves refusal only. Never select this
  outcome on a dispatch platform after an error.

## Protected evidence

Create and verify fresh exclusive `task.ok` and `refusal.ok` containing
exactly `ok\n` only after the respective assertions. On macOS `task.ok`
records completion of the pinned refusal only. For gate runs retain
independent receipt checks using a fresh private output directory scoped to
that Nextest call. Pass only a validated random basename under verified
scratch for publication. Reject stale, linked, malformed or missing receipts.
The output directory cannot supply fixtures or executables. Plain runs verify
locally. Keep native replay, stop handling, logs and both receipt checks using
the same output protocol.

The previous protected wiring recorder expected a build before Nextest and
omitted the Rust suite. That order is superseded. Under supervised G10/G15
review, first red-test the restored order. Keep real Just recorder checks for
exact order, argv, isolation, both missing receipts and gate failure. Exercise
missing source, failed build and missing artifact through the actual test
preparer, checking one correctly pinned build on success and no dispatch on
setup failure. Verify pin scope, host, target, Rustfmt and artifact identity
inside that boundary. Retain all seven scenarios in CI and update affected
protected gate fixtures together. Require separate real parallel Nextest,
`just check`, `just ci`, isolated `just red-first` and `just mutants`
evidence. Recorder success alone cannot establish dispatch.
