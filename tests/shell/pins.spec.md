# Spec: `scripts/pins.sh`, the pin-line reader and validator

`scripts/pins.sh` is a POSIX `sh` library. `scripts/setup.sh` sources it (`. scripts/pins.sh`), loads the pin file once, then asks it for each tool's version and sha256. It must run identically under `dash`, `bash` in POSIX mode (Git Bash on Windows) and macOS `/bin/sh`.

## The pin file

One pin per line:

```
<tool> <version> <triple> <sha256>
```

Example of a valid file:

```
just 1.59.0 x86_64-unknown-linux-gnu 0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef
just 1.59.0 x86_64-pc-windows-msvc fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210
shfmt 3.15.0 aarch64-apple-darwin aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa
```

Each line is read with `IFS=' ' read -r tool version triple sha256 rest`. Consequences, all part of the contract:

- Fields are separated by spaces only. Leading and trailing spaces, and runs of several spaces between fields, are tolerated (that is how `read` splits on a space `IFS`).
- A tab is NOT a separator: it stays inside a field, so a tab-separated line fails a later check.
- Backslashes are literal (`-r`).
- `rest` must be empty: a line with 5 or more fields is rejected.
- A carriage return at the end of a line (a CRLF file) stays in the last field, so that line is rejected by the sha256 check.
- A last line with no final newline is read like any other line.

### Rules for each line, checked in this order

The first rule a line breaks is the one reported.

