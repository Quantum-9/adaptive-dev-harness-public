# Spec: `scripts/audit.sh`, the diff audit

`scripts/audit.sh` is a POSIX `sh` script. It reports what a PR changes that a reviewer must see: suppressions, removed or skipped tests, comments outside [G8](../../docs/good-code.md#g8-no-comments), shadow configs and protected paths ([ADR-0002](../../docs/adr/0002-second-supervised-judge-session.md), item 1). It is run from the repo root:

```
sh scripts/audit.sh BASE
```

`BASE` is the PR base SHA in CI. Use the actual PR head as `HEAD`. Run on Linux, Windows and macOS. The owner makes these jobs required after this PR merges (round 60 D1). Git supplies history and file content. Cargo builds and lists tests in disposable clones. Leave the source checkout's tracked files, index, refs and config untouched.

## The diff it reads

Walk the linear history from `M = git merge-base BASE HEAD` in `git rev-list --reverse M..HEAD` order. Compare each commit C with its parent P, even if another commit undoes the change. Reject ambiguous history. Use the same pairs for red-first.

- Read raw `git diff-tree -r -z --no-renames --ignore-submodules=none --name-status P C`. A rename is a deletion plus an addition. A submodule with another commit is a changed path, whatever `.gitmodules` says. Treat paths as literal data, including spaces. Reject newline paths: the audit exits 2 and no declaration can cover it.
- Read `git diff-tree -r -p -U0 --no-renames --ignore-submodules=none --no-ext-diff --no-textconv --text --no-color --inter-hunk-context=0 --diff-algorithm=myers --indent-heuristic P C -- PATH` per literal path. Even a binary attribute cannot hide lines. Number additions at C and removals at P. Use complete blobs for context across hunks.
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

Each finding has a kind. A file is a **test file** when a directory component of its path is `tests` and it is not a `*.spec.md` file. Treat test identities with no verified path as Tester-only too. The builder sees counts (round 59 Q10, below).

### Suppressions

| kind | where | matches | example that is reported | example that is not |
|---|---|---|---|---|
| `allow` | `*.rs` | the word `allow` directly followed by optional spaces and `(`, not preceded by a letter, digit, `_`, `.` or `:` | `#[allow(clippy::unwrap_used)]`, `#![allow(dead_code)]`, `#[cfg_attr(test, allow(clippy::panic))]`, a line `    allow(clippy::panic, reason = "x")` inside a multi-line `cfg_attr` | `perms.allow(x)`, `Policy::allow(x)`, `allowed(x)` |
| `expect` | `*.rs` | the same rule for the word `expect` | `#[expect(clippy::too_many_lines, reason = "x")]`, `#![expect(unused)]`, `#[cfg_attr(test, expect(dead_code))]` | `value.expect("msg")`, `Option::expect(v, "m")` |
| `rustfmt-skip` | `*.rs` | `rustfmt::skip` or `rustfmt_skip` anywhere | `#[rustfmt::skip]`, `#![rustfmt::skip]`, `#[rustfmt::skip::macros(vec)]` | `skip_whitespace()` |
| `mutants-skip` | `*.rs` | `mutants::skip` anywhere | `#[mutants::skip]`, `#[cfg_attr(test, mutants::skip)]` | |
| `cfg-clippy` | `*.rs` | the word `clippy` inside balanced `cfg` or `cfg_attr` parentheses unless the next token is `::` | `#[cfg(not(clippy))]`, `#[cfg_attr(clippy, allow(x))]` (also `allow`) | `#[cfg(test)]`, `#[cfg_attr(test, allow(clippy::x))]` (only `allow`) |
| `lint-level` | any `Cargo.toml` | a new `allow` level or a lost `deny` or `forbid` in member or workspace lint tables, including inline `level` entries | added `unwrap_used = "allow"`, added `pedantic = { level = "allow", priority = -1 }`, removed `todo = "deny"` | added `todo = "deny"`, removed `x = "allow"` |
| `shellcheck-directive` | shell files | a comment whose text starts with `shellcheck` after optional spaces | `# shellcheck disable=SC2086`, `  #shellcheck source=pins.sh` | `printf '%s\n' "# shellcheck"` (not a comment, see below) |
| `shellcheck-rc` | any path | a changed path whose last component is `.shellcheckrc` or `shellcheckrc` | added `tests/.shellcheckrc` | |

Report what a commit adds or changes, unless the row says otherwise. [Findings on unchanged lines](#findings-on-unchanged-lines) says when a suppression counts. Scan complete Rust attributes (inner and outer), including nested `cfg_attr`. Treat whitespace, line breaks and intervening comments as token separators. Match split names and punctuation such as `allow` followed on the next line by `(x)`, or `clippy :: x`. Report each suppression that counts once, at its first token. One attribute can yield several kinds. Count newly ignored tests through the listing below.

In a member's `[lints]` table only the key `workspace` may be a boolean. Cargo itself rejects `workspace = false` and a table under that key, so the audit need not. Support Cargo lint levels as quoted strings, inline tables and dotted or nested `level` keys. Compare old and new levels by lint, including deletions. Reject unsupported lint syntax explicitly. Reviewers check macro expansion, generated code and other indirect changes outside these source forms.

### Findings on unchanged lines

A change elsewhere in the file can make an unchanged line active, for example by deleting the `/*` above it. It can also change a suppression without touching the line it starts on. The **paired line** of an unchanged line of C is the line of P that Git's diff pairs with it: [the diff](#the-diff-it-reads) leaves both unchanged. It is never found by equal text or by counting, because deleting an identical suppression elsewhere would then hide a new one.

**A Rust suppression** (`allow`, `expect`, `rustfmt-skip`, `mutants-skip`, `cfg-clippy`) counts when

- one of its own lines is added. They run from its own word to its closing parenthesis or to `skip`, as [`hits`](#library-interface) defines them; or
- its first line is unchanged and the paired line did not hold the same suppression. The same suppression has the same kind, starts in the same column and stands in the same attribute. Two attributes are the same when all their tokens are equal, from the `#` to its closing bracket, ignoring whitespace and comments. Where one attribute stands inside another, compare the outermost. Outside an attribute compare the suppression's own tokens.

So any change to an attribute reports every suppression in it again, also a change that only narrows one. This compares the suppression, not the code that it covers.

**A comment**, including a ShellCheck directive, counts when the line it starts on is added, or when that line is unchanged and the paired line held no finding of that kind.

- The finding has the line number at C, like any other.
- A line that only moved because lines above it changed gives nothing new, with one exception. `#!/bin/sh` is exempt on line 1 of a hook only. On any other line it is an ordinary comment, and it is reported even when it only moved there.
- A re-indented line is an added line, so a suppression on it is reported again. That errs on the safe side.

| P | C | result |
|---|---|---|
| `/* EXTERNAL: https://example.com/x`, `#![allow(clippy::unwrap_used, reason = "x")]`, `*/` | only the middle line is left | `allow` on line 1 |
| `: <<'X'`, `# shellcheck disable=SC2086`, `X` | only the middle line is left | `shellcheck-directive` on line 1 |
| an `#[allow(x)]` that is active, and an equal line inside a block comment further down | the first is deleted, the second uncommented | `allow` on the second |
| `#![allow(`, `dead_code,`, `/* EXTERNAL: https://example.com/x`, `clippy::unwrap_used,`, `*/`, `)]` | the third and fifth lines are deleted | `allow` on line 1 |
| `#[cfg_attr(`, `any(),`, `allow(dead_code)`, `)]` | `any()` becomes `all()` | `allow` on line 3 |
| `#[allow(x)]` on line 1 | a blank line is added above it | none |
| `#![allow(`, `dead_code,`, `/* EXTERNAL: https://example.com/x */`, `)]` | the third line is deleted | none |

### Comments outside G8

The audit checks these file types, a closed list:
- Rust (`*.rs`): recognise `//` or `/*` even when attached to a token, as in `x();//note` or `x/*note*/`. `///` and `//!` doc comments count as comments.
- `#` files: shell (`*.sh` and every file under `.githooks/`), TOML (`*.toml`), YAML (`*.yml`, `*.yaml`), `justfile`, `.gitattributes`, `.gitignore` and `*.txt` under `.config/`. [CODEOWNERS](#codeowners-patterns) allows no comments, so it is not scanned for them. Recognise `#` at line start or after whitespace, also after shell control operators (`true;#note`) and attached to TOML values (`x=1#note`). Exclude shell argument text such as `a#b`, `${#list}`, `$#` and quoted `"# shellcheck"`.

Allowed, never reported:
- in `*.rs`, a comment whose text starts with `SAFETY: ` followed by non-blank text;
- in any checked type, a comment whose text starts with `EXTERNAL: https://` (good-code G8; the proofs spec's `# EXTERNAL: <link> <reason>` form);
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

These are textual rules. Quoted text holds no findings, and scanning continues right after it ends. In `#` files, quoted text over several lines does not meet this yet. That is a defect, listed in [Open Judge bugs](../../docs/grill/judge-bootstrap.md#open-judge-bugs).

- **Rust.** A string literal runs to its closing quote, on any number of lines: plain, byte and C strings with backslash escapes, and raw strings (`r"…"`, `r#"…"#` and more `#`, also after `b` or `c`), where a backslash is an ordinary character. A character or byte literal such as `'"'`, `'\"'`, `'\''` or `b'"'` is one token. A lifetime such as `'a` is not a quote. So `/*`, `//`, `#[allow(x)]` or a quote inside a literal never starts or hides anything, and an attribute after the literal is reported even on the same line. A suppression whose arguments hold a literal, as in `cfg_attr(all(), doc = r"\", allow(dead_code))`, is still found. Block comments nest, as in Rust: each `/*` inside a comment needs its own `*/`. The comment runs to the `*/` that closes its first `/*`, or to the end of the file, and is one comment on the line it starts on. Quotes inside it mean nothing. So `/* a /* b */ " */` followed by `#![allow(x)]` is one comment and one `allow`.
- **Shell, hooks and `justfile`.** A single or double quote opens quoted text anywhere on the line. A backslash escapes the next character except inside single quotes. In shell files and hooks, `<<` or `<<-` outside quotes and comments, and not after an escaping backslash, starts a here-document when only its marker follows on that line, plain or quoted, and a later line holds that marker. A marker is made of ASCII letters, digits and `_`. Its body lines are not scanned. So `echo "<<ZZ"` hides nothing. Body lines after any other form, such as `cat <<ZZ >file`, or in a `justfile`, are scanned as usual and can only add a finding to declare.
- **TOML.** A quote opens a string, and a backslash escapes only inside double quotes.
- **YAML and the other `#` files.** A quote opens quoted text only at the start of a value: first on the line, or after `:`, `-`, `[`, `{` or `,` and optional spaces. In YAML a doubled `''` inside single quotes is a quote character. So `name: Owner's build # note` has a comment, and `name: "a # b"` and `name: 'it''s # b'` have none.

Reviewers check here-document bodies and other file types. Declare any false positive for review.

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
- Exit 2 for usage (expect one verified base commit, no log on bad arguments; an empty BASE or one that starts with `-` is a usage error, even when a ref has that name), Git, parser, clone or listing errors. Name the failing operation and revision, e.g. `audit: test-list-failed REV` with the log path. Such failures cannot be declared away (G3).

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

- `hits` picks the rules from the path and returns the comment and suppression findings of one file version, in any order. `added` holds the line numbers the diff added. A suppression runs from its own word (`allow`, `expect`, `cfg`, `cfg_attr`, `rustfmt`, `mutants`) to its closing parenthesis, or to `skip`. It counts when any of those lines is added, and has its first line's number. The `#[` before it and the rest of the attribute do not belong to it. A comment counts when the line it starts on is added. An unchecked file type gives no hits. It does not cover the two rules that compare two versions: `lint-level` and [findings on unchanged lines](#findings-on-unchanged-lines).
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
  - `deleted_or_shortened_test_manifest_can_be_declared` (a `deny` or `forbid` lost with a deleted `tests/**/Cargo.toml`, and one lost from the end of a shortened one; each undeclared and declared, with the removed line in `tests.log`)
  - `test_file_findings_are_counted_not_shown` (a marker string in a test file's added comment never reaches stdout or stderr)
  - `shadow_config_match_ignores_case`
  - `audit_leaves_the_repository_unchanged` (status, index bytes, refs and config are identical before and after)
  - `clean_diff_passes`
  - `totals_count_declared_and_undeclared_findings` (exact totals line; no test-file count without a finding there)
  - `runnable_count_drop_is_reported_only_when_it_happens` (a drop by 2, an equal count and a growing one)
  - `base_that_starts_with_a_dash_is_a_usage_error` (a real ref of that name exists)
  - `newline_path_cannot_be_declared_away`
  - `uncommenting_a_rust_suppression_is_reported` (the first row of the [table](#findings-on-unchanged-lines), from its own commit, after a commit that adds the three lines without a finding)
  - `unquoting_a_shellcheck_directive_is_reported` (the second row, in the same two steps)
  - `closing_a_string_that_held_an_allow_is_reported`
  - `deleting_an_identical_suppression_does_not_hide_a_new_one`
  - `moved_lines_are_not_reported_again` (one suppression and one comment in each checked file type that can hold them)
  - `suppression_already_active_at_the_parent_is_not_reported_again`
  - `uncommenting_a_lint_in_an_active_allow_is_reported`
  - `changing_the_attribute_around_a_suppression_is_reported`
  - `deleting_a_lint_line_from_an_allow_is_reported`
  - `swapping_two_suppressions_on_one_line_is_reported` (one `allow` on an unchanged line is turned off while another on it becomes active)
  - `adding_a_name_to_a_rustfmt_skip_list_is_reported` (on its own line inside `rustfmt::skip::macros(...)`)
  - `deleting_a_comment_inside_an_allow_is_not_reported`
  - `finding_of_another_kind_on_the_paired_line_hides_nothing`
  - `hook_interpreter_line_that_moved_down_is_reported`
  - `git_settings_do_not_change_the_findings` (the repository's and the user's `diff.interHunkContext`, `diff.algorithm` and `diff.ignoreSubmodules`, the last also as `ignore = all` in `.gitmodules`, with `GIT_DIFF_OPTS` and `GIT_CONFIG_COUNT`)
  - `git_settings_do_not_change_the_commits_read` (`GIT_DIR`, a replaced commit, a replaced file, grafts in `.git/info/grafts` and `GIT_GRAFT_FILE`, and `GIT_SHALLOW_FILE`)
  - `git_settings_do_not_change_the_message_read` (`log.showSignature` with a signed commit and a fake `gpg.program`, and `i18n.logOutputEncoding`)
  - `message_that_is_not_utf8_is_still_read` (a commit made with `i18n.commitEncoding = ISO-8859-1` and a Latin-1 `é` in its message: its declared finding is declared and its undeclared one is reported)
  - `git_settings_do_not_change_the_scratch_clone` (`core.autocrlf`, `core.hooksPath`, `init.templateDir`, `GIT_TEMPLATE_DIR`, `core.attributesFile` and the user's default attributes file)
- Lint, output and shell rules: those of [gate.spec.md](gate.spec.md)'s test conventions.
