# Spec: `scripts/gate.sh`, one gate check with logging

`scripts/gate.sh` is a POSIX `sh` script that runs ONE named check of the gate, logs its full output, and prints one pass/fail line. The justfile's `lint` and `check` recipes call it once per check. It is run from the repo root:

```
sh scripts/gate.sh NAME
```

## Checks

`NAME` is one of the eight below. Each runs exactly this command, with every tool taken from `PATH`, in the current directory:

| NAME | command |
| --- | --- |
| `packages` (draft) | `cargo metadata --locked --no-deps --format-version 1`, see [Packages](#packages) |
| `shellcheck` | `shellcheck --norc -s sh -P SCRIPTDIR -o check-set-e-suppressed,check-extra-masked-returns,deprecate-which FILES` |
| `shfmt` | `shfmt -ln posix -i 0 -d FILES` |
| `actionlint` | `actionlint -no-color -config-file .github/actionlint.yaml WORKFLOWS`. That file is tracked and empty, so an untracked one cannot silence a finding (draft) |
| `deny` | `cargo deny --locked --config deny.toml check -D warnings`. Without `--config`, a deleted `deny.toml` lets an untracked `.deny.toml` decide. With it, cargo-deny falls back to its defaults, which allow no licence, so the check fails (draft) |
| `fmt` | `cargo fmt --all --check` |
| `clippy` | `cargo clippy --locked --workspace --all-targets -- -D warnings`, and with the first [ban](#bans) also `-F clippy::disallowed_methods` |
| `nextest` | `cargo nextest run --locked --workspace` |

`FILES` is the list of tracked files under `scripts` and `.githooks` (as round 58 Q20 records), in the order `git ls-files` gives them. `WORKFLOWS` is the same for `.github/workflows`. Every list is read RAW, with `git ls-files -z -- PATHSPEC...`: each NUL-terminated path becomes one argument exactly as stored, so a path with non-ASCII characters (`café.sh`), a space, a tab, a double quote or a backslash is passed unchanged. Git's default quoting of such names (`"caf\303\251.sh"`) must never reach a tool. Paths contain no newline. [No inherited `GIT_*` variable](audit.spec.md#git-settings) except `GIT_INDEX_FILE` may change a list: `GIT_LITERAL_PATHSPECS=1` once emptied `TESTS`, and the check passed. The raw list may be kept in `target/gate/NAME.files` (and `target/gate/NAME-tests.files` for the test part). If `git ls-files` exits non-zero, or prints no file, the check fails without running the tool, and the log says why (`git ls-files failed`, or `no shell files` / `no workflow files`).

## Test files (round 59 Q10)

The `shellcheck` and `shfmt` checks also lint the test scripts, in a second part that runs after the first (whether the first passed or not). `TESTS` is the list of tracked files matching `git ls-files -z -- 'tests/shell/*.sh' 'tests/proof/*.sh'` (tracked `.sh` files under those two folders; `.spec.md` files and other paths are not included), read raw like `FILES`, in that order. The commands:

| NAME | test-file command |
| --- | --- |
| `shellcheck` | `shellcheck --norc -s sh -P SCRIPTDIR -o check-set-e-suppressed,check-extra-masked-returns,deprecate-which -f gcc TESTS` |
| `shfmt` | `shfmt -ln posix -i 0 -l TESTS` |

Its full stdout and stderr go to `target/gate/NAME-tests.log` (overwritten on each run, also when there is nothing to lint), and to nowhere else: the gate never prints any of its content, because only Testers read it (the implementer never sees test source). `N` is the number of non-empty lines in that log (one per finding: `-f gcc` prints one line per ShellCheck finding, `-l` one line per file shfmt would change). The test part fails when the command exits non-zero or `N` is above 0. If `git ls-files` for `TESTS` exits non-zero, the test part fails without running the tool and the log says `git ls-files failed`. If `TESTS` is empty, the tool is not run and the test part fails ([no empty pass](#no-empty-pass)).

Count a final non-empty record even without a terminating LF. Test with a formatter that exits 0 on test files. One finding with LF and the same finding without LF must each fail with count 1. Empty output for at least one test script must pass.

`-P SCRIPTDIR` makes ShellCheck look for a sourced file next to the script that sources it (`setup.sh` sources `pins.sh` from its own folder), so it follows the source instead of reporting SC1091. `--norc` stops ShellCheck from reading any `.shellcheckrc` (in the project, its parent folders or the user's home) and EditorConfig; passing shfmt's parser and printer flags explicitly (`-ln posix -i 0`) stops shfmt from reading any `.editorconfig`. So a planted rc or EditorConfig file can never change the gate's result.

## Output

- The log is `target/gate/NAME.log` (the directory is created if missing). It is overwritten on each run and holds the command's full stdout and stderr.
- On success (every part passed): print exactly the [pass line of NAME](#what-each-check-counts) to stdout, nothing to stderr, exit 0.
- [No empty pass](#messages) lists the further reasons to fail and their messages.
- When the main command fails (any non-zero exit status): print nothing to stdout; print `FAIL NAME: last 40 lines of target/gate/NAME.log` to stderr, then the last 40 lines of the log; exit 1.
- When the test part fails: print nothing to stdout; print exactly `FAIL NAME: tests lint: N findings (for the Tester)` to stderr (after the main command's failure lines, if it failed too); exit 1.
- Not exactly one argument (none, or more than one): print `gate: expected one check name` to stderr, nothing to stdout, write no log, exit 2.
- One argument that is empty or not one of the eight names: print `gate: unknown check 'NAME'` to stderr (`NAME` as given), nothing to stdout, write no log, exit 2.

The script follows the shell rules of `pins.sh` (`set -eu`, `LC_ALL=C`, `printf`, no `local`, no `eval`) and never hides a command's exit status inside a pipeline or `$(...)`.

## No empty pass

**Draft, design review by another model family pending.** Rule 1 of [ADR-0032](../../docs/adr/0032-recurring-findings-become-checks.md). The [audit](audit.spec.md#no-empty-pass) and [red-first](red-first.spec.md#no-empty-pass) specs hold their own parts.

What must be true: a check passes only after it examined something, and it says how much. Clippy and rustfmt use the settings files in the root and no others. Every ban is shown to work on every run, and nothing in the code can switch it off.

### What each check counts

After the command of [Checks](#checks) has passed, take the numbers from the last column. A count command writes stdout and stderr to `target/gate/NAME-count.log`. It must exit 0.

| NAME | pass line | where the numbers come from |
|---|---|---|
| `packages` | `pass packages: N packages` | the `manifest_path` entries in its own log |
| `shellcheck`, `shfmt` | `pass NAME: N files, T test files` | the arguments of the two commands |
| `actionlint` | `pass actionlint: N files` | the arguments |
| `deny` | `pass deny: N crates` | `gathered N crates` in the output of `cargo deny -L info --locked --config deny.toml check sources` |
| `fmt` | `pass fmt: N files` | the different paths in the lines `Formatting PATH` of `cargo fmt --all --check -- -v` |
| `clippy` | `pass clippy: N packages, B bans` | the different names in the lines `Fresh NAME vVERSION (PATH)` and `Checking NAME vVERSION (PATH)` of the same command with `-v` before `--`. Only packages of ours have a PATH there. B: see [Bans](#bans) |
| `nextest` | `pass nextest: N tests, S skipped` | the last line of its own log with `Summary [`, as in `     Summary [   1.234s] 412 tests run: 412 passed, 3 skipped`, also with `1 test run` |

Zero fails for N and for T. `S` may be zero. A number that cannot be read fails too. A second run gives the count, so the first one keeps its exact command and its log keeps the finding within the last 40 lines.

The gate sets `CARGO_TERM_COLOR=never` for every Cargo command. Otherwise `CLICOLOR_FORCE=1` puts colour codes into the lines that it reads.

### Packages

A build script or a proc-macro of ours can change what the later tools do. `cargo::rustc-env` in a build script gave Clippy another settings folder (`CLIPPY_CONF_DIR`) or other flags (`CLIPPY_ARGS`), and set `PROPTEST_CASES=0` for the tests. A package outside the workspace is not examined at all. So `packages` fails in each of these cases:

1. `"kind":["custom-build"]` or `"kind":["proc-macro"]` is in the output, whatever the script is called.
2. A tracked `Cargo.toml` other than the root's is not among the `manifest_path` entries. Read the tracked ones with `git ls-files -z -- ':(icase,glob)**/Cargo.toml'`. Compare the path below `workspace_root`, with `/` for the `\\` that the output has on Windows.
3. `"metadata":` is followed by anything but `null`, because a manifest can write its own `manifest_path` there.

The command starts neither a compiler nor a build script. In the justfile `(gate "packages")` comes first in `lint` and `check`, and `judge-tools`, `proofs` and `kani` depend on it. So it runs before every Cargo command that compiles this checkout. An older commit that red-first compiles can still have a build script. The ban covers all that a build script can print, such as `rustc-cfg` and `rustc-flags`. No lint table can lift `-F`, and stable Cargo refuses `rustflags` in a profile.

### Settings files

Clippy and rustfmt each take the first settings file that they find from the folder of the package or source file upwards. Two of Clippy's in one folder give a warning that `-D warnings` does not turn into an error. One in the folder of a package replaces the root's settings without any warning.

1. Before the command of `clippy`, list `git ls-files -z -c -o --exclude-per-directory=.gitignore -- ':(icase,glob)**/clippy.toml' ':(icase,glob)**/.clippy.toml'`. It must give exactly `clippy.toml`, and that file must exist, because the list still names a tracked file that was deleted. Otherwise the check fails without running the tool. The `fmt` check does the same with `rustfmt.toml` and `.rustfmt.toml`.
2. After a `clippy` command that exits 0, its log may hold no line that starts with `warning: ` and contains ` generated N warning` with a number N. Cargo prints this line for each package with a warning, also from its cache. Every lint is already an error, so such a warning can only be about the settings. A warning of Cargo itself, such as a lost connection, has no such line and does not fail the check.

### Bans

This part lands with the first ban, in rule 4. Until then the pass line of `clippy` ends after the packages.

A ban is a line of its own in `clippy.toml`, between the line `disallowed-methods = [` and the line `]`:

```
    { path = "std::time::Instant::now", reason = "use Clock" },
```

Any other line in that list, and any other key that starts with `disallowed-`, is not readable and fails. So nobody can add `allow-invalid`, which silences Clippy's warning about a misspelt path.

The planted violations are in `tests/bans/planted.rs`, a file of the Tester that no package compiles. Each ban has one function there. Its line starts with `pub fn NAME(`, and NAME is the banned path in lower case with `_` for `::`, such as `std_time_instant_now`. The function calls the banned method once.

As a second part of the `clippy` check, also after a failed first part, run this from the root, with its output in `target/gate/clippy-bans.log`:

```
clippy-driver --edition 2024 --crate-type lib --emit=metadata --out-dir target/gate/bans --error-format=short -D clippy::disallowed_methods tests/bans/planted.rs
```

Read the lines `FILE:LINE:COLUMN: error: use of a disallowed method` followed by the path in backquotes. Each belongs to the last function that starts at or above LINE. The part passes when every ban has its function, every function has its ban, and every function is reported for exactly its own path. The exit status alone proves nothing.

**Uses in our own code.** The planted file says nothing about our packages: `allow`, `expect` or a lint table can switch a ban off there. With `-F` each of these fails, as the use itself does. `-F` allows no exception either. The change that brings the [first one](../../docs/adr/0032-recurring-findings-become-checks.md#how-an-exception-is-written) uses `--force-warn` instead and compares each reported use with the accepted exceptions.

### Messages

All of them go to stderr, with exit 1 and nothing on stdout. Those marked * are followed by the last 40 lines of the log that they name. Every problem of a part is reported, in the order of this table, and those of one row by path or line.

| When | Message |
|---|---|
| a build script or proc-macro of ours | `FAIL packages: a package of ours runs code during the build. Remove its build script (build.rs, or build = in Cargo.toml) or its proc-macro` |
| a package outside the workspace | `FAIL packages: PATH is not in the workspace, so no check sees it. Add its folder to members in Cargo.toml` |
| a manifest with metadata. This row replaces the one about a missing number | `FAIL packages: a Cargo.toml of ours has a metadata table, which can imitate the list of packages. Remove [package.metadata] and [workspace.metadata]` |
| `TESTS` is empty | `FAIL NAME: tests lint: no test scripts. Track at least one .sh file under tests/shell or tests/proof` |
| N is zero | `FAIL NAME: 0 UNIT checked. See target/gate/NAME.log for what hides them`, with UNIT from the pass line. For `fmt`: `FAIL fmt: 0 files checked. Remove disable_all_formatting and ignore from rustfmt.toml` |
| a number is missing or a count command failed | `FAIL NAME: cannot read how much was checked. Compare the pinned tool's output with this spec: last 40 lines of LOG` * |
| another settings file. FILE is `clippy.toml` or `rustfmt.toml` | `FAIL NAME: PATH also holds settings. Move them into FILE in the root and delete it` |
| no root file | `FAIL NAME: FILE is missing in the root. Restore it` |
| a warning about the settings | `FAIL clippy: Clippy warns about its own settings, so a ban may be off. Correct clippy.toml: last 40 lines of target/gate/clippy.log` * |
| a line that is no readable ban | `FAIL clippy: clippy.toml:LINE is not a readable ban. Write { path = "PATH", reason = "WHY" }, on its own line` |
| a ban without a function | `FAIL clippy: the ban of PATH has no planted violation. Add NAME to tests/bans/planted.rs (for the Tester)` |
| a function without a ban | `FAIL clippy: the planted violation NAME has no ban. Restore the ban in clippy.toml` |
| a function that is not reported for its path | `FAIL clippy: the ban of PATH does not catch its planted violation. Check the path in clippy.toml` |

The messages of the bans name only the path and the function. The rest of `clippy-bans.log` shows test source and is for Testers.

### Planted violations and controls

All cases are in `tests/shell/gate_test.sh` and run on Linux, macOS and Windows. "Real" cases use the real tools on a small package without dependencies. They copy the project's `rust-toolchain.toml` and set `RUSTUP_AUTO_INSTALL=0`. The others use fakes.

| Case | Kind |
|---|---|
| `build_script_that_changes_clippy_settings_fails`: real, an untracked `build.rs` that sets `CLIPPY_CONF_DIR` | violation |
| `build_script_that_changes_clippy_flags_fails`: real, the same with `CLIPPY_ARGS` | violation |
| `build_script_that_changes_the_tests_fails`: real, the same with `PROPTEST_CASES=0` | violation |
| `build_script_with_another_name_fails`: real, `build = "tool.rs"` | violation |
| `proc_macro_package_fails`: real | violation |
| `package_outside_the_workspace_fails`: real, a member moved to `exclude`, and a new `tools/x` with its own `[workspace]` | violation |
| `metadata_in_a_manifest_fails`: real, once `[package.metadata.x]` and once `[workspace.metadata.x]` | violation |
| `workspace_with_every_package_passes`: real, two members, one with `é` and a space in its folder | control |
| `recipes_that_compile_stop_after_failed_packages`: the real justfile with fakes. Every recipe that compiles | violation |
| `empty_list_of_test_scripts_fails`: a clean script and no test script, for `shellcheck` and for `shfmt` | violation |
| `one_clean_test_script_is_enough` | control |
| `pass_line_says_how_much_was_checked`: all eight checks, exact line, with one and with several inputs | control |
| `zero_inputs_fail_even_when_the_tool_exits_zero`: `deny`, `fmt`, `clippy` and `nextest` | violation |
| `other_actionlint_settings_change_nothing`: real, a bad workflow and `.github/actionlint.yml` that ignores everything | violation |
| `missing_or_unreadable_count_fails`: no such line, and a count command that exits 1 after a good line | violation |
| `switched_off_formatting_fails`: real, a badly formatted file and `disable_all_formatting = true` | violation |
| `rustfmt_settings_in_a_package_fail`: real, two packages, one badly formatted with its own `rustfmt.toml` that has `disable_all_formatting = true`. Also as `.rustfmt.toml` in the root | violation |
| `formatted_package_passes_with_its_file_count`: real, two files | control |
| `misspelt_ban_fails`: real, twice in a row, because the second run comes from Cargo's cache | violation |
| `second_settings_file_in_the_root_fails`: real, `.clippy.toml` | violation |
| `settings_file_in_a_package_fails`: tracked, untracked, and as `Clippy.toml` | violation |
| `settings_file_hidden_by_personal_excludes_fails`: the file is named in `.git/info/exclude` | violation |
| `missing_root_settings_fail`: `clippy.toml` and `rustfmt.toml`, each never there, and tracked but deleted | violation |
| `forced_colours_change_no_verdict`: real, `CLICOLOR_FORCE=1`. A misspelt ban still fails `clippy`, and a clean package passes `clippy` and `nextest` | violation and control |
| `warning_of_cargo_itself_does_not_fail_clippy`: `warning: spurious network error (3 tries remaining)` | control |
| `ban_without_a_planted_violation_fails` | violation |
| `planted_violation_without_a_ban_fails` | violation |
| `ban_that_misses_its_planted_violation_fails`: real, the function calls another banned method | violation |
| `unreadable_ban_fails`: `allow-invalid = true`, a list on one line, an empty list, and `disallowed-types` | violation |
| `ban_switched_off_by_the_workspace_table_fails`: real, `disallowed_methods = "allow"` in `[workspace.lints.clippy]` | violation |
| `ban_switched_off_by_an_inner_allow_fails`: real, `#![allow(clippy::disallowed_methods, reason = "x")]` | violation |
| `ban_switched_off_by_an_inner_expect_fails`: real, the same line with `expect` | violation |
| `ban_switched_off_by_an_allowed_group_fails`: real, `#![allow(clippy::style, reason = "x")]` | violation |
| `package_without_a_banned_call_passes`: real, the package of the four cases above without the call | control |
| `each_ban_catches_its_own_violation`: real, two bans, `pass clippy: 1 packages, 2 bans` | control |
| `planted_source_stays_in_the_log`: a marker in `planted.rs` never reaches stdout or stderr | violation |

Only the bans are planted on every run of the gate. One wrong letter in `clippy.toml` switches a ban off, and only the real Clippy with that file shows it. The planted faults of the other checks test our scripts with fixtures, take minutes, and are cases of their suites. `just ci` runs the suites `pins`, `gate`, `setup` and `shell_tests`. `audit`, `red_first`, `mutants` and `proof_tools` run in their own CI jobs, the first three also as Rust tests on Linux. `just verify` of rule 9 will be the one place that runs all of them.

### What must be fixed in the same change

- `scripts/gate.sh:88-95`: an empty `TESTS` leaves the status at 0. `scripts/gate.sh:105`: the pass line has no count. `scripts/gate.sh:24-27`: nothing checks how much was examined, nor Clippy's settings.
- `.github/actionlint.yaml` is missing. `justfile:1`, `:3`, `:9`, `:35` and `:38` compile without the `packages` check.
- `tests/shell/gate_test.sh` (for the Tester): every case that expects a pass without a tracked test script, the pass lines at 142, 151, 297, 327, 336, 343, 375, 488, 524, 578 and 668, and `clippy.toml` in the fixtures of the `clippy` check.
- `tests/proof/hooks.sh:111`, `:192`, `:235` and `:283` (for the Tester) name pass lines. Check whether they compare the whole line.

### Limits

- `cargo fmt` sees only files that a target reaches. A file that no `mod` line names is not counted.
- nextest does not count what its default filter leaves out as skipped. The [audit](audit.spec.md#removed-or-skipped-tests) reports each test that a filter takes away.
- The gate sees no code under `#[cfg(not(clippy))]`. The [audit](audit.spec.md#suppressions) reports each one as `cfg-clippy`.
- Code behind a Cargo feature, and a target with `required-features` or `test = false`, is neither linted nor tested.
- Clippy says nothing about files for another system. Rule 10 of the ADR covers them.
- An untracked `.gitignore` in a subfolder can hide an untracked settings file. That affects only this checkout, and never a commit.

## The preflight

**Draft, design review by another model family pending.** Rule 2 of [ADR-0032](../../docs/adr/0032-recurring-findings-become-checks.md), which also says why it is not written in Rust. The older [tool identity cases](../../docs/grill/judge-bootstrap.md#tool-identity) are not part of it and stay planned for M0.

```
sh scripts/preflight.sh
```

What must be true: no Cargo command of a check starts while a variable, a config file or an override that the project does not control could change its result. It has three files. `scripts/preflight-env.sh` holds the [variables](#variables) alone. `scripts/toolchain.sh` holds the [check of the toolchain](#files-and-overrides), and [setup](setup.spec.md#what-setup-does-in-this-order) sources it too. `scripts/preflight.sh` runs the first and then does the rest. They need only `sh`, `awk`, `sort`, `uname`, `rustup` and, on Windows, `cygpath`. The system is Windows when `uname -s` says so by the [table of setup](setup.spec.md#platforms). The root of the repository is the current folder, as for the gate. The preflight refuses, and it never cleans up silently: a user must learn that the environment was wrong. The scripts that clear variables for themselves keep doing so: `GIT_*` in [every script that calls Git](audit.spec.md#git-settings), and the copies of [Kani](proof-tools.spec.md#what-it-runs) and of the [mutation tests](mutants.spec.md#shell-suites-as-rust-tests).

### Where it runs

The private recipe `preflight` of the justfile runs it, and the recipe `gate` depends on it. Every recipe that starts Cargo or ShellCheck uses `gate`, if only for the [packages](#packages). `just` runs it once per call. `tla` and `no-skips` start neither. [Setup](setup.spec.md#what-setup-does-in-this-order) runs `preflight-env.sh` by itself, because rustup does not exist yet.

### Variables

Refuse each inherited variable whose name, in any letter case, starts with `CARGO`, `RUST_`, `RUSTC`, `RUSTDOC`, `RUSTFLAGS`, `RUSTFMT`, `RUSTUP`, `CLIPPY`, `NEXTEST`, `PROPTEST` or `KANI`, or is `SHELLCHECK_OPTS` or `SYSROOT`. An empty value counts as set. Only names count, never text inside a value. Read them with `ENVIRON` in `awk`, not from the output of `env`, because a value can contain line breaks.

These are allowed, spelled exactly like this:

| Variable | Value | Why |
|---|---|---|
| `CARGO_HOME`, `RUSTUP_HOME` | empty or a full path | `scripts/ci-env.sh` sets both for every later CI step. A full path starts with `/`, on Windows also with a drive such as `C:\` or `C:/`, or with `\\` for a network folder such as `\\server\share`. Any other path would mean another folder in the Judge's copies |
| `CARGO_NET_OFFLINE` | any | It can only stop a download |
| `CARGO_BUILD_JOBS` | any | Cargo reads only the number of parallel jobs from it, and stops at a value that it cannot read |
| `RUSTUP_AUTO_INSTALL` | `0` | It stops rustup from installing a compiler on its own |

The list needs no other entry. This is every other variable of these names that our own files set, and why the preflight never sees it:

| Set by | Variable | Why it is not inherited |
|---|---|---|
| `scripts/setup.sh` | `RUSTUP_AUTO_INSTALL=0` | It lives only in that process. It is allowed in any case |
| `scripts/kani.sh`, `scripts/kani-proofs.sh` | `CARGO_HOME`, `CARGO_NET_OFFLINE=true`, `RUSTUP_TOOLCHAIN`, `CARGO_TARGET_DIR`, `CARGO_BUILD_BUILD_DIR` | set after the preflight, and no `just` runs below them |
| the Judge, in `history.rs` | `CARGO_TARGET_DIR`, `NEXTEST_EXPERIMENTAL_LIBTEST_JSON=1` | the same |
| `justfile`, `.github/workflows/ci.yml` | none. The workflow's own names are `BASE`, `RED_LINUX`, `RED_WINDOWS` and `RED_MACOS` | |

A later script that sets such a variable before it calls `just` must add its exact value to the first table.

### Files and overrides

Refuse each of these that exists, also as a link that leads nowhere:

- `.cargo/config` and `.cargo/config.toml` in the root of the repository, in the temp folder, and in every folder above either. The Judge builds its copies in the temp folder, and Cargo reads the configuration of every folder above. The temp folder is `TMPDIR`, or `/tmp` without it. On macOS refuse a `TMPDIR` that is unset or empty, because [Rust](https://doc.rust-lang.org/std/env/fn.temp_dir.html) then takes the user's own temp folder and not `/tmp`. On Windows it is also `TMP` and `TEMP`, which the Judge reads there.
- `config` and `config.toml` in `CARGO_HOME`, or, when that is unset or empty, in `.cargo` under `HOME`, on Windows under `USERPROFILE`.
- `deny.exceptions.toml`, `.deny.exceptions.toml`, `.cargo/deny.exceptions.toml` and `.config/deny.exceptions.toml` in the root and in every folder above. cargo-deny adds the licences in them to those of `deny.toml`.
- `nextest/config.toml` under `XDG_CONFIG_HOME`, under `.config` of `HOME`, and on Windows also under `APPDATA` and under `.config` of `USERPROFILE`.

Climb from the path without links (`pwd -P`), which is the one that Cargo gets from the system on Linux and macOS. On Windows climb from the path as given too, and convert each path with `cygpath -m -l` first, which writes out a short name such as `RUNNER~1`. Git Bash shows the temp folder as `/tmp`, and the folder above that is not the one that Windows sees. A climb ends at `/`, at the drive or at the network share.

Run `rustup show active-toolchain` with `RUSTUP_AUTO_INSTALL=0`, because without it that command can install a compiler. Its first line on stdout, without a final CR, must end in `rust-toolchain.toml')` and contain ` (overridden by '`. Its whole stdout must not contain ` (directory override for '`, because the path or the toolchain's name in such a line can imitate the rest. A first line that is missing or empty counts as a failed command, in setup too. The root must hold `rust-toolchain.toml` itself, because rustup would otherwise take one from a folder above. So rustup itself says that the project's file made the choice. Without it the message is the one for another reason, with rustup's line. A directory override and the old file `rust-toolchain` read differently.

### Output

- Success: `preflight-env.sh` prints `pass environment: V variables`, and `preflight.sh` then prints `pass preflight: P paths`, both on stdout, exit 0. V is the number of variables that it read, and P the number of different files that it looked for. Both depend on the computer, so a test asks only for numbers above zero. V = 0 fails. P always counts the files in the root.
- Failure: every problem on stderr, one line each, exit 1. A script that fails never prints its own pass line, so `pass environment` stands on stdout when only a file or the toolchain is refused. `preflight.sh` stops after a refused variable, because variables decide where it would look next. Never print a value: it can be a password, such as `CARGO_REGISTRY_TOKEN`.
- Order: variables by name, in byte order. Then the files in the order of the list above, each climb from the bottom upwards. On Windows the climb of the path without links comes before that of the path as given. The toolchain comes last.
- FILE is the path that was looked for: the folder in the form that the climb uses, on Windows always that of `cygpath -m -l`, such as `C:/…` with short names written out, then `/` and the name. The same FILE appears once, also when two climbs find it.
- Any argument to either script: `preflight: expected no arguments`, exit 2.

| When | Message |
|---|---|
| a refused variable | `preflight: NAME is set and can change what the checks do. Unset it: unset NAME` |
| `CARGO_HOME` or `RUSTUP_HOME` is not a full path | `preflight: NAME is not a full path. Give the full path or unset it` |
| a Cargo config file | `preflight: FILE can change how Cargo builds. Move it away while the checks run` |
| exceptions for cargo-deny | `preflight: FILE can allow more licences. Move it away, or put the exception into deny.toml` |
| personal nextest settings | `preflight: FILE can change how nextest runs. Move it away while the checks run` |
| another reason for the toolchain | `preflight: rustup does not follow rust-toolchain.toml but says: LINE. Restore that file, or remove the override: rustup override unset` |
| rustup is missing or exits non-zero | `preflight: 'rustup show active-toolchain' failed. Run sh scripts/setup.sh and add the folder that it prints to PATH` |
| `HOME` is empty, or on Windows `USERPROFILE` | `preflight: NAME is not set, so personal settings cannot be found. Set it to your home folder` |
| `TMPDIR` is unset or empty on macOS | `preflight: TMPDIR is not set, so the temp folder cannot be found. Set it: export TMPDIR="$(getconf DARWIN_USER_TEMP_DIR)"` |
| a temp folder that cannot be entered | `preflight: NAME names no folder. Create it or unset NAME` |
| V is zero | `preflight: cannot read the environment. Check that awk works` |
| `uname -s` fails or prints nothing | `preflight: cannot tell which system this is. Check that uname works` |

### Planted violations and controls

The cases are in `tests/shell/gate_test.sh`. Each has its own `HOME`, `TMPDIR`, `CARGO_HOME` and, on Windows, `USERPROFILE`, `APPDATA`, `TMP` and `TEMP`. A fake `rustup` prints a chosen line, except in the real case. Each violation is the only difference to a control that passes, and the test compares the whole message. The cases about variables run both scripts. Under a fake `uname` of Linux or macOS, here and in the setup suite, a test on Windows gives `CARGO_HOME` and `RUSTUP_HOME` as `/c/…`, because `C:/…` is a full path only on Windows.

| Case | Systems |
|---|---|
| The seven [recorded cases](../../docs/grill/judge-bootstrap.md#environment), by their names there | all |
| `preflight_rejects_proptest_cases_because_zero_cases_pass_every_property` | all |
| `preflight_rejects_nextest_retries_because_a_retry_hides_a_failure` | all |
| `preflight_rejects_cargo_target_dir_because_a_foreign_folder_can_hold_a_ready_result` | all |
| `preflight_rejects_rustup_toolchain_because_it_overrides_the_pin` | all |
| `preflight_rejects_clippy_conf_dir_because_it_replaces_the_settings` | all |
| `preflight_rejects_kani_variables_because_they_steer_the_proofs` | all |
| `preflight_rejects_a_mixed_case_name_of_every_kind` (one per name and prefix, such as `Proptest_Cases`) | all |
| `preflight_rejects_an_empty_variable` | all |
| `preflight_rejects_automatic_installs` (`RUSTUP_AUTO_INSTALL=1`) | all |
| `preflight_rejects_an_allowed_name_in_other_letters` (`cargo_net_offline`) | Linux, macOS. Windows keeps one spelling per name |
| `preflight_rejects_a_home_that_is_not_a_full_path` (both variables) | all |
| `preflight_rejects_a_cargo_config` (both file names, each in the root, above the root, in the temp folder, above it and in `CARGO_HOME`, and as a link that leads nowhere) | all. The link: Linux, macOS |
| `preflight_accepts_a_home_on_a_network_share` (`\\server\share\c` for both variables) | Windows. It is a control and runs `preflight-env.sh` only |
| `preflight_rejects_macos_without_a_temp_folder` (a fake `uname` that prints `Darwin`, and `TMPDIR` unset and empty) | all |
| `preflight_rejects_exceptions_for_cargo_deny` (four names, in the root and above it) | all |
| `preflight_climbs_the_windows_path_of_the_temp_folder` (the config file is above the folder that Git Bash shows as `/tmp`) | Windows |
| `preflight_climbs_the_path_behind_a_link` (the temp folder is a link, and the file is above its target) | Linux, macOS |
| `preflight_rejects_personal_nextest_settings` (each place) | all. `APPDATA` and `USERPROFILE`: Windows |
| `preflight_rejects_another_source_of_the_toolchain` (a directory override, one whose toolchain name has a tab, one whose path contains ` (overridden by '` and ends in `rust-toolchain.toml`, one whose toolchain name has ` (overridden by 'rust-toolchain.toml')` followed by a line break, the old file `rust-toolchain` beside the new one, and a root without the file below a folder that has one) | all |
| `preflight_fails_when_rustup_cannot_answer` (missing, exit 1 after a good line, and exit 0 without a line) | all |
| `preflight_fails_when_uname_cannot_answer` (both scripts: exit 1, and exit 0 without a line) | all |
| `preflight_never_installs_a_compiler` (the fake records `RUSTUP_AUTO_INSTALL`) | all |
| `preflight_reports_every_variable_in_order_and_no_value` (two variables with a marker as value, and a file that is not reported) | all |
| `preflight_reports_every_file_once_and_in_order` (two files, one of them on both climbs, and a wrong toolchain) | all |
| `recipes_that_start_cargo_stop_after_a_failed_preflight` (the real justfile with fake scripts and a fake `cargo` that record each call. Every recipe except `tla`, `no-skips` and the private ones) | all |
| Control: `preflight_passes_in_a_clean_environment` with `CARGO_HOME`, `RUSTUP_HOME`, `CARGO_NET_OFFLINE=true`, `CARGO_BUILD_JOBS=2` and `RUSTUP_AUTO_INSTALL=0`, both pass lines with numbers above zero | all |
| Control: `preflight_ignores_names_inside_a_value` (a line break and `RUSTFLAGS=x` in another variable) | all |
| Control: `preflight_ignores_names_that_only_contain_a_refused_one` (`MY_CARGO_X`, `RUNNER_OS`, `RUSTICL_ENABLE`, `SYSROOT_X`) | all |
| Control: `preflight_passes_with_the_variables_of_ci` (it runs the real `scripts/ci-env.sh` with its own `GITHUB_ENV` and passes on every line that it wrote) | all |
| Control: `preflight_passes_in_this_repository` (real `rustup`, in the environment of the test run) | all |

### What must be fixed in the same change

- `justfile:49`: `gate` starts Cargo without a preflight.
- `scripts/setup.sh:160-166` and `:210-234`: [setup](setup.spec.md#what-setup-does-in-this-order) uses the shared files instead.
- No script, recipe or workflow step sets a variable that the preflight refuses before it calls `just`.

### Limits

- It is reached through `just`. A script or a `cargo` command that is started directly is no verdict ([G12](../../docs/good-code.md#g12-one-way-to-run-things)).
- It does not check that the tools on PATH are the pinned ones. That stays with the tool identity cases.
- Other variables can steer a program too, such as `PATH`, `LD_PRELOAD` or `CC`. They are not on the list.
- The official Rust container image sets `RUST_VERSION`. Unset it in a sandbox that is built on that image.

### Variables of `just`

The owner decided this on 2026-12-25. The adopted rule did not name `JUST*`.

`just` 1.59.0 reads its own variables. `JUST_DRY_RUN=true just check` and `JUST_NO_DEPS=true just check` exit 0 and run nothing, the preflight included. `JUST_JUSTFILE` runs another justfile. So:

- `preflight-env.sh` also refuses each name that starts with `JUST`, in any letter case, with the same message.
- `.githooks/pre-commit` and `.githooks/pre-push` run `sh scripts/preflight-env.sh` before `just`. CI needs no new step, because setup runs that script in every job. The recipes keep their dependency.
- Cases, on all systems: `preflight_rejects_just_variables_because_they_can_skip_every_check` (the three names, and `Just_Dry_Run`), `hooks_refuse_just_variables_before_just_starts` (both hooks, and a fake `just` that records no call), and the control `hooks_start_just_in_a_clean_environment`.
- The [hooks contract](../proof/proofs.spec.md#hookssh-round-58-q4b-no-lefthook) then says that both hooks run `sh scripts/preflight-env.sh` before `just`.
- It is a slice of its own, about 5 production lines, after slice 5.
- Limit: `JUST_DRY_RUN=true just check` typed by hand still exits 0.

## Test conventions

- The runner is `tests/shell/gate_test.sh`, run as `sh tests/shell/gate_test.sh` from the repo root. It runs the real script as `sh "$repo/scripts/gate.sh" NAME` (with `$repo` found from the runner's own location, `tests/shell/../..`), with the current directory set to a fresh temp project per case (`git init`, files added with `git add` so `git ls-files` sees them). Tests never open, copy or edit anything under `scripts/`.
- Before the first fixture Git command, remove the caller’s `GIT_*` settings in any letter case, including `GIT_DIR` and `GIT_INDEX_FILE`. Stop before using Git if isolation fails. Keep unrelated settings and the existing fixture-specific environment. This boundary belongs to the runner, not the [suite](shell-tests.spec.md#run). After setup a case can still choose its own index for the hook check below. See [ADR-0004](../../docs/adr/0004-gate-fixture-startup.md).
- Required named case: `fixture_starts_without_caller_git_settings`. Observe the public runner’s first fixture initialization with an inert Git recorder and no real Git on the child’s search path. Compare complete presence records for a clean caller, each of the two settings alone and both together, including empty values, a mixed-case Git setting and an unrelated control. Use only harmless non-path markers. Prove the recorder sees supplied markers directly and is reached by the runner. Stop the probe before a case body runs. A forced stop, missing record or recursive test entry never proves isolation.
- Most cases put fake `shellcheck`, `shfmt`, `actionlint` and `cargo` first on `PATH`; fakes record their exact arguments and can print chosen output and exit with a chosen status. They check: each NAME's exact command line; `FILES` (order, only files under `scripts` and `.githooks`, tracked files elsewhere such as `tests/x.sh` excluded, a path with a space kept whole, untracked files ignored); the pass and FAIL output and exit statuses; the log content and its overwrite; the tail being exactly the last 40 lines of a longer log; raw paths (required case `special_file_names_reach_the_tools_unquoted`: tracked `scripts/café.sh`, `.github/workflows/café.yml` and `tests/shell/café_test.sh` reach the fakes exactly as named, with no quotes or octal escapes; where the file system allows, also a name with a tab and one with a double quote, otherwise that part is skipped per the convention); unknown, empty and missing names and extra arguments; `git ls-files` failing and an empty file list; `WORKFLOWS` (only tracked files under `.github/workflows`) and `no workflow files`; the test part: `TESTS` (only tracked `.sh` files under `tests/shell` and `tests/proof`), its exact commands, the count line, that it runs after a failing main command and both failure lines appear in order, that it fails and runs no tool when `TESTS` is empty, and that NOTHING from the test log reaches stdout or stderr (a fake prints a marker string into the test part's output; the marker never appears in the gate's stdout or stderr, only in `target/gate/NAME-tests.log`).
- Required named case: `git_variables_do_not_change_the_file_lists` (`GIT_LITERAL_PATHSPECS`, `GIT_NOGLOB_PATHSPECS` and `GIT_DIR`; `GIT_INDEX_FILE` still names the index to list).
- Real-tool cases run the REAL `shellcheck`, `shfmt` and `actionlint` found on `PATH` (no fakes), so they prove the flags really work. When a case's tool is not on `PATH`, each such case prints `skip NAME: <tool> not on PATH` (CI installs all three, so CI never skips them). Required real-tool cases:
  - `shellcheck_ignores_a_planted_rc_file`: a tracked fixture script triggers one specific ShellCheck code; a planted `.shellcheckrc` in the project disables that code. A control run of `shellcheck` WITHOUT `--norc` (same other flags) shows the rc would silence it; the gate's `shellcheck` check still fails, and its log names that code. It may also plant an `.editorconfig`, with a control showing that file changes the result.
  - `shfmt_result_is_unchanged_by_a_planted_editorconfig`: a tracked fixture script that the gate's flags accept as formatted. A control run of `shfmt -d` WITHOUT the gate's flags shows that a planted `.editorconfig` in the project, and separately one in the user-level fallback location (`$HOME`, with `HOME` pointed at a temp dir that is a parent of the project), each change the formatting; the gate's `shfmt` check passes, with identical log content and exit status, with and without them.
  - `shellcheck_check_fails_naming_the_check_on_a_planted_error`: a tracked script with a real ShellCheck error makes the `shellcheck` check fail with its `FAIL shellcheck:` line.
  - `actionlint_check_fails_naming_the_check_on_a_planted_workflow_error`: a tracked workflow under `.github/workflows/` with a real actionlint error (e.g. an unknown key or a bad expression) makes the `actionlint` check fail with its `FAIL actionlint:` line, and the log names the problem; a valid workflow passes.
  - `tests_lint_counts_real_findings_without_showing_them`: a tracked `tests/shell/x_test.sh` with exactly one real ShellCheck finding (and a marker string in its source) makes the `shellcheck` check print `FAIL shellcheck: tests lint: 1 findings (for the Tester)`, the marker never reaches stdout or stderr, and a clean tracked script under `scripts/` does not make the main part fail.
  - `real_shellcheck_lints_a_test_file_with_a_non_ascii_name`: a clean tracked `tests/shell/café_test.sh` (and a clean `scripts/café.sh`) makes the real `shellcheck` check pass, so the name was not mangled into a file ShellCheck cannot open.
  - `shfmt_check_fails_naming_the_check_on_a_planted_formatting_difference`: a tracked, badly formatted script makes the `shfmt` check fail with its `FAIL shfmt:` line, and the log holds the diff.
- Every fake command the tests generate starts with the line `#!/bin/sh` and is made executable. On Windows, Git Bash treats a file as executable only when it starts with `#!` (or ends in `.exe`), so a fake without that line is silently skipped and the REAL `cargo.exe` or `git.exe` further down `PATH` runs instead. The "no `#!` line" rule below is about the test runner file itself, not the files it generates.
- Lint: before handing over, the Tester runs the test-file commands above on the test runner and fixes every finding (round 59 Q10).
- Output and shell rules are those of `tests/shell/pins.spec.md`'s test conventions: one `ok NAME` / `FAIL NAME: ...` / `skip NAME: reason` line per case, a summary line, exit 0 only if nothing failed; `set -eu`, `LC_ALL=C`, `printf` not `echo`, no `local`, no `eval`, `mktemp -d` + `trap` cleanup, no masked statuses, no comments, no `#!` line.
