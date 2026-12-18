# Spec: the fitness tests in `crates/fitness`

A fitness function checks an architecture rule automatically (GLOSSARY). These checks are live in [rust.md](../../docs/rust.md#rules-beyond-lints): dependency direction, the `harness-os` fence (the only crate without `forbid(unsafe_code)`, with a size cap) and lint inheritance (round 54 step-1 plan change 2). See [ADR-0002](../../docs/adr/0002-second-supervised-judge-session.md), item 4, and [round 60 D5–D6](../../docs/grill/grill-notes.md#round-60-second-judge-session-plan-decisions).

## Shape

- `crates/fitness` is a workspace member with `publish = false` and `[lints] workspace = true`. Its library exposes one function and these public result types (derive `Debug`, `Eq` and `PartialEq`):

  ```rust
  pub fn check(workspace_root: &Path) -> Result<Vec<Violation>, FitnessError>
  pub enum Violation {
      Inheritance(String), Forbid, Size { actual: usize, cap: usize },
      Unlisted(String, String), Stale(String, String),
  }
  pub enum FitnessError { Config(usize), Unsupported(String), Input(String) }
  ```

  `Violation` is an enum with one variant per rule below. Use member names and ordered (from, to) pairs. Sort by variant in declaration order, then by name. `Config` gives the line number (0 for missing cap). `Unsupported` and `Input` give diagnostics for unsupported forms and other input errors respectively.
- One integration test runs `check` on the real workspace (found from `CARGO_MANIFEST_DIR`, two folders up) and asserts an empty list, so `just check` runs the rules through nextest on Linux, Windows and macOS.
- The other tests run `check` on fixture workspaces that each test writes into its own temp folder. Today no crate is called `harness-os`, so a test of the real workspace alone could never show that the rules reject anything.
- Protect `/crates/fitness/` and `/tests/fitness/` through CODEOWNERS, including this spec.

## Inputs

- From the workspace root run `cargo metadata --locked --format-version 1 --all-features` without a platform filter. Parse the successful JSON with `serde_json`. Use `workspace_members`, `packages` and `resolve.nodes` for membership, names, manifest locations and edges. Cargo expands member globs and resolves aliases and workspace inheritance.
- Pinned Cargo 1.100.1 on this workspace returned neither member `[lints]` nor root `[workspace.lints]` despite both being present. Use `toml` only to read those tables from the reported manifests for F1 and F2. Support equivalent dotted keys and table notation. Never infer membership or edges from TOML text.
- Require the supplied workspace root, unique member names, readable in-tree member manifests and a complete resolved graph. Report command, I/O and parse errors as `FitnessError`. Reject unsupported manifest shapes (including a package at the workspace root or a member outside the root) with `FitnessError::Unsupported` naming the form and path. Reject a path package that is not a member the same way, naming the package and its manifest path (any one of them when there are several): Cargo builds a crate that the workspace lists in `exclude` when a member depends on it by path, and no rule below would see it. In the metadata a path package has a null `source`. If Cargo rejects a manifest first, report its diagnostic. Never guess at missing fields or treat a failed query as zero edges.
- `.config/fitness.txt`: plain lines, read like the pin file (exactly 3 fields separated by single spaces, no blank lines). The two forms:

  ```
  cap harness-os 500
  edge harness harness-os
  ```

  `cap CRATE N` sets the size cap: `CRATE` must be `harness-os`, `N` is a decimal number above 0, at most one `cap` line. `edge FROM TO` allows the internal dependency FROM → TO. An unknown keyword, a wrong field count, a duplicate line or a non-numeric cap is `FitnessError::Config` with the line number. A missing `cap` line is `FitnessError::Config`. The initial cap is the round 60 D6 value shown above. The edge is illustrative until the dependency exists.

## Rules

For each member node, take each direct `deps[].pkg` whose package ID is also a member. Map both IDs to package names and deduplicate ordered pairs across aliases, normal, dev, build, optional and target-specific dependencies. An external package with a matching name contributes no edge.

| rule | violation when | example that fails | example that passes |
|---|---|---|---|
| F1 lint inheritance | a member other than `harness-os` lacks `[lints] workspace = true`, or has a `[lints]` table with any other key | `crates/cli/Cargo.toml` has no `[lints]`; or `[lints.clippy] unwrap_used = "allow"` | `[lints]` / `workspace = true` |
| F2 the forbid stays | root `[workspace.lints.rust] unsafe_code` is not exactly `"forbid"` (plain string, or `{ level = "forbid", … }`) | `unsafe_code = "deny"`, or the key removed | `unsafe_code = "forbid"` |
| F3 size cap | the non-blank lines of all `*.rs` files recursively under the `harness-os` member's `src/` only (exclude its sibling `tests/`) add up to more than the cap | 501 non-blank lines with cap 500 | 500 lines; or no `harness-os` member at all |
| F4 dependency direction | an internal dependency edge (any kind, any target) is not listed as `edge FROM TO` | `harness-os` depends on `harness` with no such line | `harness` → `harness-os` with `edge harness harness-os` |
| F5 no stale edge | an `edge` line names a crate that is not a member, or an edge absent from Cargo's resolved internal pairs | `edge harness harness-os` while `harness` does not depend on it | every listed edge exists |

F1, F2 and the rejection of non-member path packages together make `harness-os` the only local crate that can lack `forbid`. Whether `harness-os` repeats the rest of the workspace lint table ([rust.md](../../docs/rust.md#the-harness-os-exception)) is outside this session's scope. Until the owner moves it in, an empty `[lints]` in `harness-os` passes, and reviewers check it.

F4 and F5 enforce equality in both directions so the one edge list stays accurate (G13). "Non-blank" follows round 58 Q19: a line with at least one character that is not whitespace.

The test reports every violation in one run, not only the first. The real-workspace test fails with every violation's message in the assertion output.

## Test conventions

- Tests live in `crates/fitness/tests/`, written by a Tester from a model family different from the builder's (round 59 Q7, Q18). The implementer writes `src/`, sees only this spec and `just` output, and never runs a tool over the test files except through `just`.
- Fixtures are written at run time into a fresh `tempfile`-style folder per test, built with `std::env::temp_dir()` plus a unique name, so no new dependency is needed. No fixture workspace is committed: a committed `Cargo.toml` under the repo would be picked up by tools that walk the tree. Supply valid member targets (minimal `src/lib.rs`), path-only dependencies and a matching lockfile so Cargo can resolve fixtures offline without compiling them. Use Cargo-invalid fixtures only to test errors.
- Required named tests:
  - `pinned_cargo_metadata_omits_lint_tables` (run the pinned Cargo command on the real workspace, verify the manifests contain both tables and neither is exposed by metadata, so a change prompts review of the TOML dependency. Free-form `[package.metadata]` and `[workspace.metadata]` tables do not count, because other tools keep keys named `lints` there)
  - `real_workspace_has_no_violations`
  - `member_without_workspace_lints_is_reported`
  - `member_with_extra_lints_key_is_rejected` (accept a Cargo rejection before F1)
  - `workspace_forbid_removed_is_reported`
  - `harness_os_with_its_own_lint_table_passes`
  - `harness_os_over_cap_is_reported` (cap + 1 non-blank lines, with blank lines mixed in that must not count)
  - `harness_os_at_cap_passes` (500 across direct and nested source files, 501 fails)
  - `harness_os_tests_do_not_consume_the_cap` (add 501 lines in `tests/` at the cap)
  - `unlisted_internal_edge_is_reported` (one case per dependency kind, including a `target.'cfg(windows)'.dependencies` edge and a renamed `package =` edge)
  - `workspace_inherited_renamed_edge_uses_package_ids`
  - `aliases_and_dependency_kinds_do_not_duplicate_edges`
  - `listed_edge_passes`
  - `stale_edge_is_reported`
  - `cargo_expands_glob_members`
  - `root_package_is_unsupported`
  - `excluded_path_dependency_is_unsupported` (a crate listed in `exclude`, without lints and used by a member through `path`, direct and through another excluded crate)
  - `cargo_failure_or_missing_graph_is_an_error`
  - `malformed_fitness_config_is_an_error` (wrong field count, unknown keyword, duplicate, zero or non-numeric cap)
  - `all_violations_are_reported_together`
- Tests compare whole values (`assert_eq!` on the full `Vec<Violation>`), per G10.
