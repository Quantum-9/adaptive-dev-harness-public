# 33. Count marks without reading what is around them

Date: 2026-12-23
Status: Proposed
Extends: ADR-0002 The second supervised Judge session
Amends: ADR-0021 Close the open Judge bugs before stage0

## Context

The audit must show every suppression and comment that a commit brings in. It read Rust, shell, `justfile`, TOML and YAML with readers written by hand. Six reviews found about 28 holes, and three of the last slices made a check weaker than before.

Two questions caused almost all of them:

- **Is this `#` inside quoted text?** The answer needs all of the shell grammar, and `justfile` and YAML each have their own. Every review found another form that was read wrongly.
- **What does this `allow` cover, and did that change?** Brackets alone do not show where a Rust item ends.

A false alarm costs one declared line. A missed mark gets a bad change past the Judge.

## Decision

The audit no longer asks either question. The exact rules stand in the [audit spec](../../tests/shell/audit.spec.md#findings-on-unchanged-lines).

- **Rust:** keep the tokenizer, drop the reach of an attribute. A commit that changes a Rust file reports every suppression and comment that the file then holds, each on its own.
- **Shell files and hooks:** a `#` counts where a shell word can begin, quoted or not. A shell starts a comment only at the start of a token. So whatever the quotes, here-documents and `case` patterns around it mean, the character before a comment is a line break, a blank, an operator character or a backquote.
- **`justfile`, TOML, YAML and the other `#` files:** every `#` counts.
- **Older marks in a `#` file:** when a commit changes the file, all comments on unchanged lines give one finding together, and each ShellCheck directive gives its own. In these files a mark is only text, and test scripts hold many.
- **Added on 2026-12-25, after a Reviewer got past three rules.** ShellCheck skips a byte order mark and U+200B beside a `#`, so a `#` in a shell file now counts unless a visible ASCII character that is no operator stands directly before it. A macro can rename Clippy's condition, and `#[clippy::msrv = "1.0.0"]` loosens lints, so every `clippy` counts that is no lint name in a list. The pinned tools also obey `#![warn(warnings)]` and `#[automatically_derived]`, so both count as `allow`. No file here holds one of these marks outside a text.

`cover.rs`, `hash.rs` and `shell.rs` go away, and so does the comparison with the parent's text in `scan.rs`. A trial version made `crates/judge/src` shrink from 2,901 to about 2,100 lines.

Red-first gets the same treatment where it reads nextest's output: it looks only at lines that name the selected test or hold an event, and ignores the rest ([Results](../../tests/shell/red-first.spec.md#results)).

## Evidence

Measured on 2026-12-23 at `dc9087b`, over the 17 commits after the snapshot on `main`. The snapshot itself has no parent, so the audit never reads it. Its files are counted as if all their lines were new.

| Files | False alarms in the 17 commits | In all files of the snapshot |
|---|---|---|
| Rust | 0 | 0 |
| shell and hooks | 26, in 2 commits: 22 on added lines, 4 for older marks | 36, of which the old reader reports 5 |
| `justfile` | 0 | 0 |
| TOML | 0 | 0 |
| YAML | 0 | 0 |
| other `#` files | 0 | 0 |

All of them are in test scripts, none in a shipped script. The old readers reported nothing in the 17 commits.

- **Nothing on a line is lost.** On 20 million runs with random text, the trial version of `hits` reported every line and kind that the old one reports, at least as often, for each file type.
- **The Rust tokenizer holds.** On 1,803 source files of the locked dependencies it finds the same 826 `allow` and `expect` words as `proc-macro2`.
- **The shell rule holds against a real parser.** `shfmt` parsed 940 random scripts and found 394 comments. The rule counts them all.
- **All shell, `justfile` and YAML inputs of the reviews** are reported.

## Considered options

- **Repair the readers.** Rejected: each repair so far left or made a hole that the next review found.
- **The text rule for Rust too.** Rejected: any `//` or `allow`, quoted or not, gives 66 false alarms on added lines in the 17 commits, and over 700 marks on unchanged lines. Real suppressions would drown among test inputs. Rust's tokens are few and fixed, `proc-macro2` checks our tokenizer in the tests, and the reviews found no token read wrongly.
- **`proc-macro2` in the audit.** Rejected for now. It brings itself and `unicode-ident`. It drops ordinary comments, so ours would need a second reader, and it does not know where an item ends. ADR-0032, which merges separately, asks for another look at it if the scanner shows a new hole. This was that look: the holes were not in the tokenizer.
- **`syn` for the end of an item.** Rejected: it brings four packages, and it cannot look into a macro call.
- **`shfmt --to-json` for shell,** which is already pinned. Rejected: it refuses two of the reviewed inputs that `dash` and `bash` accept. The audit would also depend on one more program.
- **A YAML reader.** Rejected: the text rule gives no false alarm there.
- **One finding for the older suppressions of a Rust file.** Rejected: a suppression that just became active would hide behind an old declaration.
- **Refuse files with a NUL byte.** Not needed. Shells drop each NUL, so the audit does too in `#` files.

## Consequences

- The audit of a pull request runs the Judge of its head over every commit. So before slice 7 lands, `f9becc4` and `89e840e` are reworded to declare their 26 findings. Each commit of slices 1 to 7 also declares what the final rules report. A declaration that matches nothing yet does no harm.
- **One loss, for the owner to accept.** When a commit makes a quoted comment on an unchanged line of a `#` file active, and an older comment stands above it, the finding names the older line. The commit still fails without a declaration. To report each one would cost about 40 declared lines for every edit of `tests/shell/audit_test.sh`.
- A commit that edits a Rust file with N suppressions declares N lines, even if it does not touch them. No file has one today. This also covers an inner `#![allow]` that moves to another module.
- A quoted ` # ` in a shell file, and any `#` in the other files, has to be declared or written differently.
- Red-first now accepts two kinds of output that it refused: text on stdout that is no event, and a line on stderr that looks like a status but does not end with the selected pair. Such a line can be `SETUP FAIL`, but then nextest exits 105, which is refused as before. The JUnit report cannot replace the status lines, because it shows a test that timed out under `on-timeout = "pass"` as passed.
- Tests that expect no finding for quoted text in `#` files, or for an unchanged suppression in a changed Rust file, change with the spec.
- Still for reviewers: macro expansion, such as a macro that takes `clippy::x` apart and builds a condition from it, a condition or suppression on a `mod name;` or a crate root in another file, a shell alias for `#`, a hook in another language, and file types outside the closed list.

## Slices

Each has one purpose and at most 400 changed production lines. A blind Tester's red commit comes first. The sizes come from the trial version.

| # | Purpose | Lines | Deletes |
|---|---|---|---|
| 1 | Withdrawn on 2026-12-24. The controller branch already accepts `PACKAGE::bin/TARGET`, and no other slash | 0 | |
| 2 | Ignore what a setup script prints | about 25 | the list of `SETUP` words |
| 3 | Name a missing base object as a Git failure | about 10 | |
| 4 | One name per meaning in `identity.rs`, no change in behaviour, with the missing control tests | about 10 | a condition that is always true |
| 5 | Report every mark of a changed Rust file, and older marks of `#` files | about 355 | `cover.rs`, the comparison with the parent |
| 6 | Ask for an ASCII letter or digit in a `SAFETY:` reason | 2 | |
| 7 | Count every `#` in `justfile`, TOML, YAML and the other files | about 290 | their readers in `hash.rs` |
| 8 | Count `#` at the start of a shell word | about 390 | `shell.rs`, the rest of `hash.rs` |
| 9 | See `clippy` in `cfg_select!` | about 10 | |
| 10 | The rules added on 2026-12-25 | about 10 | the reader of `cfg` and `cfg_select!` groups |

Slice 7 also uses the new rule for lines that the shell reader is unsure of, so that slice 8 stays below the limit.
