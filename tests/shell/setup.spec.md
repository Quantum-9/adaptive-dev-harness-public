# Spec: `scripts/setup.sh`, the bootstrap installer

`scripts/setup.sh` is a POSIX `sh` script. It installs the pinned tools the gate needs, checking each download against a committed sha256 before anything is unpacked or run. The same script runs on a developer machine and in CI, on three platforms. It is run from the root of the project it sets up:

```
sh scripts/setup.sh
```

It finds its library as `pins.sh` in its own directory (`scripts/pins.sh`; see `tests/shell/pins.spec.md` for that library's behaviour and messages). It reads `.config/pins.txt` (the pin file) and writes `target/setup/setup.log` relative to the current directory. It takes no arguments.

## Platforms

`uname -s` and `uname -m` choose the platform:

| `uname -s` | `uname -m` | triple | `EXE` |
| --- | --- | --- | --- |
| `Linux` | `x86_64` | `x86_64-unknown-linux-gnu` | (empty) |
| `Darwin` | `arm64` | `aarch64-apple-darwin` | (empty) |
| starts with `MINGW`, `MSYS` or `CYGWIN` | `x86_64` | `x86_64-pc-windows-msvc` | `.exe` |

Anything else fails with `setup: unsupported platform S-M` (the two `uname` outputs joined by `-`).

## The install directory `BIN`

`BIN` is `$CARGO_HOME/bin` when `CARGO_HOME` is set and non-empty. Otherwise it is `$USERPROFILE/.cargo/bin` on Windows (that is where rustup installs there) and `$HOME/.cargo/bin` elsewhere. On Windows the directory is converted with `cygpath -u` first, because `CARGO_HOME` and `USERPROFILE` arrive in Windows form (`C:\Users\A B\.cargo`), possibly with spaces. On Windows with both `CARGO_HOME` and `USERPROFILE` unset or empty, setup fails with `setup: CARGO_HOME and USERPROFILE are both unset`. The environment passed to the tools is not changed (rustup-init sees `CARGO_HOME` exactly as given).

## Assets

`V` is the tool's pinned version and `T` the triple. Each tool has one asset per supported triple. Skip cargo-mutants entirely on macOS ([ADR-0002](../../docs/adr/0002-second-supervised-judge-session.md)).

| tool | URL | kind | binary inside |
| --- | --- | --- | --- |
| `rustup` | `https://static.rust-lang.org/rustup/archive/V/T/rustup-init` + `EXE` | raw binary | - |
| `just` | `https://github.com/casey/just/releases/download/V/just-V-A`, A = `x86_64-unknown-linux-musl.tar.gz` (Linux), `aarch64-apple-darwin.tar.gz` (macOS), `x86_64-pc-windows-msvc.zip` (Windows) | tar.gz or zip | `just` + `EXE` at the archive root |
| `cargo-nextest` | `https://github.com/nextest-rs/nextest/releases/download/cargo-nextest-V/cargo-nextest-V-A.tar.gz`, A = `x86_64-unknown-linux-gnu`, `universal-apple-darwin`, `x86_64-pc-windows-msvc` | tar.gz | `cargo-nextest` + `EXE` at the archive root |
| `cargo-deny` | `https://github.com/EmbarkStudios/cargo-deny/releases/download/V/cargo-deny-V-A.tar.gz`, A = `x86_64-unknown-linux-musl`, `aarch64-apple-darwin`, `x86_64-pc-windows-msvc` | tar.gz | `cargo-deny-V-A/cargo-deny` + `EXE` |
| `shellcheck` | `https://github.com/koalaman/shellcheck/releases/download/vV/` + `shellcheck-vV.linux.x86_64.tar.gz` (Linux), `shellcheck-vV.darwin.aarch64.tar.gz` (macOS), `shellcheck-vV.zip` (Windows) | tar.gz or zip | `shellcheck-vV/shellcheck` (tar.gz); `shellcheck.exe` at the root (zip) |
| `shfmt` | `https://github.com/mvdan/sh/releases/download/vV/shfmt_vV_P`, P = `linux_amd64`, `darwin_arm64`, `windows_amd64.exe` | raw binary | - |
| `actionlint` | `https://github.com/rhysd/actionlint/releases/download/vV/actionlint_V_P`, P = `linux_amd64.tar.gz`, `darwin_arm64.tar.gz`, `windows_amd64.zip` | tar.gz or zip | `actionlint` + `EXE` at the archive root |
| `cargo-mutants` | `https://github.com/sourcefrog/cargo-mutants/releases/download/vV/cargo-mutants-T.EXT`, EXT = `tar.gz` on Linux and `zip` on Windows | tar.gz or zip | `cargo-mutants` + `EXE` at the archive root |

Each tool is installed as `BIN/<tool>` + `EXE` (`BIN/just.exe`, `BIN/shellcheck`, ...), except rustup, which rustup-init installs itself.

## What setup does, in this order

1. Find the platform (above).
2. Load `.config/pins.txt` with `pins_load`. A bad pin file stops setup here with `pins.sh`'s own message and exit status 1. The selected tools, in download order, are `rustup`, `just`, `cargo-nextest`, `cargo-deny`, `shellcheck`, `shfmt`, `actionlint`, then `cargo-mutants` on Linux and Windows only. Step 6 downloads them.
3. Reject a toolchain override from the environment: if any environment variable whose name equals `RUSTUP_TOOLCHAIN` **ignoring letter case** is present (even empty), fail with `setup: RUSTUP_TOOLCHAIN is set; unset it so rust-toolchain.toml chooses the toolchain`. (On Windows, Rust programs read `Rustup_Toolchain` as `RUSTUP_TOOLCHAIN`.)
   Only names count. An unrelated variable whose value contains a newline followed by `RUSTUP_TOOLCHAIN=nightly` must allow a clean install.
4. Find `BIN` (above).
5. Make a private download directory with `mktemp -d "${TMPDIR:-/tmp}/setup.XXXXXXXXXX"`. Remove it on exit, on success or failure. The explicit template keeps downloads under the selected directory even when [macOS mktemp](https://github.com/apple-oss-distributions/shell_cmds/blob/main/mktemp/mktemp.c) would choose the system temporary directory first.
6. Download all selected assets, in the order of step 2, each with exactly this curl command (curl comes from `PATH`). Each tool's version and sha256 are looked up with `pins.sh` just before its download; a missing pin stops setup there with `pins.sh`'s own message and exit status 1, before that download (so a missing pin late in the list stops setup after the earlier downloads, and still before anything is unpacked or run):

   ```
   curl -q --proto =https --tlsv1.2 --fail --silent --show-error --location --output FILE URL
   ```

   `-q` must be the first argument. `FILE` is inside the download directory. If curl exits non-zero: `setup: download failed: URL`. Right after each download, its sha256 is compared with the pin; on a difference: `setup: sha256 mismatch for URL`. The sha256 command is `sha256sum FILE` on Linux and Windows and `shasum -a 256 FILE` on macOS; the hash is the first space-separated word of its output. Nothing is unpacked, installed or run until ALL selected downloads have passed.
7. Run rustup-init: `FILE -y --no-modify-path --default-toolchain none` (after `chmod +x`).
8. Check rustup's version by its full path `BIN/rustup` + `EXE` (rule below), BEFORE step 9.
9. `BIN/rustup` + `EXE` `set auto-self-update disable`.
10. Reject a rustup directory override for this project. Run `BIN/rustup` + `EXE` `override list`. [rustup 1.29.3](https://github.com/rust-lang/rustup/blob/1.29.3/src/cli/common.rs#L379-L384) prints `no overrides` or one entry per line. It pads the directory on the right to at least 40 characters, prints a TAB, then pads the toolchain to at least 20. Setup splits each row at the last TAB. Preserve tabs and final spaces in directory names when accounting for padding. If a listed directory is the current directory (same directory per `test -ef`, after `cygpath -u` on Windows), fail with `setup: a rustup directory override is set for this project; remove it with: rustup override unset`. Overrides for other directories are ignored (a `rust-toolchain.toml` in this directory beats an override on a parent directory).
    - **Ambiguous padding fails closed.** When rustup's 40-character padding makes a sibling path ending in spaces look identical to the project path, setup can falsely reject the sibling override but never misses a project override because of padding.
    - **TAB in a custom toolchain name.** A TAB in a [custom name allowed by rustup 1.29.3](https://github.com/rust-lang/rustup/blob/1.29.3/src/toolchain/names.rs#L343-L358) can hide a project override from the last-TAB split until M0 moves the check into Rust to read rustup's settings losslessly (deliberate machine tampering is in scope for M1).
11. `BIN/rustup` + `EXE` `toolchain install` (it reads `rust-toolchain.toml`).
12. Run `BIN/rustc` + `EXE` `-vV`; its line starting with `host: ` must be exactly `host: T`, else `setup: rustc host is 'H', expected 'T'` (H = the text after `host: `, empty if there was no such line).
13. Check cargo's release by its full path (round 58 Q18 covers `BIN/cargo`). Run `BIN/rustup` + `EXE` `show active-toolchain`; `N` is the first space-separated word of its first line (CR removed). Run `BIN/cargo` + `EXE` `-vV`; `R` is the text after `release: ` on its line starting with `release: ` (CR removed; empty if there is no such line). `N` must equal `R-T` (the toolchain rustup selected for this directory, which steps 3 and 10 leave to `rust-toolchain.toml`, is the release cargo runs), else `setup: cargo release 'R' does not match the active toolchain 'N'`. No TOML is read.
14. Install the remaining tools in step 2 order. For each archive, run `mkdir DIR/<tool>` inside the download directory `DIR` to keep shared names such as `LICENSE.txt` and `README.md` separate. Extract the downloaded `FILE` without changing directory or adding flags:
    - tar.gz uses `tar -xzf FILE -C DIR/<tool>`.
    - ZIP (Windows only) uses `"SYSDIR/tar.exe" -xf FILE -C DIR/<tool>`, where `SYSDIR` comes from `cygpath -u -S`. A failed lookup reports the command failure and stops setup. The Windows runner lacks `unzip`. The system tar supports ZIP, while the tar found first on Git Bash's PATH may not.

    Resolve the table's "binary inside" path under `DIR/<tool>`, or use the raw download for shfmt. Copy the binary to `BIN/<tool>` + `EXE` (creating `BIN` if needed), `chmod +x` it, then check its version by that full path (rule below).
15. `git config --local core.hooksPath .githooks`, in the current repository [whatever `GIT_*` variable is inherited](audit.spec.md#git-settings).
16. Print exactly one line to stdout and exit 0: `setup ok: add BIN to PATH` (with `BIN` in its POSIX form, e.g. `/c/Users/A B/.cargo/bin`). On Linux setup also tries the sandbox and prints [its result](../contract/linux-sandbox.spec.md#setup), to stderr: this one line stays the only one on stdout. On macOS and Windows a successful setup prints nothing to stderr.

Setup never changes `PATH` for the tools it runs: every installed tool is run by its full path under `BIN`.

Every command setup runs sees `RUSTUP_AUTO_INSTALL=0` in its environment (the auto-install Fence: a rustup proxy or `rustup --version` must never install a toolchain on its own).

## Version rules

Each check runs the command with stdout captured to a file and stderr appended to the log. The exit status is checked FIRST: a non-zero status fails with the command-failure message below, whatever the command printed. Then a trailing carriage return is removed from the line(s) read, and:

| tool | command (full path) | rule |
| --- | --- | --- |
| rustup | `BIN/rustup --version` | line 1 starts with `rustup V (` (round 58 Q24) |
| just | `BIN/just --version` | `V` is a whole word of line 1 (round 58 Q5) |
| cargo-nextest | `BIN/cargo-nextest nextest --version` | `V` is a whole word of line 1 (Q5) |
| cargo-deny | `BIN/cargo-deny --version` | `V` is a whole word of line 1 (Q5) |
| shellcheck | `BIN/shellcheck --version` | line 2 is exactly `version: V` (round 58 Q23) |
| shfmt | `BIN/shfmt --version` | the whole output is exactly one line, `vV` (Q23) |
| actionlint | `BIN/actionlint --version` | `V` is a whole word of line 1 (Q5) |
| cargo-mutants | `BIN/cargo-mutants mutants --version` | `V` is a whole word of line 1 (Q5) |

The words of a line are its parts between spaces (only a space separates; a tab does not). So `just 1.59.0`, `cargo-nextest 0.9.152 (abc 2026-01-01)` and `1.7.12` all pass for their pins, while `just 1.59.01`, `just 1.59.0-rc1`, `just v1.59.0` and `just 1.59` fail for `1.59.0`.

Every choice setup makes per tool or per version rule is over a closed set: each tool and each rule is named, and an unknown one fails with `setup: unknown tool 'TOOL'` or `setup: unknown version rule 'RULE'`. Classify assets by basename. Only the exact shfmt basename in the table is raw at step 14. Anything else outside `.zip` and `.tar.gz` fails with `setup: unknown asset type 'FILE'` even under a directory named `shfmt_v-x`. Reviewers still check each final rejection by hand (round 59 Q17, unreachable fail branches).

(`+ EXE` on every command on Windows.) A rule that does not hold fails with `setup: TOOL: 'COMMAND' printed 'LINE', expected 'WANT'`, where `LINE` is the line checked (CR removed; empty when the output has no such line), and `WANT` is the expected text: `V` for the whole-word rule (e.g. `expected '1.59.0'`), the full line for the "exactly" rules, and the prefix with `*` appended for the "starts with" rule (e.g. `expected 'rustup 1.29.3 (*'`). When shfmt prints more than one line, the message is `setup: shfmt: 'COMMAND' printed more than one line, expected 'vV'`.

## Failures

Every failure prints its message as the FIRST line on stderr and exits with status 1; nothing is printed to stdout. The messages are those given above, plus:

- If creating the log directory fails, the first line is `setup: 'mkdir -p target/setup' failed: no log could be written`. If opening or truncating the log fails, it is `setup: 'create target/setup/setup.log' failed: no log could be written`. Stop before reading pins or downloading anything.
- any other command setup runs (rustup-init, the rustup commands, a version command, `rustc -vV`, `cargo -vV`, `mkdir`, `cygpath`, either archive command, `cp`, `chmod`, `git config`) exiting non-zero: `setup: 'COMMAND' failed: last 40 lines of target/setup/setup.log`, followed by those log lines. `COMMAND` is the command's words joined by single spaces, starting with the path as setup ran it.

`target/setup/setup.log` is created (or emptied) at the start of every run, after step 1. Each command setup runs with its output logged appends its stdout and stderr there.

## Out of scope for `setup.sh`

Validating the pin file (that is `pins.sh`), any check of the environment beyond step 3, and checking which `cargo`, `rustc`, `shellcheck` or `shfmt` is first on `PATH` (built in Rust at M0). The cooldown is checked when a pin is bumped, not at run time.

## Test conventions

- Check project overrides with an embedded tab and a final space in separate real directory names on Unix. Skip each unsupported name only with a named filesystem reason. An override on an unrelated directory must still allow setup. Also check a tab inside the path through the fixture's Windows path converter so the separator regression runs on every host.
- Exercise both early failures with a regular file at `target` and a directory at `target/setup/setup.log`, respectively. Check the first diagnostic, exit status and absence of downloads.

- `setup_honors_tmpdir_on_macos` checks that setup passes an explicit template under a `TMPDIR` containing a space even when the default directory would be elsewhere. Verify cleanup.
- For Windows fixtures, have `cygpath -u -S` return a private fixture directory containing a space. Provide a fake `tar.exe` there that checks the ZIP command and extracts the fixture ZIP with Python's `zipfile`. `setup_installs_windows_zips_without_unzip` proves installation without `unzip`, even if a different tar is first on PATH. A failed system directory lookup or a non-zero ZIP extractor exit must fail setup with the command-failure message. Keep the tar.gz checks separate.

- Tests live in `tests/shell/`. The runner is `tests/shell/setup_test.sh`, run as `sh tests/shell/setup_test.sh` from the repo root. It runs the real script as `sh "$repo/scripts/setup.sh"` (with `$repo` found from the runner's own location, `tests/shell/../..`), with the current directory set to a fresh fixture project per case. Tests never edit anything under `scripts/`.
- Only the unknown-asset case may make a temporary copy of setup, with `pins.sh` and `git-env.sh` beside it. The fixed table has no unknown file, so substitute only the URL suffix `/shfmt_v${setup_v}_$setup_shfmt` with `/unknown` in that copy. Serve the same verified bytes at that URL under a `shfmt_v-x` temp parent. Require the unknown-asset failure naming that file. All other cases use the original script without reading or copying its source.
- `setup_prevents_implicit_toolchain_installs` verifies that the rustup version check and proxies see auto-install disabled even if the caller enabled it. `setup_ignores_user_curl_config` verifies that every download starts with `-q`, since later arguments cannot disable curl's default config.
- Never touch the network, the real `CARGO_HOME`, `RUSTUP_HOME`, `HOME` or git config: each case sets `CARGO_HOME`, `RUSTUP_HOME`, `HOME`, `TMPDIR` (and on a faked Windows, `USERPROFILE`) to directories inside its own temp dir, and puts a directory of fake commands first on `PATH`: at least `curl` (serving fixture files by URL and recording its arguments) and `uname` (choosing the platform). Fakes may also stand in for `cygpath`, `sha256sum`/`shasum`, `git` and anything else setup takes from `PATH`. All three platforms are exercised through a fake `uname`, on whatever host runs the tests.
- The fixture project is a temp dir with `git init`, a `.config/pins.txt` whose sha256 values match the fixture assets, and a `rust-toolchain.toml`. Fixture assets are built at run time: a fake rustup-init (a shell script) that, when run, creates fake `rustup` (answering `--version`, `set auto-self-update disable`, `override list`, `toolchain install` and `show active-toolchain`), `rustc` and `cargo` (answering `-vV`) scripts in `BIN`; archives holding fake `just`, `cargo-nextest`, `cargo-deny`, `shellcheck`, `actionlint` and, where selected, `cargo-mutants` scripts at the paths in the asset table; a fake `shfmt`. Every fixture archive also holds a `LICENSE.txt` and a `README.md`, as the real ones do, so a clash between archives would show. Setup runs with stdin from `/dev/null`, so a command that stops to ask fails instead of hanging. Fakes record what they were called with (and with which `RUSTUP_AUTO_INSTALL`), so order and arguments can be asserted. tar.gz archives are made with `tar -czf`; zip archives with `python3 -m zipfile -c` (or `python` when `python3` is missing).
- Required named case: `setup_fails_when_a_version_command_prints_the_right_line_then_exits_nonzero`: the installed `just` (at the full path setup checks) prints `just V` and exits non-zero; setup must fail with the command-failure message for that command.
- **Fixture Git environment isolation.** Before any fixture-owned Git command, including both filename-probe modes and their shared initialization, reject the fixture setup if it cannot discard inherited environment keys whose names start with `GIT_` (case-insensitive). Establish only the Git defaults the fixture needs, and keep all of their paths inside the current fixture. Do not pass caller keys to a fixture-owned Git invocation or carry them between cases.
- An explicitly provided input to the setup process under test remains visible to that process only. The fixture's Git invocations and later cases must not inherit it. Keep the existing named skips for unsupported directory names and the existing setup behavior checks.
- A separate inert recorder must distinguish both probe modes and common initialization. Require clean and explicitly supplied-input controls, no real Git for the recorder exercise, and an intended red specifically for unexpected inheritance. Reuse the same regression for green. These checks measure fixture isolation, not production setup or repository effects.
- **Opt-in fixture-startup verification.** Provide one fixture-owned, explicit test-only selection reached through an approved narrow Just entry point. It must exercise the same fixture startup used by the normal suite, for the supported filename-probe cases and common initialization, with no copied startup code. Require a verified inert Git recorder before exercising the path; reject a missing or misresolved recorder rather than falling back to real Git. The selected check stops before invoking production setup or dispatching unrelated cases. A broken selector, missing recorder, or unsupported fixture must not count as the intended regression failure. With no selection, the full suite, normal assertions, and existing named skips remain unchanged. The red and green runs must use the same test and entry point.
- Required named case: `setup_sets_the_hooks_path_whatever_the_git_variables` (`GIT_CONFIG`, `GIT_DIR` and `GIT_COMMON_DIR`).
- Every successful case checks the whole stderr: on the faked Linux the sandbox lines that fit the host the suite runs on, elsewhere nothing. The named cases `usable_sandbox_is_reported` and `unusable_sandbox_prints_the_steps` ([situations](../contract/linux-sandbox.spec.md#setup)) need a working `bwrap`. A Linux without one fails them. A system that is no Linux prints a `skip` line with that reason.
- Required named cases: `setup_fails_when_cargo_release_differs_from_the_active_toolchain` (`show active-toolchain` names `1.100.1-T`, `cargo -vV` prints `release: 1.100.2`; setup fails with the cargo release message), and `setup_unpacks_archives_that_share_file_names` (on the faked Windows and on Linux, all archives hold `LICENSE.txt` and `README.md`; setup succeeds).
- Cover at least: each platform's URLs and install names, including actionlint and cargo-mutants, macOS without a mutants pin, a corrupt last mutants download and an incorrect installed mutants version; the success line and `core.hooksPath`; every failure message; that nothing is unpacked or run (rustup-init never runs) after a bad pin, a missing pin or any tampered or failed download, including one late in the list; the version check before `set auto-self-update disable`; `RUSTUP_AUTO_INSTALL=0` for every command; `RUSTUP_TOOLCHAIN` in any letter case; an override on the current directory (rejected) and on a parent directory (accepted); a Windows-form `CARGO_HOME` with spaces and the `USERPROFILE` fallback; each version rule, including a CRLF line that passes and a near-miss that fails (for the whole-word rule: the version with an extra digit, a suffix, a `v` prefix, and joined to the next word by a tab); the cargo release check, including a CRLF `release:` line that passes and a missing `release:` line that fails; the download directory removed on success and on failure.
- Every fake command and fake binary the tests generate starts with the line `#!/bin/sh` and is made executable. On Windows, Git Bash treats a file as executable only when it starts with `#!` (or ends in `.exe`), so a fake without that line is silently skipped and the REAL `curl.exe`, `uname.exe` or `git.exe` further down `PATH` runs instead (a real `curl` would reach the network). The "no `#!` line" rule below is about the test runner file itself, not the files it generates. Each case should also prove its fakes are the ones that ran (e.g. the fake `curl` recorded the call).
- Lint: before handing over, the Tester runs the gate's ShellCheck and shfmt commands for test files (see `tests/shell/gate.spec.md`) on the test runner and fixes every finding (round 59 Q10).
- Output and shell rules are those of `tests/shell/pins.spec.md`'s test conventions: one `ok NAME` / `FAIL NAME: ...` / `skip NAME: reason` line per case, a summary line, exit 0 only if nothing failed; `set -eu`, `LC_ALL=C`, `printf` not `echo`, no `local`, no `eval`, `mktemp -d` + `trap` cleanup, no masked statuses, no comments, no `#!` line.
