# Spec: the proofs in `tests/proof/`

The proofs show that the Judge's config and hooks really do what the record says, by running them (round 59 Q2: config, YAML, CODEOWNERS and hooks are proven by running them). They are run from the repo root through `just proofs`, whose one-line body is `sh tests/proof/run.sh` (the proof runner, below). A Tester from a model family different from the builder's, assigned independently by the trusted coordinator in a separate isolated workspace, owns the proof files and the runner (round 59 Q7, Tester independence, and Q18, Testers are a different model family, no model pinned); the implementer sees only `just proofs` output.

## Containment: a proof never changes the real repository

- Every proof runs with its working directory inside its own temporary folder, never the repo root, and reads the real repository only through git commands pointed at it (for example `git -C "$repo" ...`, with `$repo` found from the proof's own location).
- A proof run that changes the real repository fails, naming each part that changed. The parts:
  - `status`: `git status --porcelain=v1 -z --untracked-files=all`;
  - `tracked`: the content Git compares against `HEAD` after normalization, including files already modified before the run;
  - `untracked`: the listing from `git ls-files -o --exclude-standard -z` and the content of each file in it, including existing files. Keep an untracked nested checkout's directory entry in the listing. Hash only file entries and leave the nested checkout's contents outside the snapshot;
  - `ignored`: the list of ignored paths, `git ls-files -o -i --exclude-standard --directory -z`, where an ignored folder is one entry (so adding or removing an ignored file such as `.env`, or an ignored folder, is seen);
  - `index`: the raw bytes of the repository's Git index, including cached file metadata. A refresh counts as a change even if the staged tree is identical;
  - `HEAD`: the commit and the branch it names;
  - `refs`: `git for-each-ref`;
  - `config`: `git config --local --list`.
- The runner checks only the ignored-path list. It misses edits to an existing ignored file such as `.env` and writes inside an ignored folder such as `target/`. Git does not see empty directories. For tracked text files, `.gitattributes` normalizes line endings, so a change only between LF and CRLF can go unseen. Git metadata outside the listed parts, such as `.git/info/exclude` and `.git/hooks`, is not checked directly.
- With Git's split index enabled, Git may refresh the shared index file's timestamp. This checkout uses a single index.
- Both the runner and every proof must leave the real repository unchanged, including when a tracked file's timestamp has changed but its contents have not. They may copy Git metadata to temporary storage. They must neither refresh the source index nor write objects to the source repository. Disabling optional locks alone does not prevent a `git diff` refresh.
- A snapshot command that fails is an error, not a change (good-code G3, handle every case): the runner prints `proofs: NAME: cannot snapshot PART` to stderr and the proof counts as failed.
- A Fence the runner needs (for example `GIT_OPTIONAL_LOCKS=0`) carries a comment naming its reason, in the one allowed form `# EXTERNAL: <link> <reason>` (good-code G8, no comments; G9, fences defend themselves).
- Step 14's throwaway branches (round 56 F3, one throwaway branch per failure kind) live only in a temporary repository, never in the real one.

## The proof runner `tests/proof/run.sh`

- It runs the proofs in the order of one list, written once in the runner (good-code G13, one home per fact): `panic_safety`, `hooks`, `containment`. Each runs as `sh tests/proof/NAME.sh`. Its stderr is shown as it comes, its stdout when it ends. Every proof runs, even after an earlier one failed.
- Around each proof it takes a snapshot of the real repository (the parts above) before and after. For each part that differs it prints `proofs: NAME changed the real repository: PART` to stderr, where `PART` is one of `status`, `tracked`, `untracked`, `ignored`, `index`, `HEAD`, `refs`, `config`.
- It exits 0 only if every proof exited 0 and every snapshot succeeded and matched. Otherwise it prints `proofs: failed: NAMES` (including proofs with snapshot errors, in list order, separated by single spaces) to stderr and exits 1. An unknown snapshot part must fail even though the runner's fixed list cannot supply one. Reviewers check that branch by inspection.
- **No empty pass** (draft for rule 1 of [ADR-0032](../../docs/adr/0032-recurring-findings-become-checks.md), design review by another model family pending). The runner keeps each proof's stdout in a temporary file, shows it when the proof ends, and counts its lines that start with `ok `. A proof without one fails with `proofs: NAME shows no passed case. Check that it calls its cases` on stderr and is in the failed list. Success ends with `pass proofs: 3 proofs, N cases`. Cases in `containment.sh`, on all systems: `a_proof_without_a_passed_case_fails`, and the control `the_pass_line_counts_proofs_and_cases`. The harmless planted proofs there need an `ok ` line.

## `containment.sh` (this spec's containment rule)

Required case `a_proof_that_writes_into_the_repo_fails`: in a DISPOSABLE copy of the repository (a temporary clone or copy with its own working tree and `.git`; never the live checkout), the proofs are replaced by small planted ones, one of which changes a tracked file of that copy; running that copy's `tests/proof/run.sh` exits 1 and names the proof and `status`. Controls: with all planted proofs harmless, the copy's runner exits 0; a planted proof that only creates an untracked file, one that moves a ref, and one that changes the copy's local config are each caught, naming `status`, `refs` and `config`. The planted proofs never run the real proofs (no recursion).

Required cases for the content parts, each in the same kind of disposable copy; each expects the copy's runner to exit 1 naming the planted proof and the part given (other parts may also be named only where the case says so):
- `an_edit_to_an_already_dirty_tracked_file_fails`: a tracked file is modified BEFORE the run; the planted proof changes it again; `tracked`.
- `an_append_to_an_existing_untracked_file_fails`: an untracked file exists before the run; the planted proof appends to it; `untracked`.
- `a_new_ignored_file_fails`: the copy ignores `.env`; the planted proof creates `.env`; `ignored`.
- `an_index_only_change_fails`: the planted proof changes only the index (the working tree's files stay as they were); `index` (`status` may also be named).
- `a_proof_that_refreshes_index_stat_data_fails`: change only a tracked file's timestamp before the run. A planted proof runs `git diff` with automatic index refresh enabled on that disposable source. Verify that the bytes changed without changing the staged contents. The runner must exit 1 and name that proof and `index` alone. Pair this with the harmless control below.
- `a_head_only_change_fails`: the planted proof points `HEAD` (`git symbolic-ref`) at another branch on the same commit; `HEAD`.
- `a_write_relative_to_the_cwd_stays_out_of_the_repo`: the planted proof writes a file relative to its working directory; the run passes and the copy's repository is unchanged (the working directory is the proof's temporary folder).
- Named-limit controls: a write inside an ignored folder and a new empty directory do NOT fail the run.

These cases use disposable copies with harmless planted proofs:
- `harmless_proofs_pass_with_an_untracked_nested_checkout`: create an untracked nested Git checkout and confirm Git lists its directory. Require exit 0 with no snapshot error.
- `snapshots_leave_index_bytes_unchanged`: change only the modification time of a tracked file so the index's cached stat data is stale. Compare the copy's index byte for byte before and after the runner, without refreshing it. The runner must exit 0 and leave the bytes unchanged.
- `a_snapshot_error_fails_the_run`: make a snapshot fail (for example by corrupting the copy's index). The runner must exit 1, name the affected proof and part in the snapshot error on stderr, and include that proof in the failed list. Two failed snapshots never count as a match.

`hooks_reports_an_early_failure` exercises the hooks proof in isolation in a disposable clone. Bring the hooks proof up to date through Git using the same patch procedure as the other containment fixtures. Read source from the real checkout only through Git and leave that checkout unchanged. Force an unexpected command failure under `set -e` before normal completion. Repeat with cleanup also failing. Require non-zero exits and exactly one final `hooks: N failed` line each time, with a positive count that increases by one on cleanup failure. Do not invoke the whole suite recursively.

## `panic_safety.sh` (round 58 Q13, panic safety)

In temporary fixtures that use the repo's own lint and profile settings (the workspace `Cargo.toml` lints and profiles, and `clippy.toml`), it shows:

- `clippy::indexing_slicing` is denied in non-test code: vector indexing, slicing and `HashMap[key]` each fail clippy;
- the same expressions are allowed in test code (`allow-indexing-slicing-in-tests`);
- `overflow-checks = true` makes an integer overflow panic in a dev build and in a release build;
- a clean control passes.

## `hooks.sh` (round 58 Q4b, no lefthook)

- Print the summary exactly once, including when `set -e` terminates a step. Count an unexpected abort and a failed cleanup separately, preserve earlier failures, always attempt cleanup and exit non-zero on any failure. A successful run ends with `hooks: 0 failed`.
- `core.hooksPath` is `.githooks` (setup sets it).
- In a fresh repository built from the project's files:
  - commit-msg rejects a message without a line starting with `Why: ` followed by a reason, and one whose `Why: ` is followed only by whitespace; it also rejects `Why: control`, `Why: availability`, and declaration-only messages, including a declaration with a test pair and explanation but no separate commit reason. Accept a real reason with or without a trailing CR, alone or alongside a declaration. Reviewers judge substance beyond the hook's syntax check;
  - pre-commit runs `sh scripts/preflight-env.sh` and then `just lint` (no tests, so a red-first commit passes);
  - pre-push runs `sh scripts/preflight-env.sh` and then `just check`.

It needs the network (cargo-deny fetches its advisory database), so it runs without the dead-proxy variables.

### Step 14 local bad-commit proof

Round 55 #4 (the bad-commit proof) and round 56 F3 (one throwaway branch per failure kind) require three separate branches from the same clean baseline in the temporary repository. Use the project's real hooks and gate. Each commit attempt has a valid `Why:` reason. The missing-reason case is covered above. Only a local bare repository under the proof's temporary folder may receive a push. Show that the clean baseline can be committed and pushed there.

- `pre_commit_rejects_unwrap`: a formatted Rust change using `unwrap()` passes fmt. The commit fails at clippy with the unwrap diagnostic and the branch tip stays unchanged.
- `pre_commit_rejects_bad_formatting`: a formatting-only Rust change fails the commit at fmt. The branch tip stays unchanged.
- `pre_push_rejects_failing_smoke_test`: a change that makes the harness fail its smoke assertion passes fmt and clippy and the commit succeeds. A real push to the local bare repository fails at nextest. Show that the smoke assertion failed and the destination ref did not advance.

Check the exit status and the specific failing check in each rejection. A setup, transport or unrelated lint failure cannot satisfy these cases. Discard the branches with their temporary repositories.

## File lists are read raw

Wherever a proof lists the project's files (to copy them into a temporary repository or fixture), it reads the list raw, with `git ls-files -z` (or `git diff --name-only -z` and the like), exactly as the gate does: each NUL-terminated path is used exactly as stored, so a tracked or staged name with non-ASCII characters (`scripts/café.sh`), a space, a tab, a double quote or a backslash is copied unchanged. Git's default quoting (`"scripts/caf\303\251.sh"`) must never reach a path. Paths contain no newline.

A proof never changes the real repository (see "Containment" above). All its work happens in temporary directories.

Required case, in each proof that lists files: `copies_a_tracked_file_with_a_non_ascii_name`. On a temporary repository whose tracked (or staged) files include `scripts/café.sh`, the proof's file-listing step reproduces that file exactly, and the proof's other cases are not affected. The case never stages anything in the real repository and never runs a proof from inside itself.

## Conventions

- Output: one line per case, `ok NAME`, `FAIL NAME: <what differed>` or `skip NAME: <reason>` (a skip first proves the platform can't produce the setup), then the summary line `panic safety: N failed`, `hooks: N failed` or `containment: N failed`; exit 0 only if nothing failed. The runner adds only the lines named in its section.
- Shell rules: those of `tests/shell/pins.spec.md`'s test conventions (`set -eu`, `LC_ALL=C`, `printf` not `echo`, no `local`, no `eval`, `mktemp -d` + `trap` cleanup, no masked statuses, no comments except the runner's Fence comments under "Containment"). Generated fakes start with `#!/bin/sh` (see `tests/shell/setup.spec.md`).
- Lint (round 59 Q10): before handing over, the Tester runs the gate's test-file commands on the proof files and the runner and fixes every finding: `shellcheck --norc -s sh -P SCRIPTDIR -o check-set-e-suppressed,check-extra-masked-returns,deprecate-which -f gcc FILE` and `shfmt -ln posix -i 0 -d FILE`.
