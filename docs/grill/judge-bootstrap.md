# Judge bootstrap record

This record preserves pending cases and engineering lessons. See the [design digest](grill-notes.md), especially round 58 Q21 (minimal setup) and round 59 Q1 (environment checks and tool verification at M0). The historical measurements below are not results from a new run.

## Cases reserved for M0

These names describe reproduced bypasses. The [preflight](../../tests/shell/gate.spec.md#the-preflight), a shell script, covers those under Environment. Those under Tool identity are pending work. Pair each rejection with a clean control and require a diagnostic naming the rejecting check.

### Environment

- `preflight_rejects_rustflags_because_cap_lints_lets_unwrap_through`
- `preflight_rejects_lowercase_rustflags_because_windows_env_names_ignore_case`
- `preflight_rejects_cargo_encoded_rustflags_because_it_overrides_lint_flags`
- `preflight_rejects_rustc_wrapper_because_a_wrapper_can_rewrite_the_compile`
- `preflight_rejects_shellcheck_opts_because_it_injects_shellcheck_options`
- `preflight_rejects_rustfmt_because_cargo_fmt_runs_the_binary_it_names`
- `preflight_rejects_sysroot_because_clippy_driver_takes_its_sysroot_from_it`

### Tool identity

Exercise verification with the installed tools on PATH for the clean control. Setup checks full paths, so shadowing PATH there does not exercise these cases.

- `verify_tools_rejects_a_foreign_cargo_first_on_path` includes a foreign executable with the correct version.
- `verify_tools_rejects_a_fake_shellcheck_first_on_path` requires a file identity check even when the version matches.
- `verify_tools_fails_naming_just_when_the_pin_differs_from_the_running_just`
- `verify_tools_result_is_unchanged_by_a_wrong_version_just_on_path` checks the running executable. Replacement of that executable with another of the same version remains an M1 risk.

Round 58 Q1 (environment), Q2 (pinned tools), Q23 (ShellCheck and shfmt) and Q24 (rustup version prefix) give the full requirements. Include the nextest per-user configuration investigation. The controller's environment allow-list also has to cover how it starts the gate.

### Cases already in S1

The version-command exit check belongs to the [setup spec](../../tests/shell/setup.spec.md). The ShellCheck rc and shfmt EditorConfig controls belong to the [gate spec](../../tests/shell/gate.spec.md). Keep those controls when the tool identity checks are added.

## Open Judge bugs

These are defects, not allowed behaviour. The rule is [G15](../good-code.md#g15-zero-tolerance). All of them close before stage0 is tagged.

Only these thirteen named defects were deferred ([round 60](grill-notes.md#round-60-second-judge-session-plan-decisions)). An entry leaves only in the commit that fixes it, after its regression test was independently red for the intended reason. A new entry needs explicit owner approval by name.

| Bug | Input | Wrong result | Effect | Pending regression test |
|---|---|---|---|---|
| A plain file named `tests` | A plain file whose own name is `tests`, such as `docs/tests`, is changed or deleted. | The audit takes it for a test file. It shows only a count, keeps the details for Testers, and reports a deletion as `test-file-removed`. | Blocks a good change | `file_named_tests_is_not_a_test_file` |
| A test that cannot start or exits with 3 | On Linux, a `Red:` test whose program cannot start, or that calls `process::exit(3)`. | Red-first accepts it as a failing test. | Lets a bad change through | `test_that_cannot_start_or_exits_with_3_is_not_red` |
| The wrong line for a lint finding | `unwrap_used = "allow"` is added to a `Cargo.toml` whose description already contains the word `unwrap_used`. | The `lint-level` finding names the line of the description. | Misleading message | `lint_finding_names_the_line_of_the_changed_lint` |
| The ignored availability declaration | `Why: availability BINARY-ID TEST-NAME — REASON` for a test that this commit does not compile. | Red-first ignores the line silently. | Lets a bad change through | `availability_for_a_test_that_is_not_compiled_is_rejected` |
| Quoted text over several lines in `#` files | (1) A shell file gains `x="one`, then `two" # shellcheck disable=SC2034`.<br>(2) A shell file gains `x="one`, then `# shellcheck disable=SC2034`, then `two"`. | (1) The audit reports no `shellcheck-directive`. Any other comment there is missed too.<br>(2) The audit reports a `shellcheck-directive` inside the quoted text. | (1) Lets a bad change through<br>(2) Blocks a good change | (1) `comment_after_quoted_text_over_several_lines_is_reported`<br>(2) `comment_inside_quoted_text_over_several_lines_is_not_reported` |
| A suite that only skips | A shell suite skips every one of its cases. | Its Rust test in `shell_suites.rs` passes. | Lets a bad change through | `suite_that_only_skips_fails` |
| An `r`, `br` or `cr` that belongs to the token before it, or a `#!` line with an open quote | (1) An `r`, `br` or `cr` directly before a string that is a lifetime, such as `m!('r"\"");`, the suffix of a string, character or byte literal, such as `m!("a"r"\"");`, or a raw identifier, such as `m!(r#r"\"");`. An ASCII number suffix is not affected.<br>(2) A `#!` first line with an open quote.<br>Each with an `#[allow(x)]` below it. | The scanner reads the rest of the file as quoted text and reports nothing there. | Lets a bad change through | `lifetime_or_interpreter_line_before_a_quote_hides_nothing`, `literal_suffix_or_raw_identifier_before_a_quote_hides_nothing` |
| nextest setup scripts | nextest setup scripts are configured (none are today) and a red test fails as it should. | Red-first rejects the valid red test. | Blocks a good change | `setup_script_status_does_not_reject_a_red_test` |
| A new item under an unchanged `allow` or `expect` | (1) A new item is inserted directly under an unchanged `#[allow(x)]` or `#[expect(x)]`.<br>(2) A line above it that disabled the item, such as `#[cfg(any())]`, is deleted. | The attribute now covers an item that it did not cover before, and the audit reports nothing. | Lets a bad change through | (1) `item_inserted_under_an_unchanged_allow_is_reported`<br>(2) `item_enabled_by_a_deleted_line_above_an_unchanged_allow_is_reported` |
| An invisible mark inside a suppression. **Fix this one first.** | `#[allow`, then U+200E, then `(dead_code)]`. U+200F does the same, also in `expect` and `rustfmt::skip`. rustc reads both marks as whitespace. | The audit reports nothing, and a reviewer cannot see the mark. | Lets a bad change through | `invisible_mark_inside_a_suppression_hides_nothing` |
| A raw name in a tool attribute | `#[rustfmt::r#skip]`, which rustfmt obeys. Check `#[mutants::r#skip]` when fixing: the audit does not report it either. | The audit reports no `rustfmt-skip`. | Lets a bad change through | `raw_name_in_a_tool_attribute_is_reported` |
| A scanned file that is not UTF-8 | A `.sh` file with a Latin-1 `é`. | The audit stops with `invalid utf-8 sequence`, exit 2. No declaration can cover it. | Blocks a good change | `scanned_file_that_is_not_utf8_does_not_stop_the_audit` |
| A Git failure named as a wrong base | A broken `.git/config`, or a checkout that belongs to another user. | The audit prints `audit: expected one base revision`, exit 2. The spec asks for the failing operation and revision. | Misleading message | `git_failure_is_not_named_as_a_wrong_base` |

## Working lessons

- Commit the spec, then the Tester's regression. Confirm its own red run on that commit before fixing anything. If a red draft includes a fix, restart from a clean tree.
- A proof once overwrote the live nextest config. Check Git status before and after each Tester and proof run. For timestamp cases use `git --no-optional-locks status` so the check itself leaves the index alone. Follow the [containment contract](../../tests/proof/proofs.spec.md#containment-a-proof-never-changes-the-real-repository).
- Diagnose failures through a fresh Tester. Investigate any reported side effects before continuing. Run proofs in the foreground to prevent background checkpoint activity from invalidating the reference checks. Use a temporary clone for historical evidence and keep its Git metadata separate from the live checkout.
- Give every setup trial fresh temporary `HOME`, `CARGO_HOME`, `RUSTUP_HOME` and `TMPDIR` directories. See the [setup spec](../../tests/shell/setup.spec.md) for platform cases. GitHub Actions treats environment keys case-insensitively on Windows, and actionlint flags duplicate proxy keys differing only in case.
- Record an owner decision before building on it. Cite the round, item and title. Line numbers move after edits. For choices made within a step, keep the PR or review link, the commit's `Why:` and its eventual hash on main.
- Report what ran, including listings, counts, skipped cases and untested paths. Require a negative case to fail for the intended reason. A second tool on PATH can invalidate a missing-tool case.
- POSIX pipelines can hide an earlier failure. Check commands separately. See [shell enforcement](../shell.md) for parsing and review rules.
- On Windows, Rust reads environment names case-insensitively. Convert Windows paths with `cygpath -u` before using them in a colon-separated PATH. A drive letter contains a colon. Git Bash fakes need an interpreter line to avoid running a real executable further down PATH.
- Always give `rustup set auto-self-update` its explicit value. Omitting it enables updates.
- Keep decisions within the approved batch. Escalate any unresolved change of scope, with its tradeoffs, to the owner. Follow round 59 Q3 (batching) and Q8 (dual review) for review cadence.

## Judge size report (second session)

Round 59 Q15 triggers a size review, not an automatic cut. Round 58 Q19 counts nonblank lines, excluding tests, fixtures, generated lockfiles and docs. These are historical measurements of the Judge, not totals recalculated for the redacted tree.

The original second-session table below measured **2,764** lines (1,951 Rust, 580 shell, 233 configuration and manifests). The closing historical measurement was **3,119**: Judge Rust 1,960; fitness 226; shell 591; configuration and manifests 342. Judge Rust tests were counted separately at 7,826 lines. The Harness stub was not included. The table describes the earlier measurement, not the closing one.

| Component | Lines | Serves |
|---|---|---|
| `judge/src/scan.rs` | 352 | Audit D2 and G8: a small tokenizer for Rust, shell and TOML that finds comments, lint allows, removed denies, `cfg_attr` clippy names and `#[mutants::skip]` on changed lines |
| `judge/src/audit.rs` | 250 | Audit item 1: findings per commit, shadow configs, lost tests, protected paths, `Audit:` declarations and ADR references |
| `judge/src/owners.rs` | 47 | Audit: CODEOWNERS patterns for protected paths |
| `judge/src/history.rs` | 229 | Shared by audit and red-first: Git range, commit messages, declarations, scratch clones and the shared nextest listing |
| `judge/src/red.rs` + `identity.rs` + `events.rs` | 229 + 158 + 109 = 496 | Red-first item 2 (D3–D4): `Red:` markers, renames, per-commit and head results, the cross-runner matrix |
| `judge/src/mutants.rs` | 269 | Mutation item 3: reconciles this run's inventory, outcomes, four lists and exit status; survivor triage |
| `judge/src/json.rs` | 59 | Strict JSON for nextest and cargo-mutants output: `serde_json` plus duplicate-key rejection |
| `judge/src/main.rs` | 33 | Subcommand dispatch |
| `fitness/src/lib.rs` | 216 | Fitness item 4 (D5–D6): resolved edges against the one list, lint inheritance, forbid, `harness-os` source cap |
| `scripts/setup.sh` + `pins.sh` | 256 + 77 | Bootstrap installs and pin validation (S1, plus cargo-mutants and actionlint this session) |
| `scripts/gate.sh`, `shell-tests.sh` | 103 + 49 | S1 gate and suite runner |
| `scripts/mutants.sh`, `bisect.sh`, `audit.sh`, `red-first.sh`, `ci-env.sh`, `.githooks/` | 39 + 32 + 2 + 2 + 3 + 17 | Mutation diff and tool call, red-commit bisect skip, wrappers, CI homes, hooks |

**Essential without weakening a spec'd check:** `audit.rs`, `owners.rs`, `history.rs`, `red.rs`, `fitness`, the mutation reconciliation and triage, and the shell bootstrap. Each implements a spec line. Whether every line has its own named test was not measured for this report.

**Could be cut or deferred only by changing a spec, for the owner to weigh:**
- `json.rs` (59): plain `serde_json` takes the last of duplicate keys. Dropping the wrapper would lose the duplicate-key rejection. Correction, 2026-12-16: this report first said that the requirement left with the guard spec. It did not. The [audit spec](../../tests/shell/audit.spec.md) still requires it, because nextest lists tests by name and a repeated name would silently replace the first one.
- The four-list cross-check in `mutants.rs` (about 15): cargo-mutants already derives the lists from the same run. The spec asks for the reconciliation so that partial output fails; trusting `outcomes.json` alone would remove it.
- The red-first cross-runner matrix (`--combine`, about 50 in `red.rs`): needed only while red-first runs on three OS (D9).
- `scan.rs` handles three languages; the TOML and shell paths (about 110) serve G8 for config and scripts, which reviewers checked by hand before S2.

**Overlap with existing tools or crates:**
- `scan.rs` tokenizes Rust by hand. `syn` or `proc-macro2` could tokenize Rust, but that adds dependencies (G11 review), still needs the shell and TOML paths, and no existing lint reports comments or an inner `#![allow]` (round 56 E1).
- `json.rs` wraps, not replaces, the approved `serde_json`.
- cargo-mutants' own `exclude_re` skips mutants before a run; it has no reviewed-reason triage, so `mutants-triage.txt` is not a duplicate.
- `owners.rs` was meant to be shared with the guard. With the guard replaced by OS-user isolation, only the audit uses it.
- `toml` is used only for the lint tables Cargo metadata omits (D5), not for anything `cargo metadata` provides.
