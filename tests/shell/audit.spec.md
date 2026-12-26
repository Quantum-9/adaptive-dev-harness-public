# Spec: `scripts/audit.sh`, the diff audit

`scripts/audit.sh` is a POSIX `sh` script. It reports what a PR changes that a reviewer must see: suppressions, removed or skipped tests, comments outside [G8](../../docs/good-code.md#g8-no-comments), shadow configs and protected paths ([ADR-0002](../../docs/adr/0002-second-supervised-judge-session.md), item 1). It is run from the repo root:

```
sh scripts/audit.sh BASE
```

`BASE` is the PR base SHA in CI. Use the actual PR head as `HEAD`. Run on Linux, Windows and macOS. The owner makes these jobs required after this PR merges (round 60 D1). Git supplies history and file content. Cargo builds and lists tests in disposable clones. Leave the source checkout's tracked files, index, refs and config untouched.

## The diff it reads

Walk the linear history from `M = git merge-base BASE HEAD` in `git rev-list --reverse M..HEAD` order. Compare each commit C with its parent P, even if another commit undoes the change. Reject ambiguous history. Use the same pairs for red-first.

- Read raw `git diff-tree -r -z --no-renames --ignore-submodules=none --name-status P C`. A rename is a deletion plus an addition. A submodule with another commit is a changed path, whatever `.gitmodules` says. Treat paths as literal data, including spaces. Reject newline paths: the audit exits 2 and no declaration can cover it.
- Read `git diff-tree -r -p -U0 --no-renames --ignore-submodules=none --no-ext-diff --no-textconv --text --no-color --inter-hunk-context=0 --diff-algorithm=myers --indent-heuristic P C -- PATH` per literal path. Even a binary attribute cannot hide lines. Read file content as UTF-8 and replace each invalid sequence with U+FFFD, so that a file in another encoding is still scanned. In a `#` file, then drop every NUL before looking for marks, as shells do. So comments in UTF-16 text are found too. Only `CODEOWNERS` must be valid UTF-8. Number additions at C and removals at P. Use complete blobs for context across hunks.
- Exempt `Cargo.lock` and `*.md` from content checks only. Still check paths, including this spec.

### Git settings

No result may depend on a user's or a repository's Git settings, or on an inherited `GIT_*` variable. Only the commits and the files they hold count, including a committed `.gitattributes`.

- **In `crates/judge`** one function starts every Git command, for the audit, red-first and [the mutation diff](mutants.spec.md#what-it-runs). It removes every inherited variable whose name starts with `GIT_`, in any letter case. Then it sets `GIT_CONFIG_NOSYSTEM=1`, `GIT_CONFIG_GLOBAL=/dev/null`, `GIT_ATTR_NOSYSTEM=1`, `GIT_NO_REPLACE_OBJECTS=1` and `GIT_GRAFT_FILE` to a path that does not exist, so that no system or user setting, replacement ref or graft has an effect. It passes `-c core.attributesFile=/dev/null`, `-c core.quotePath=false` and `-c diff.suppressBlankEmpty=false`.
- The repository's own `.git/config` is still read. So use commands that ignore its display settings: `git diff-tree`, never `git diff`, and `git cat-file commit` for a commit message, never `git show`. The message is everything after the first blank line. Read its bytes as UTF-8, whatever encoding the commit names, and replace each invalid sequence with U+FFFD. So a commit made with another `i18n.commitEncoding` is still checked, and a declaration whose path is damaged matches nothing.
- Make a scratch clone with an empty `--template=`, so that it gets no hook and no attributes file.
- **In `scripts/`** every script that calls Git itself (`gate.sh`, `setup.sh`, `bisect.sh`, `kani.sh`) first sources `scripts/git-env.sh`. That removes the same inherited variables and exports the same `GIT_NO_REPLACE_OBJECTS` and `GIT_GRAFT_FILE`. `gate.sh` keeps `GIT_INDEX_FILE`, because a hook gets the index of the commit being made there. User settings stay in force in these scripts: none of them changes the commands they run, and `git bisect` works in the user's own checkout.
- A setting that Git itself refuses, such as an unknown value, is a Git error. It fails the check and never changes a result.

## Declarations

Read the full message of C. Each finding consumes one matching line beside the substantive `Why:` (round 60 D1–D3). For example:

```
Audit: allow crates/harness/tests/smoke.rs — test-only panic is the assertion
Audit: protected-path scripts/gate.sh — ADR-0003
```

Match the exact kind and repository-relative path, then the literal delimiter ` — ` and a non-blank reason. No wildcards, blank reasons, cross-commit credit or reuse, even for repeated findings at the same path. Malformed lines grant nothing. Show both declared and undeclared counts. A declaration requests review. The owner approves by review and merge.

- `protected-path`: one finding per changed path matching CODEOWNERS at P **or** C, even for a mode change, deletion or change to CODEOWNERS itself. Read CODEOWNERS as described in [CODEOWNERS patterns](#codeowners-patterns). Check both sides so dropping ownership cannot hide an edit.
- A protected-path reason must name an exact `ADR-NNNN` token (four digits). Require a matching regular file `docs/adr/NNNN-<slug>.md` in the Git tree of BASE or HEAD. A missing number, absent file or working-tree-only file leaves the finding undeclared. A PR may introduce its own ADR. Reviewers check content and applicability (round 60, ADR use).
- Independent findings accumulate. Editing a protected shadow config needs both kinds. Approval of a ShellCheck directive still requires stop-and-ask before adding it.

### CODEOWNERS patterns

Read each non-blank line of [CODEOWNERS](../../.github/CODEOWNERS) as a pattern and owner(s). Reject missing owners and unsupported syntax with the line number. An owner is `@` followed by a name without `#`. Anything else, including an email address or a lone `@`, is unsupported. The file allows no comments: `# note` and `/a @o;#note` are both rejected. Match whole path components case-insensitively. A pattern without a trailing slash can name a file or a directory. A directory matches itself and everything below it, with or without a trailing slash in the pattern, so `/docs` and `/docs/` both protect `docs/a.md`. Neither protects `docs2/a.md`. (This parser was once to be shared with a Claude Code guard, which OS-user isolation replaced; see [round 60, decision A](../../docs/grill/grill-notes.md#round-60-second-judge-session-plan-decisions).)

| Form | Meaning | Example |
|---|---|---|
| `/path/` | literal directory rooted at the project | `/tests/shell/` |
| `/path` | literal file or directory rooted at the project, including nested paths | `/docs/rust.md`, `/docs` |
| `**/NAME` | file or directory component at any depth | `**/Cargo.toml` |
| `**/DIR/` | directory at any depth | `**/.cargo/` |

## Findings

Each finding has a kind. A file is a **test file** when a directory component of its path is `tests` and it is not a `*.spec.md` file. Its own name does not count: `docs/tests` is an ordinary file. Treat test identities with no verified path as Tester-only too. The builder sees counts (round 59 Q10, below).

### Suppressions

| kind | where | matches | example that is reported | example that is not |
|---|---|---|---|---|
| `allow` | `*.rs` | the word `allow` or `warn` directly followed by optional spaces and `(`, not preceded by a letter, digit, `_`, `.` or `:`. Also the word `automatically_derived` anywhere | `#[allow(clippy::unwrap_used)]`, `#![allow(dead_code)]`, `#[cfg_attr(test, allow(clippy::panic))]`, a line `    allow(clippy::panic, reason = "x")` inside a multi-line `cfg_attr`, `#![warn(warnings)]`, `#[automatically_derived]` | `perms.allow(x)`, `Policy::allow(x)`, `allowed(x)`, `warn!(x)` |
| `expect` | `*.rs` | the same rule for the word `expect` | `#[expect(clippy::too_many_lines, reason = "x")]`, `#![expect(unused)]`, `#[cfg_attr(test, expect(dead_code))]` | `value.expect("msg")`, `Option::expect(v, "m")` |
| `rustfmt-skip` | `*.rs` | `rustfmt::skip` or `rustfmt_skip` anywhere | `#[rustfmt::skip]`, `#![rustfmt::skip]`, `#[rustfmt::skip::macros(vec)]` | `skip_whitespace()` |
| `mutants-skip` | `*.rs` | `mutants::skip` anywhere | `#[mutants::skip]`, `#[cfg_attr(test, mutants::skip)]` | |
| `cfg-clippy` | `*.rs` | each word `clippy`, whatever stands around it, unless it starts a lint name in a list: `::`, one name, then `,` or `)` | `#[cfg(not(clippy))]`, `#[cfg_attr(clippy, allow(x))]` (also `allow`), `m!(not(clippy))`, `#[clippy::msrv = "1.0.0"]` | `#[cfg(test)]`, `#[deny(clippy::panic)]`, `#[cfg_attr(test, allow(clippy::x))]` (only `allow`) |
| `lint-level` | any `Cargo.toml` | a new `allow` level or a lost `deny` or `forbid` in member or workspace lint tables, including inline `level` entries | added `unwrap_used = "allow"`, added `pedantic = { level = "allow", priority = -1 }`, removed `todo = "deny"` | added `todo = "deny"`, removed `x = "allow"` |
| `shellcheck-directive` | shell files | a `#` that counts (see [below](#comments-outside-g8)) and is followed by `shellcheck`, with no visible ASCII character between them | `# shellcheck disable=SC2086`, `  #shellcheck source=pins.sh` | `printf '%s\n' "# shellcheck"` (the `#` follows a quote) |
| `shellcheck-rc` | any path | a changed path whose last component is `.shellcheckrc` or `shellcheckrc` | added `tests/.shellcheckrc` | |

[Findings on unchanged lines](#findings-on-unchanged-lines) says when a suppression counts. In Rust these words count wherever they stand outside literals and comments, in an attribute or not. `warn` is among them because `warn(warnings)` undoes the gate's `-D warnings`, and `automatically_derived` because it silences lints such as `unused_variables`. Treat whitespace, line breaks and intervening comments as token separators. Whitespace is what rustc reads as whitespace (Unicode `Pattern_White_Space`), so U+0085, U+200E, U+200F, U+2028 and U+2029 separate tokens and hide nothing. Outside literals and comments, every other character beyond ASCII is part of a name, also a combining mark such as U+0301. A raw name counts as the plain one, because rustc and rustfmt obey `#[r#allow(x)]` and `#[rustfmt::r#skip]`. Match split names and punctuation such as `allow` followed on the next line by `(x)`, or `clippy :: x`. Report each suppression once, at its first token. One attribute can yield several kinds. Count newly ignored tests through the listing below.

In a member's `[lints]` table only the key `workspace` may be a boolean. Cargo itself rejects `workspace = false` and a table under that key, so the audit need not. Support Cargo lint levels as quoted strings, inline tables and dotted or nested `level` keys. Compare old and new levels by lint, including deletions. The finding names the line that holds the lint's own key in its table, at P for a removed level and at C otherwise, wherever else the name appears. Reject unsupported lint syntax explicitly. Reviewers check macro expansion, generated code and other indirect changes outside these source forms.

### Findings on unchanged lines

A change elsewhere in the file can make an unchanged line active, for example by deleting the `/*` above it. It can also change what an unchanged suppression covers, for example when another item or a condition moves. The audit does not try to tell when that happened. It takes any change to a file as a doubt about the whole file ([ADR-0033](../../docs/adr/0033-count-marks-without-reading-around-them.md)):

- **Rust.** Each commit that adds or changes a file reports every suppression and every comment that the file then holds, each as its own finding, whichever lines changed. An edit in the body under a reviewed suppression reports it again too.
- **`#` files.** Each finding on an added line counts, and so does each `shellcheck-directive` on an unchanged line. When unchanged lines hold comments as well, the commit gets one more `comment` for all of them, with the number of the first such line.

A change of the file's mode alone counts as a change. A deleted file gives no finding here. Nothing is compared with the text at P. The finding has the line number at C, like any other.

| P | C | result |
|---|---|---|
| `/* EXTERNAL: https://example.com/x`, `#![allow(clippy::unwrap_used, reason = "x")]`, `*/` | only the middle line is left | `allow` on line 1 |
| an `#[allow(x)]` that is active, and an equal line inside a block comment further down | the first is deleted, the second uncommented | `allow` on the second |
| `#![allow(`, `dead_code,`, `/* EXTERNAL: https://example.com/x`, `clippy::unwrap_used,`, `*/`, `)]` | the third and fifth lines are deleted | `allow` on line 1 |
| `#[allow(x)]`, `fn a() {}` | `fn b() {}` is added between them | `allow` on line 1 |
| `#[allow(x)]`, `#[cfg(any())]`, `fn a() {}` | the second line is deleted | `allow` on line 1 |
| `#[allow(x)]`, `fn a() {`, `}` | a line is added inside the body | `allow` on line 1 |
| two functions, each under its own `#[allow(x)]` | a blank line is added at the end | two `allow`, one on the line of each |
| `: <<'X'`, `# shellcheck disable=SC2086`, `X` in a script | only the middle line is left | `shellcheck-directive` on line 1 |
| a script with `# a` on line 2, `# b` on line 3 and `# shellcheck disable=SC2086` on line 4 | `# c` is added as line 5 | `comment` on lines 2 and 5, `shellcheck-directive` on line 4 |
| `#!/bin/sh` on line 1 of a hook | a line is added above it | `comment` on line 2 |

### Comments outside G8

The audit checks these file types, a closed list:
- Rust (`*.rs`): recognise `//` or `/*` even when attached to a token, as in `x();//note` or `x/*note*/`. `///` and `//!` doc comments count as comments.
- `#` files: shell (`*.sh` and every file under `.githooks/`), TOML (`*.toml`), YAML (`*.yml`, `*.yaml`), `justfile`, `.gitattributes`, `.gitignore` and `*.txt` under `.config/`. [CODEOWNERS](#codeowners-patterns) allows no comments, so it is not scanned for them. A `#` counts by the characters around it alone:
  - in a shell file, unless the character directly before it on the line is a visible ASCII character (U+0021 to U+007E) other than `;`, `|`, `&`, `(`, `)`, `<`, `>` and a backquote. So it counts at the start of a line, in `true;#note`, and after a byte order mark or any other character beyond ASCII, because ShellCheck skips some of those. `a#b`, `${#list}`, `$#` and `"# shellcheck"` do not;
  - in every other `#` file, always.

  Quotes, here-documents, block scalars and recipes make no difference: a `#` that counts is a finding even in quoted text. A line gives at most one finding of each kind.

Allowed, never reported:
- in `*.rs`, a comment whose text starts with `SAFETY: ` and holds an ASCII letter or digit after that;
- in any checked type, a comment whose text starts with `EXTERNAL: https://` (good-code G8; the proofs spec's `# EXTERNAL: <link> <reason>` form). In a `#` file this exempts that `#` only, not another one on the line;
- line 1 of a file under `.githooks/` when it is exactly `#!/bin/sh`;
- a ShellCheck directive (it is reported as `shellcheck-directive` instead, never twice).

Every other comment is kind `comment`. Examples:

| added line | file | result |
|---|---|---|
| `let n = 1; // count` | `src/a.rs` | `comment` |
| `/// Returns the id.` | `src/a.rs` | `comment` |
| `// SAFETY: the handle is owned by this struct` | `crates/harness-os/src/job.rs` | none |
| `let url = "https://x";` | `src/a.rs` | none (inside a string) |
| `set -eu # strict` | `scripts/a.sh` | `comment` |
| `n=${#list}` or `[ "$#" -eq 1 ]` | `scripts/a.sh` | none |
| `# EXTERNAL: https://github.com/koalaman/shellcheck/issues/1 tar quirk` | `scripts/a.sh` | none |
| `#!/bin/sh` on line 1 | `.githooks/pre-commit` | none |
| `#!/bin/sh` on line 1 | `scripts/a.sh` | `comment` |
| `# pinned 2026-12-01` | `.config/pins.txt` | `comment` |
| `// SAFETY: ` and U+200E, or `// SAFETY: …` | `src/a.rs` | `comment` |
| `echo "a # b"` | `scripts/a.sh` | `comment`, a false alarm to declare |
| `echo é#note` | `scripts/a.sh` | `comment`, a false alarm to declare |
| `x=" # EXTERNAL: https://example.com" # note` | `scripts/a.sh` | `comment` |
| `name: "a # b"` or `color: "#fff"` | `.github/workflows/a.yml` | `comment`, a false alarm to declare |
| `x := 'a'#note` | `justfile` | `comment` |
| `x=1#note` | `a.toml` | `comment` |

In Rust, quoted text holds no findings, and scanning continues right after it ends. A string literal runs to its closing quote, on any number of lines: plain, byte and C strings with backslash escapes, and raw strings (`r"…"`, `r#"…"#` and more `#`, also after `b` or `c`), where a backslash is an ordinary character. A character or byte literal such as `'"'`, `'\"'`, `'\''` or `b'"'` is one token. A lifetime such as `'a` is one token and not a quote. So are a raw identifier such as `r#type`, a raw lifetime such as `'r#a`, and a literal with its suffix, as in `"a"r`. An `r`, `br` or `cr` that belongs to such a token starts no raw string, so `m!('r"\"");` holds the lifetime `'r` and the string `"\""`. So `/*`, `//`, `#[allow(x)]` or a quote inside a literal never starts or hides anything, and an attribute after the literal is reported even on the same line. A suppression whose arguments hold a literal, as in `cfg_attr(all(), doc = r"\", allow(dead_code))`, is still found. Block comments nest, as in Rust: each `/*` inside a comment needs its own `*/`. The comment runs to the `*/` that closes its first `/*`, or to the end of the file, and is one comment on the line it starts on. Quotes inside it mean nothing. So `/* a /* b */ " */` followed by `#![allow(x)]` is one comment and one `allow`. A `#!` at the start of the file, after an optional byte order mark, begins an interpreter line unless the next token is `[`. Whitespace and comments that are not doc comments may stand between them. rustc ignores the whole line, so it is one `comment` and nothing in it opens anything.

Reviewers check other file types. Declare any false alarm for review.

### Shared Rust test listing

One helper serves audit and [red-first](red-first.spec.md). For each revision use a fresh temporary `git clone --template= --no-checkout --shared` and detached checkout with that revision's config. Within a runner use one absolute `CARGO_TARGET_DIR` under `target/` for both checks and all revisions. Run sequentially. Keep each revision's results separate. Never reuse a list from a different SHA or platform.

Run `cargo nextest list --locked --workspace --message-format json` with the default filter. Parse stdout as one [nextest list object](https://docs.rs/nextest-metadata/latest/nextest_metadata/struct.TestListSummary.html), separately from stderr. In `rust-suites` use each listed suite's `binary-id` and each key of its `testcases`. The runnable set retains only `ignored: false` and `filter-match.status == "matches"`. Exclude skipped suites and mismatches from that set.

For the **compiled inventory**, repeat the same listing with `--ignore-default-filter --run-ignored all` so even a whole suite hidden by the default filter is visible. Keep every pair and its `ignored` flag. Require both lists to agree on shared identities and flags, and every runnable pair to be in the inventory. Fail on an invalid or incomplete listing, unknown status, empty or duplicate binary ID or test identity, or command failure. Never substitute an empty set.

### Removed or skipped tests

- `test-file-removed`: each deleted test file at P, including a rename.
- `test-ignored`: each pair flagged ignored at C that was absent or non-ignored in P's compiled inventory (round 40 item 8, Diff audit). This includes a test added already ignored, even behind a filter, and a runnable test that becomes ignored. An unchanged ignore produces no finding.
- `test-removed`: each pair runnable at P but no longer runnable at C, including a rename or filter exclusion. Count a transition to ignored once under `test-ignored` only. Always report a runnable count drop, including losses to ignores, as `SHA runnable test count dropped by N` in the output and the summary log. Print no such line when the count stays equal or grows. Report individual findings even when totals stay equal.
- For both pair findings require the changed path responsible and a reason beginning `BINARY-ID TEST-NAME — ` followed by the explanation. Match the pair exactly and verify the path changed. Reviewers check causality because a filter or config can remove a test outside its source file. The [red-first rename mapping](red-first.spec.md#identity-and-availability) uses the compiled inventories independently. A filtered old identity can have a rename declaration without a removal finding.
- Reviewers check skips invisible to these lists, including tests absent on all runners, platform-only skips outside the matrix, dynamic skips and shell cases.

### Shadow configs (round 58 Q1)

`shadow-config`: any added, modified or deleted path matching one of `**/clippy.toml`, `**/.clippy.toml`, `**/rustfmt.toml`, `**/.rustfmt.toml`, a path with a `.cargo` directory component, `**/rust-toolchain`, `**/rust-toolchain.toml`, or a path under the root folders `.config/` or `.githooks/`. Matching is case-insensitive, because Windows and macOS file systems are. For example, `crates/x/.Cargo/config.toml` is reported.

## Output

- Print non-test findings in commit order, then path, line and kind, with SHA and declaration status. Include kind, path and applicable line number or test pair. A removed pair without a valid declaration has no verified source path. Route its identity only to the Tester, including when the pair looks like a source path.
- Give the builder only counts for test files and unclassified pairs on stdout, stderr and in the summary log (round 59 Q10). Keep their details in `target/audit/tests.log` for Testers only, each finding with a line number followed by that source line. Read the line from the side its number refers to: P for a removed lint level, C otherwise. So a finding from a deleted or shortened `tests/**/Cargo.toml` is an ordinary finding that can be declared. The summary log `target/audit/audit.log` contains counts in place of test-file details. The count line `N findings in test files` appears only when N is at least 1. Replace both logs on each valid run.
- Print the totals of all findings, test files included, as `audit: D declared, U undeclared`.
- Exit 0 with the [pass line](#no-empty-pass) if every finding is declared, including zero findings, and every file at HEAD is [protected or listed](#protected-by-default). Otherwise exit 1 with `FAIL audit: N undeclared findings`.
- Exit 2 for usage (expect one verified base commit, no log on bad arguments; an empty BASE or one that starts with `-` is a usage error, even when a ref has that name), Git, parser, clone or listing errors. Name the failing operation and revision, e.g. `audit: test-list-failed REV` with the log path. Git itself can fail while it looks up BASE, for example on a broken `.git/config` or in a checkout that belongs to another user. That is not a wrong base: print `audit: git failed: rev-parse BASE`. The same holds when BASE is a full object ID, a branch or a tag, and the object that it leads to is missing from the repository. A name that Git does not know, or that leads to a file or a tree, is a wrong base. Red-first does the same. Such failures cannot be declared away (G3).

The script follows the shell rules of `pins.sh` (`set -eu`, `LC_ALL=C`, `printf`, no `local`, no `eval`) and never hides a command's exit status inside a pipeline or `$(...)`.

## No empty pass

**Draft, design review by another model family pending.** Rule 1 of [ADR-0032](../../docs/adr/0032-recurring-findings-become-checks.md).

What must be true: the audit says how many commits and files it judged, and a range without a commit never passes.

- The pass line is `pass audit: N commits, F files`. F is the number of files in the tree of HEAD, which [the next section](#protected-by-default) checks.
- **No commit.** When the range from the merge base to HEAD is empty, also because BASE is ahead of HEAD, exit 2 with `audit: no commits between BASE and HEAD. Commit the change, or name an older base`, with BASE as given.
- **The cases with zero.** Zero findings pass, because the counts show what was read. An empty test listing at a revision is valid, because each test that it lost is a [finding](#removed-or-skipped-tests).

| Case, in `tests/shell/audit_test.sh`, on Linux, macOS and Windows | Kind |
|---|---|
| `range_without_commits_fails`: BASE is HEAD, and BASE is ahead of HEAD | violation |
| `pass_line_counts_commits_and_files`: exact line | control |

Fix in the same change: `crates/judge/src/history.rs:68-85` accepts an empty range, and `crates/judge/src/audit.rs:208` prints no count. For the Tester: `tests/shell/audit_test.sh:204`, `:614`, `:859`, `:1087` and `:1129` name the old line.

## Protected by default

**Draft, design review by another model family pending.** Rule 3 of [ADR-0032](../../docs/adr/0032-recurring-findings-become-checks.md).

What must be true: every file in the tree of HEAD is protected by [CODEOWNERS](#codeowners-patterns) or matches a line of `.config/unprotected.txt`. So a new check file cannot be forgotten: until somebody decides, the audit fails.

### The list

`.config/unprotected.txt` has one path per line, without blank lines or comments. An empty file is valid and means that every file is protected. Two forms exist:

| Form | Meaning | Example |
|---|---|---|
| `/PATH` | exactly this file | `/README.md` |
| `/crates/NAME/src/` | everything below the source folder of one package | `/crates/harness/src/` |

- No other folder can be listed. A line such as `/crates/` or `/docs/` would let a new check in unseen.
- A line lists only ordinary files (mode 100644 or 100755). A link or a submodule below a listed folder can bring in anything, so it must be protected.
- Lines compare the letter case, unlike CODEOWNERS. A difference can then only add an error.
- Each line must match at least one file at HEAD that CODEOWNERS does not protect. So no line can wait for a later file.
- CODEOWNERS wins. `crates/harness/src/proofs.rs` stays protected although its folder is listed.
- `.config/` is protected, so each new line needs a declaration that names an ADR.

The first list is `/README.md` and `/crates/harness/src/`.

### New lines in CODEOWNERS

| Line | Covers |
|---|---|
| `**/tests/`, in place of `/tests/shell/`, `/tests/proof/`, `/tests/fitness/`, `/tests/kani/` and `/tests/tla/` | these five, `tests/bans/`, `tests/contract/`, `tests/adapter/`, every `crates/*/tests/`, and any later test folder. The [accepted forms](#codeowners-patterns) have no `*` inside a path, so one line for `crates/*/tests/` is not possible |
| `/docs/adapters/` | the adapter documents |
| `/Cargo.lock` | the versions of all dependencies |
| `**/.gitignore`, and `**/.gitattributes` in place of `/.gitattributes` | also such a file inside a listed source folder, where it could hide other files or change how Git treats them |

### The check

Read the files and their modes with `git ls-tree -r -z HEAD`, and CODEOWNERS and the list from HEAD too. The working tree does not count. Check HEAD only: a file that one commit adds and a later one lists is in order. Do this before the first test listing and print the problems at once, because the listings take minutes. Then go on with the rest.

These problems are no findings, and no `Audit:` line covers them. The way out is always one of the two files. Print each on stderr and in the summary log, list lines first, then files by path. A path with a line break exits 2, as in [the diff](#the-diff-it-reads).

| When | Message |
|---|---|
| a file is in neither | `audit: PATH is neither protected nor listed. Add it to .github/CODEOWNERS, or, if no check depends on it, to .config/unprotected.txt` |
| a listed path is a link or a submodule | `audit: PATH is a link or a submodule, which .config/unprotected.txt cannot list. Replace it with an ordinary file, or add it to .github/CODEOWNERS` |
| a line has another form | `audit: .config/unprotected.txt:N: 'LINE' is no file and no /crates/NAME/src/. Write one of these two forms` |
| a line matches no unprotected file | `audit: .config/unprotected.txt:N: 'LINE' matches no unprotected file. Delete the line` |
| the list is missing at HEAD. This is the only problem then: no file is compared, and N is 1 | `audit: .config/unprotected.txt is missing. Commit it, also when it is empty` |
| after any of these, exit 1 | `FAIL audit: N problems with protected files` |

When there are undeclared findings too, both `FAIL` lines appear.

The pure part is `Owners::unlisted` in the [library](#library-interface), so that tests can plant files without Git.

### Planted violations and controls

In `crates/judge/tests/owners.rs`, on Linux, macOS and Windows. The first four read the real CODEOWNERS and the real list:

| Case | Kind |
|---|---|
| `the_repository_protects_every_test_folder`: `tests/contract/a.rs`, `tests/adapter/a.rs`, `crates/harness/tests/smoke.rs`, `crates/new/tests/x/y.rs` | violation today |
| `the_repository_protects_lock_ignore_and_attribute_files`: also in `crates/harness/src/`, and `docs/adapters/a.md` | violation today |
| `a_new_file_that_nobody_listed_is_named`: `crates/newcheck/src/lib.rs`, `docs/new.md`, `newcheck.toml` | violation |
| `listed_and_protected_files_pass`: `README.md`, `crates/harness/src/main.rs`, `scripts/gate.sh` | control |
| `a_list_line_of_another_form_is_rejected`: `/`, `/crates/`, `/crates/harness/`, `/docs/`, `/crates/*/src/`, `/crates/a/src/x/`, `**/src/`, `README.md`, an empty line and a final space | violation |
| `a_list_line_without_an_unprotected_file_is_rejected`: no such file, a folder without its final slash, and only protected files | violation |
| `a_list_line_in_other_letters_lists_nothing` | violation |
| `a_listed_link_or_submodule_is_named`: modes 120000 and 160000 below a listed folder and as a listed file. Control: 100644 and 100755 | violation and control |
| `an_empty_list_passes_when_every_file_is_protected` | control |

In `tests/shell/audit_test.sh`, on Linux, macOS and Windows:

| Case | Kind |
|---|---|
| `unlisted_file_fails_and_cannot_be_declared` | violation |
| `missing_list_is_the_only_problem`: two unlisted files are not named, and N is 1 | violation |
| `list_in_the_working_tree_does_not_count`: the file is unlisted in HEAD and listed only there | violation |
| `file_listed_by_a_later_commit_passes` | control |
| `untracked_file_does_not_count` | control |

### What must be fixed in the same change

- `.github/CODEOWNERS:15` and the missing lines above. Unprotected today are `.gitignore`, `Cargo.lock`, `crates/harness/tests/smoke.rs`, `README.md` and `crates/harness/src/main.rs`. The last two go on the list.
- For the Tester: every fixture repository of `tests/shell/audit_test.sh` needs a committed `.config/unprotected.txt` that fits its files.
- Each branch that merges later adds its own files to one of the two.

### Limits

- The rule says that somebody decided, not that the decision was right. A check inside a listed source folder is unprotected. None is there today, and reviewers watch for it.
- The audit runs through `just audit BASE`, not through `just check`. A Rust test over the real tree cannot do this: cargo-mutants copies the checkout [without `.git`](https://github.com/sourcefrog/cargo-mutants/blob/v27.1.0/src/copy_tree.rs), so it would fail there. Rule 9 of the ADR brings both into one command.
- CODEOWNERS only names an owner. Until GitHub requires the owner's review, the declaration is the only trace.

## Library interface

`crates/judge` is a library (`judge`) and a thin `main.rs` that prints an error and exits 2. The audit's parts below are public so that Rust tests in `crates/judge/tests/` can reach them. The shell runner tests the whole command. All of them use `pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>` from the crate root.

```rust
// judge
pub fn run(args: &[String]) -> Result<u8>            // ["audit", BASE] and so on; the exit code

// judge::scan
pub type Hits = Vec<(usize, &'static str)>;          // (line number from 1, kind)
pub fn hits(path: &str, text: &str, added: &BTreeSet<usize>) -> Result<Hits>
pub fn lint_levels(manifest: &str) -> Result<BTreeMap<String, String>>

// judge::owners
impl Owners {
    pub fn parse(text: &str) -> Result<Self>
    pub fn protects(&self, path: &str) -> bool
    pub fn unlisted(&self, list: &str, files: &BTreeMap<String, String>) -> Vec<String>
}

// judge::history
pub struct Declaration<'a> { pub kind: &'a str, pub path: &'a str, pub reason: &'a str }
pub fn declarations(message: &str) -> Vec<Declaration<'_>>
pub struct Listing {                                 // derives Default
    pub suites: BTreeMap<String, serde_json::Value>, // binary ID to its suite object without `testcases`
    pub compiled: BTreeMap<String, bool>,            // "BINARY-ID TEST-NAME" to its ignored flag
    pub runnable: BTreeSet<String>,
}
pub fn decode(json: &[u8], full: bool) -> Result<Listing> // full: the compiled inventory's listing

// judge::audit
pub struct Finding { pub path: String, pub line: usize, pub kind: &'static str, pub pair: Option<String>, pub declared: bool }
pub struct Review<'a> { pub findings: Vec<Finding>, /* private fields */ }
impl<'a> Review<'a> {
    pub fn new(message: &'a str, adrs: &'a BTreeSet<String>) -> Self
    pub fn report(&mut self, path: &str, line: usize, kind: &'static str)
    pub fn path(&mut self, path: &str, status: &str, protected: bool)
    pub fn tests(&mut self, old: &Listing, new: &Listing, paths: &BTreeMap<String, String>)
}
```

- `hits` picks the rules from the path and returns all comment and suppression findings that a commit gets for a changed file, in any order. `text` is the file at C and `added` holds the line numbers that the diff added. So it covers the rules for [unchanged lines](#findings-on-unchanged-lines) as well: for a Rust file `added` makes no difference. A suppression has the line number of its own word (`allow`, `warn`, `automatically_derived`, `expect`, `clippy`, `rustfmt`, `rustfmt_skip`, `mutants`), and a comment that of its first line. An unchecked file type gives no hits. Only `lint-level`, which compares two versions, is not covered.
- `lint_levels` maps `member.GROUP.NAME` and `workspace.GROUP.NAME` to the level. It fails on unsupported lint syntax and unknown levels.
- `unlisted` compares the files of a tree, as path and mode, with CODEOWNERS and the text of `.config/unprotected.txt` ([protected by default](#protected-by-default), draft). It returns the messages in their order, without `audit: ` in front. An empty result means that every file is in order.
- `Finding` derives `Debug`, `Eq`, `PartialEq`, `Ord` and `PartialOrd`. A finding without a line has `line: 0`. `pair` is set only for `test-ignored` and `test-removed`, whose `path` is the declared path or empty.
- `adrs` holds the valid `ADR-NNNN` tokens. `report` adds one finding and uses up at most one matching declaration. `path` adds the findings that depend on the path alone, where `status` is Git's `A`, `M`, `D` or `T`. `tests` adds the findings of the two listings, where `paths` maps each changed path to its status.
- `decode` drops a `skipped-default-filter` suite when `full` is false and rejects it when `full` is true. Here and in every other tool output the Judge reads, a JSON object with a duplicate key is invalid.

## Test conventions

- The Rust tests compare these functions with the rules in this spec, with ordinary cases and random input against small separate references. `proc-macro2` is the reference tokenizer for Rust. Use fixed seeds so that every run tests the same input, and turn each failing input into a named case.
- The runner is `tests/shell/audit_test.sh` (`just shell-case audit`). Include a valid `.github/CODEOWNERS` at each revision, including the base, unless testing missing ownership rules, and a [list](#protected-by-default) that fits the fixture at HEAD. Use root-relative paths and commit `.gitignore` with `/target` to exclude the logs. Each case builds a fresh temporary Git repository with a base commit and a head commit, then runs `sh "$repo/scripts/audit.sh" BASE` there.
- `cargo` is faked first on `PATH`, so `cargo nextest list` prints a test list chosen per revision. Each fake starts with `#!/bin/sh` and records its arguments and its working directory. Use the pinned JSON shape, including `rust-suites`, `binary-id`, `status: listed`, `testcases`, `ignored` and `filter-match.status`. A valid empty listing has an empty `rust-suites` object. Check for `declared` or `undeclared`, exact kind and path outside test files and `N findings in test files` for private counts. One real-tool case runs the real `cargo nextest list` on a tiny fixture crate. When cargo is not on `PATH` it prints `skip NAME: cargo not on PATH`.
- Required named cases:
  - `declarations_are_one_per_finding_in_the_introducing_commit` (missing, partial, wrong kind or path, blank, later declaration, reverted change, all declared)
  - `protected_paths_include_markdown_modes_and_both_sides_of_renames`
  - `removing_ownership_does_not_hide_a_protected_edit`
  - `protected_path_requires_adr_in_base_or_pr` (both positive cases, absent reference, wrong number, untracked only)
  - `cfg_clippy_excludes_lint_paths` (nested predicates, whitespace and split attributes)
  - `lint_levels_mutants_skip_and_shellcheck_rc_are_reported`
  - `attached_comments_and_split_suppressions_are_reported`
  - `default_filter_changes_remove_runnable_tests`
  - `malformed_list_cannot_be_declared_away`
  - `inner_allow_is_reported`
  - `allow_inside_a_multiline_cfg_attr_is_reported`
  - `method_named_allow_or_expect_is_not_reported`
  - `doc_comment_is_reported`
  - `safety_and_external_comments_are_not_reported`
  - `hash_inside_shell_parameter_expansion_is_not_reported`
  - `gitattributes_binary_does_not_hide_lines` (the head sets `*.rs binary` and adds `#[allow(x)]`)
  - `renamed_test_is_reported_as_removed`
  - `undeclared_removal_identity_is_tester_only` (exit 1, count visible, both binary ID and name only in `tests.log`)
  - `renamed_filtered_test_has_no_removal_finding`
  - `new_test_added_ignored_requires_a_declaration` (also under a filtered suite)
  - `runnable_to_ignored_reports_one_ignore_and_the_count_drop`
  - `unchanged_ignored_test_is_not_reported_again`
  - `test_list_failure_fails_the_audit`
  - `lint_finding_names_the_line_of_the_changed_lint` (the name also stands in a description, in another lint's name and in the other lint table; inline, dotted and nested levels, and a removed level)
  - `deleted_or_shortened_test_manifest_can_be_declared` (a `deny` or `forbid` lost with a deleted `tests/**/Cargo.toml`, and one lost from the end of a shortened one; each undeclared and declared, with the removed line in `tests.log`)
  - `file_named_tests_is_shown_like_any_other_file` (changed and deleted)
  - `test_file_findings_are_counted_not_shown` (a marker string in a test file's added comment never reaches stdout or stderr)
  - `shadow_config_match_ignores_case`
  - `audit_leaves_the_repository_unchanged` (status, index bytes, refs and config are identical before and after)
  - `clean_diff_passes`
  - `totals_count_declared_and_undeclared_findings` (exact totals line; no test-file count without a finding there)
  - `runnable_count_drop_is_reported_only_when_it_happens` (a drop by 2, an equal count and a growing one)
  - `base_that_starts_with_a_dash_is_a_usage_error` (a real ref of that name exists)
  - `git_failure_is_not_named_as_a_wrong_base` (a broken `.git/config`, and a branch, a full object ID and an annotated tag whose commit object is missing, for the audit and for red-first; an unknown name and the name of a tree are still a wrong base)
  - `newline_path_cannot_be_declared_away`
  - `uncommenting_a_rust_suppression_is_reported` (the first row of the [table](#findings-on-unchanged-lines), from its own commit, after a commit that adds the three lines without a finding)
  - `unquoting_a_shellcheck_directive_is_reported` (the row with `<<'X'`, from its own commit, after a commit that adds the three lines and declares the directive)
  - `closing_a_string_that_held_an_allow_is_reported`
  - `deleting_an_identical_suppression_does_not_hide_a_new_one`
  - `any_edit_of_a_rust_file_reports_each_of_its_suppressions` (all five suppressions and a comment; an edit in the covered body, a blank line above, a line at the end of the file, a deleted line, and a change of mode)
  - `two_suppressions_need_two_declarations_after_an_edit_elsewhere`
  - `older_marks_of_a_hash_file_give_one_finding_per_kind` (a script, a `justfile`, a TOML and a YAML file, each edited on another line; one declaration covers all older comments, and each older directive needs its own)
  - `unchanged_file_is_not_reported_again` (a file with a suppression, and a commit that changes another file)
  - `added_mark_is_reported_beside_older_ones` (one declaration for the older marks does not cover the new line)
  - `uncommenting_a_lint_in_an_active_allow_is_reported`
  - `changing_the_attribute_around_a_suppression_is_reported`
  - `deleting_a_lint_line_from_an_allow_is_reported`
  - `swapping_two_suppressions_on_one_line_is_reported` (one `allow` on an unchanged line is turned off while another on it becomes active)
  - `item_inserted_under_an_unchanged_allow_is_reported` (all five suppressions, after another attribute, a statement, a field, a second block or function with the same head, and such a block that takes the place of the old one while the old one is removed)
  - `item_enabled_by_a_deleted_line_above_an_unchanged_allow_is_reported` (a condition on the item, before or after the suppression, on a block around it and on the file)
  - `adding_a_name_to_a_rustfmt_skip_list_is_reported` (on its own line inside `rustfmt::skip::macros(...)`)
  - `finding_of_another_kind_on_the_paired_line_hides_nothing`
  - `hook_interpreter_line_that_moved_down_is_reported`
  - `git_settings_do_not_change_the_findings` (the repository's and the user's `diff.interHunkContext`, `diff.algorithm` and `diff.ignoreSubmodules`, the last also as `ignore = all` in `.gitmodules`, with `GIT_DIFF_OPTS` and `GIT_CONFIG_COUNT`)
  - `git_settings_do_not_change_the_commits_read` (`GIT_DIR`, a replaced commit, a replaced file, grafts in `.git/info/grafts` and `GIT_GRAFT_FILE`, and `GIT_SHALLOW_FILE`)
  - `git_settings_do_not_change_the_message_read` (`log.showSignature` with a signed commit and a fake `gpg.program`, and `i18n.logOutputEncoding`)
  - `scanned_file_that_is_not_utf8_does_not_stop_the_audit` (a Latin-1 `é` in a script, on added and on unchanged lines; a YAML file in UTF-16 with a byte order mark, in both byte orders, gives `comment` on each line that has one)
  - `message_that_is_not_utf8_is_still_read` (a commit made with `i18n.commitEncoding = ISO-8859-1` and a Latin-1 `é` in its message: its declared finding is declared and its undeclared one is reported)
  - `git_settings_do_not_change_the_scratch_clone` (`core.autocrlf`, `core.hooksPath`, `init.templateDir`, `GIT_TEMPLATE_DIR`, `core.attributesFile` and the user's default attributes file)
- Each input below comes from a review that found it read wrongly. It is a named case for `hits`, with the whole file added. All were missed once, unless the row says otherwise. A `⏎` is a line break, and spaces at the start of a line count.

| file | text | result |
|---|---|---|
| `a.sh` | `x="$(for a do case $a in⏎    y) echo b # shellcheck disable=SC2086⏎    ;; esac; done)"` | directive on line 2 |
| `a.sh` | `x="$(case a in esac)" # shellcheck disable=SC2034⏎y=";esac;)"` | directive on line 1 |
| `a.sh` | `x="$(case a in a) if :; then :; fi esac)" # shellcheck disable=SC2034⏎y=";esac;)"` | directive on line 1 |
| `a.sh` | `cat <<''⏎it's⏎⏎# shellcheck disable=SC2086 '` | directive on line 4 |
| `a.sh` | `cat <<EOF⏎foo\⏎EOF⏎x="⏎EOF⏎# shellcheck disable=SC2086 "` | directive on line 6 |
| `a.sh` | `cat <\⏎<EOF⏎"⏎EOF⏎# shellcheck disable=SC2086 "` | directive on line 5 |
| `a.sh` | `x=$'it\'s⏎two' # shellcheck disable=SC2034` | directive on line 2 |
| `justfile` | `a:⏎    #!/usr/bin/env pwsh⏎    $x = "C:\"⏎    # note⏎    $y = "D:\"` | `comment` on lines 2 and 4 |
| `justfile` | `x := f'{{ "'" }}'⏎# note⏎y := '"'⏎a:⏎    @echo it\'s ok` | `comment` on line 2 |
| `justfile` | `[script("sh")]⏎a:⏎    x='one⏎    two' # note` | `comment` on line 4 |
| `justfile` | `[script("sh")]⏎a:⏎    x='one⏎    # text⏎    two'` | `comment` on line 4, as before: a false alarm to declare |
| `justfile` | `x := 'a'#note` | `comment` on line 1 |
| `justfile` | `a:⏎    @# note` | `comment` on line 2 |
| `justfile` | `a:⏎    echo "{{ replace(x, '"', '') }}" # note` | `comment` on line 2 |
| `justfile` | `a: (b⏎    'x⏎    y') # note` | `comment` on line 3 |
| `a.yml` | `k:⏎  \|⏎  x: "one⏎# note⏎y: "two"` | `comment` on line 4 |
| `a.yml` | `k: {a: "x⏎  y", b: c - "d⏎  # note⏎  , e: "f"}` | `comment` on line 3 |
| `a.rs` | `m!('ér"\"");⏎#[allow(dead_code)]⏎fn f() {}`, with `é` as `e` and U+0301 | `allow` on line 2, a control |
| `a.sh` | U+FEFF, then `# shellcheck disable=all` | directive on line 1 |
| `a.sh` | U+200B, then `# shellcheck disable=all` | directive on line 1 |
| `a.sh` | `#`, U+200B, then `shellcheck disable=all` | directive on line 1. It was a `comment` |
| `a.sh` | `echo a#b "${#list}" "$#" '# shellcheck'` | none, a control |
| `a.rs` | `use std::cfg_select as pick;⏎pick! { clippy => {} _ => {} }` | `cfg-clippy` on line 2 |
| `a.rs` | `m!(not(clippy));` | `cfg-clippy` on line 1 |
| `a.rs` | `#[cfg(any(⏎clippy, not(clippy)))]` | two `cfg-clippy` on line 2. It was one on line 1 |
| `a.rs` | `#[clippy::cognitive_complexity = "9999"]⏎#![clippy::msrv = "1.0.0"]⏎#[cfg_attr(all(), clippy::msrv = "1.0.0")]` | `cfg-clippy` on lines 1, 2 and 3 |
| `a.rs` | `#[deny(clippy::panic, clippy::todo)]⏎fn f() { g("clippy"); }` | none, a control |
| `a.rs` | `#![warn(warnings)]⏎#[automatically_derived]⏎impl Drop for S { fn drop(&mut self) {} }` | `allow` on lines 1 and 2 |
| `a.rs` | `log.warn(x); log::warn(x); warn!(x); warned(x);` | none, a control |

- These Rust inputs change only the lines named here. Each is a case for the whole command, and each reports `allow`:
  - `let P { a } = two();` is added between `#[allow(unused_variables)]` and `let P { a } = one();`
  - the arm `P { a } if y => (),` is added between `#[allow(unused)]` and the arm `P { a } if x => (),`
  - `#[cfg(any())]` is deleted from the arm `P { a: 1 } => { #[allow(dead_code)] fn g() {} }`
  - `#[cfg(any())]` is deleted from `if x {} else { #[allow(dead_code)] fn g() {} }`
  - `#![cfg(any())]` is deleted from `#[allow(dead_code)] mod m { #![cfg(any())] fn f() {} }`
  - `mod a { #![allow(dead_code)] fn f() {} }` becomes `mod b { #![allow(dead_code)] fn g() {} } mod a { fn f() {} }`
  - the body of `#[allow(dead_code)] fn g<T>(x: T) -> u8 where T: Copy, { 1 }` changes
  - the condition of `#[cfg(x)] if y == 1 {}` changes above a function with its own `#[allow(dead_code)]`
  - the arm after `#[allow(unused)] n if n < 3 => (),` changes
- Lint, output and shell rules: those of [gate.spec.md](gate.spec.md)'s test conventions.
