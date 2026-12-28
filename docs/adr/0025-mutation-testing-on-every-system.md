# 25. Mutation testing judges each operating system on its own

Date: 2026-12-22
Status: Accepted (owner decision, 2026-12-22). Not built yet. ADR-0035 (proposed) says which part is built first
Extends: ADR-0028 The Harness is the safety net
Replaces: D9 of round 60 and the mutation part of ADR-0002, which chose Linux only

## Context

Mutation testing runs on Linux only. A planted bug in Windows or macOS code is either not judged or wrongly counted against Linux. In a sample on Windows, the tests missed 12 of 37 planted bugs in the Judge and 13 of 36 in Windows-only code. A user has one computer with one system, so each system must find its own weak tests.

## Decision

1. **Each system judges itself.** On Linux, Windows and macOS, that system's tests must catch every planted bug in every file that this system compiles. One command on one computer gives the full verdict for that computer.
2. **The compiler says which files a system builds.** The check reads the compiler's own list of source files. It guesses nothing from names or `cfg` text.
3. **A file belongs to a system as a whole.** An operating-system `cfg` may stand only on a `mod` or `use` line. The check fails on any other place.
4. **Code that this system does not build is named, never passed silently:** "not judged on Linux: FILE".
5. **No exclusions.** A reason in the triage file names the systems it holds for and covers no other.
6. **A timeout counts as caught and is listed, except on terminate and kill paths.** There only a failed assertion counts. A planted bug that stops a kill from working often makes the run hang, and a hang does not show that any test checks the kill.
7. **Hand-made planted bugs cover what the tool does not change,** for example removing the process group setup or the Job's kill-on-close setting. They run on every run on their own system, and each must make a test fail.
8. **A package without tests fails,** as before.

## Files for one system

- **They hold only the small operating-system calls, and no policy decision.** A decision stays in shared code, where every system tests it.
- **Whole functions are never copied into each system's file.** Three copies of one rule drift apart.
- **There is no size limit for them.** The macOS adapter and its warden cannot be thin.
- The 500-line limit on `harness-os` stays. It is about `unsafe` code, not about operating systems.

## Considered options

- **Accept a planted bug that at least one system catches.** Rejected by the owner: a user of another system would have no protection.
- **A size limit for each system's files.** Dropped by the owner, for the reason above.
- **Count every timeout as caught.** Rejected for terminate and kill paths.

## Consequences

- 429 lines behind an inline `cfg` must be untangled first: 339 in functions and statements for one system, and 90 that are only switched off on macOS.
- The check needs a stated list of terminate and kill paths. A missing path would bring the weaker rule back unseen, so the spec must say how the list is kept complete.
- Judge changes take longer on Windows and macOS, because the Judge's suites must run there too.