1. **Field count:** exactly 4 fields. Fewer than 4 (this includes a blank line or a line of only spaces) or more than 4 is rejected. There are no comment lines: `# note` is 2 fields, and `# a b c` passes the count and then fails rule 2.
2. **Tool:** one of exactly `rustup`, `just`, `cargo-nextest`, `cargo-deny`, `shellcheck`, `shfmt`, `actionlint`, `cargo-mutants`, `kani`, `tlc`, `temurin-jre` (case-sensitive). Anything else is unknown, including `lefthook` (no longer used).
3. **Triple:** one of exactly `x86_64-unknown-linux-gnu`, `x86_64-pc-windows-msvc`, `aarch64-apple-darwin` (case-sensitive).
4. **Version:** three dot-separated runs of ASCII digits, `MAJOR.MINOR.PATCH`, each run at least one digit (`1.59.0`, `0.9.152`, `10.0.0`). No `v` prefix, no suffix (`1.59.0-rc1`, `1.59`, `1.59.0.1`, `1..0`, `1.59.x` are rejected). Leading zeros are allowed (`01.2.3` passes). Only `temurin-jre` differs, because [Temurin](https://adoptium.net/support/) names a release by its build: three or four runs, then `+` and one more run (`21.0.13+9`, `21.0.13.1+2`). Every run holds only digits there too (`21.0.13.bad+2` is rejected).
5. **sha256:** exactly 64 characters, each one of `0-9` or `a-f` (lowercase only; uppercase hex is rejected).
6. **Unique pair:** no earlier line has the same `tool` and `triple`. The same tool on different triples, or different tools on the same triple, is fine. Duplicates are rejected even when the two lines are identical.

The whole file is validated before any lookup can succeed. A file with any bad line yields no pins at all.

An empty file (zero lines) is valid and holds no pins; every lookup on it then fails with "no pin".

## Functions

Sourcing `scripts/pins.sh`:

- prints nothing;
- reads no file and starts no process (a test observes part of this: sourcing works with no external command on PATH; the rest, such as reading no file and builtins only, is checked by the reviewer);
- runs `set -eu` and sets and exports `LC_ALL=C`;
- defines the three public functions below, plus any helpers; every function it defines has a name starting with `pins_` (checked by the reviewer);
- every variable it sets or that its functions set, other than `LC_ALL`, has a name starting with `pins_`. (POSIX `sh` has no `local`.)

### `pins_load FILE`

Reads and validates `FILE`. `FILE` is always a path to a file: a file literally named `-` (in the current directory) is read as that file, never as standard input, and a name starting with `-` is never taken as an option. On success: returns 0, prints nothing to stdout or stderr, and later lookups answer from `FILE`'s content as it was at load time (changing or deleting the file afterwards changes nothing).

A caller's open file descriptors are unchanged by `pins_load`: if the caller has, say, fd 3 open on a file and has read its first line, then after a successful `pins_load` it can still read that file's next line from fd 3.

Loading a second file replaces the earlier pins completely: after `pins_load A` then a successful `pins_load B`, lookups answer only from `B`, and a pair that was only in `A` is `no pin`.

On failure it prints exactly ONE line to stderr and exits the shell with status 1 (it does not return; the caller's script stops). Nothing is printed to stdout, and no other stderr output appears (in particular, not the shell's own redirection error). The messages, where `FILE` is the argument exactly as given and `N` is the 1-based line number:

| Problem | stderr line |
| --- | --- |
| `FILE` missing, a directory, or not readable (including a file that exists but cannot be opened, e.g. no read permission or locked by another process) | `pins: cannot read FILE` |
| rule 1 | `pins: FILE:N: expected 4 fields` |
| rule 2 | `pins: FILE:N: unknown tool 'TOOL'` |
| rule 3 | `pins: FILE:N: unknown triple 'TRIPLE'` |
| rule 4 | `pins: FILE:N: bad version 'VERSION'` |
| rule 5 | `pins: FILE:N: bad sha256` |
| rule 6 | `pins: FILE:N: duplicate pin for TOOL TRIPLE` |

`TOOL`, `TRIPLE`, `VERSION` are the field values as read. When several lines are bad, only the first bad line (smallest `N`) is reported.

`pins_load` with no argument is a failure: `pins: cannot read ` followed by nothing is acceptable, but it must print one stderr line starting with `pins: ` and exit 1.

### `pins_version TOOL TRIPLE` and `pins_sha256 TOOL TRIPLE`

Print the pinned version (or sha256) for that pair, followed by one newline, to stdout, and return 0. Nothing on stderr.

On failure they print exactly ONE line to stderr, nothing to stdout, and exit the shell with status 1:

| Problem | stderr line |
| --- | --- |
| called before a successful `pins_load` | `pins: not loaded` |
| no pin for that pair (including an unknown tool or triple, an argument containing a space, or a wrong argument count) | `pins: no pin for TOOL TRIPLE` |

An argument containing a space never matches a pin, even when its words would: `pins_version just "x86_64-unknown-linux-gnu 1.59.0"` fails with `pins: no pin for just x86_64-unknown-linux-gnu 1.59.0`.

For a wrong argument count, any single stderr line starting with `pins: ` plus exit status 1 is acceptable.

Because failures exit, a caller written as `v=$(pins_version just x86_64-unknown-linux-gnu)` under `set -e` stops when the lookup fails.

## Out of scope for `pins.sh`

Mapping the current machine to a triple, downloading, hashing, and checking that every tool selected for a platform has a pin for its triple all belong to `setup.sh`. `pins.sh` only reads, validates and answers lookups.

## Test conventions

- Tests live in `tests/shell/`. The runner is `tests/shell/pins_test.sh`, run as `sh tests/shell/pins_test.sh` from the repo root. It finds `scripts/pins.sh` relative to its own location (`tests/shell/../../scripts/pins.sh`).
- It must also pass when run with `dash tests/shell/pins_test.sh`.
- Each case runs in its own child shell, started as `sh` (`sh -c '. "$1"; ...' ...` or equivalent), because `pins.sh`'s failures exit the shell. There is no setting to pick another child shell: CI's `sh` already covers dash (Linux) and bash 3.2 (macOS).
- The file has no `#!` first line and no comments; it is always run as `sh tests/shell/pins_test.sh`.
- Fixture pin files are created by the test in a private temp dir (`mktemp -d`, removed by `trap ... EXIT`), written with `printf`, so CR, tab, missing final newline and so on are exact.
- Output: one line per case, `ok NAME` or `FAIL NAME: <what differed>`, then a summary line; exit status 0 only if every case passed.
- A case whose setup the platform cannot produce (e.g. an unreadable file when permissions are not enforced) first proves that, then prints `skip NAME: <reason>`. Skips are counted in the summary line and do not fail the run; they are never reported as `ok`.
- Names say what is checked, e.g. `load_rejects_a_line_with_five_fields`.
- Required named case: `load_reads_a_file_named_dash_not_stdin`: the current directory holds a valid pin file named `-`, and standard input carries a different valid pin file; lookups answer from the file named `-`. (A second case with `-` holding a bad line shows the error names `-:1`, and stdin is not read.)
- Lint: before handing over, the Tester runs the gate's ShellCheck and shfmt commands for test files (see `tests/shell/gate.spec.md`) on the test runner and fixes every finding (round 59 Q10). The gate lints test files too and fails on any finding.
- The test script follows the same shell rules as `pins.sh`: `set -eu`, `LC_ALL=C`, `printf` not `echo`, no `local`, no `eval`, `${VAR:-}` for optional variables, and never hide a command's failure inside a pipeline or `$(...)` whose status matters.
