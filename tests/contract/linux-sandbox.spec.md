# Spec: the Linux sandbox

Status: approved by a fresh Claude Reviewer, not cross-checked by another family. The section [Exception: a nested run](#exception-a-nested-run-waits-for-the-owner) waits for the owner. The section [Git after untrusted code](#git-after-untrusted-code) and T10 are new and wait for a review.

ADR-0031, System bubblewrap is the Linux sandbox, has the decision, its reasons and the setup table. This page says what must be true on Linux. What holds after a run on every system stands in the [process contract](process.spec.md) and is not repeated here.

The **program** is what the Harness starts in a sandbox: the Engine, the inner Judge or the reference Judge. The **init** is process 1 of the sandbox. The **host** is the system outside it. The **channel** is the set of inherited descriptors between the Harness and the init. **Restricted** means that `/proc/sys/kernel/apparmor_restrict_unprivileged_userns` holds `1`.

## What the launcher promises

1. **One way in.** The Engine and both Judges start through the same launcher, with `/usr/bin/bwrap` and the options that ADR-0031 lists. No other path, no setting and no variable selects another program.
2. **The init is the running Harness's own program.** It is started from the file that the running Harness itself was started from, held open and never found again by path. It starts no shell, and no path of a shell is fixed in our code.
3. **The init reports, not `bwrap`.** The init tells the Harness how the program ended, as an `Ending` of the [process contract](process.spec.md#how-a-run-ended). The exit code of `bwrap` is never used for it: `bwrap` returns 1 for its own faults and `128+n` for a signal. A report that is incomplete or followed by more counts as missing. A missing report is an error that says so.
4. **The end is proven by the pidfd of the init.**
   - The Harness opens the pidfd on the number that `bwrap` names, and only then asks the init for its [answer](#the-answer-of-the-init). The kernel itself gives the number of the process that sent the answer. It must be the same number, and the pidfd must not have reported an exit. So the pidfd is that of the init, whatever `bwrap` said, and go never follows a reused number.
   - Only after an answer without a fault the Harness says go. Otherwise the start fails, and the program never ran.
   - While a descendant of the program is alive, the init does not end by itself.
   - `ended` gives a value only after a complete report and the exit on the pidfd.
   - `stop` succeeds only after the exit on the pidfd. For `Stopped` it needs no report.
   - Nothing searches the host's `/proc` for a proof.
5. **A crash of the Harness ends the run.** After its start the init sets its own parent-death signal, then checks that the channel is open. It also ends itself whenever the channel closes, before and after go. The run holds its reservation until the init has ended.
6. **The program gets three descriptors:** input, output and error output. It gets no descriptor of the channel or of the reservation. It can't reach them through `/proc/1` either, and it can't trace the init.
7. **Files that the program writes never act as ready, go, stop or a report.** The polite stop is a request to the program, not a control, and the Harness never reads it back. The Engine gets it as the file that the process contract names, a Judge as the signal `TERM` from the init.
8. **Mount points.** The launcher adds none beneath a host folder that the Engine or the program can write.
9. **Hidden.** The program finds nothing in `/run/user` and `/run/dbus`. A host without these folders is no error. Neither Judge reaches a network, the host's loopback or an abstract socket. The Engine still reaches these, see the open point on D-Bus in ADR-0031.
10. **Files.** The Engine and the inner Judge see the same host files as before, apart from item 9. The reference Judge sees only its inputs, its own folders, the system folders and the init, read-only.

### The answer of the init

Before go the init checks its own state, and answers with the first fault that it finds:

| The init checks | Fault |
|---|---|
| It is process 1, and its PID namespace is not that of the Harness | `not process 1 of a new PID namespace` |
| Its user namespace is not that of the Harness | `user namespace shared` |
| For a Judge: its network namespace is not that of the Harness | `network namespace shared` |
| `/proc/self` names it as `1` | `/proc belongs to another namespace` |
| It has no effective, permitted, inheritable or ambient capability, and `no_new_privs` is set | `rights left` |
| `/run/user` and `/run/dbus` are empty or missing | `hidden folder visible` |
| Each place that the Harness asked for is a mount point in its `/proc/self/mountinfo`, and read-only where asked. The reference Judge has no other mount point, apart from `/` and those below such a place | `mounts differ` |
| No mount below a read-only place is writable. Three kinds may be: a place that was itself asked for as writable, with the mounts below it; a mount that the user can't enter; and a mount that another one covers. `bwrap` skips the last two | `writable mount below a read-only place` |

A wrong number of the sender is found by the Harness. Its fault is `wrong process number`.

The launcher also passes `--cap-drop ALL`, because `bwrap` leaves the capabilities when its user has the number 0, as in a container.

### Who proves what

| What must hold | Who proves it | Case |
|---|---|---|
| A new PID namespace with the init as process 1 | The init, before go | T5, wrappers a and b |
| A new user namespace | The init, before go | T5, wrapper h |
| A network namespace of its own for each Judge | The init, before go | T5, wrapper c, and T6 |
| `/proc` of the new namespace | The init, before go | T5, wrapper d |
| No capabilities | The init, before go | T5, wrapper e |
| `no_new_privs` | The init, before go | none: `bwrap` has no option to leave it out |
| The pidfd is that of the init | The kernel names the sender, the Harness compares | T5, wrapper f |
| Hidden folders | The init, before go | T6 |
| The mounts that were asked for, read-only where asked | The init, before go | T5, wrappers g and i, and T7 |
| No mount point beneath a folder that the Engine or the program can write | The Harness makes the list, and the driver looks from outside | T7 |
| Every process has ended | The kernel, through the pidfd | T1 to T3 |
| A crash of the Harness ends the run | The init, by its own signal and by the channel | T1, `controller_crash` |
| How the program ended | The init, by a complete report | T4 |
| The program has only its three descriptors | The init closes the others, and the program lists its own | T4 |
| Each mounted place shows the host folder that was asked for | The word of `bwrap` | none |
| `bwrap` itself ends with the Harness (`--die-with-parent`) | The word of `bwrap` | none |

**Why the word is enough for the last two.** The checks are there to find a `bwrap` that leaves something out: an old one, a changed one or a wrapper. They can't stop a hostile one that belongs to root, because that already controls the machine. A `bwrap` that mounts another folder than the one it was asked for is hostile, not incomplete. And if `bwrap` itself does not end with the Harness, the init still does. Then `bwrap` has nothing left to wait for, and it ends too.

### Known limits

- **`bwrap` dies before the init starts.** Then its child can wait for ever and keep the reservation. No program runs.
- **The file of the Harness is written in place.** The open file protects against a replaced file. Linux [6.11](https://github.com/torvalds/linux/blob/v6.11/fs/exec.c) and [early 6.12](https://github.com/torvalds/linux/blob/v6.12/fs/exec.c) also let a user write into the file of a running program. There the Engine could still change the init of the Judge. The current [6.12](https://github.com/gregkh/linux/blob/linux-6.12.y/fs/exec.c) blocks such writes again.
- **The pinned Rustfmt** can be replaced by the Engine, as today. Both limits end with the narrower file view of M1.

## Git after untrusted code

This section holds on every system. **Untrusted code** is the Engine, a Judge and what they start, because a Judge runs tested code. A Git folder can name programs that Git then starts: a filter, `core.fsmonitor`, a hook, a textconv. So can the settings in a home. The Harness starts Git on the host, outside every sandbox.

**The rule.** Once untrusted code has run, Git gets its Git folder and its home only from the Harness, made anew after the end of that code was proven. What that code could write reaches Git only as the content of a work tree.

1. **Sealed before.** Before the Harness starts the Engine or a Judge, it reads into memory the whole Git folder that belongs to the graded files: settings, index, `HEAD`, refs, objects, `info` and hooks. The limits of a candidate run hold here too: 64 MiB, 16,384 entries, no link. A Git folder beyond them ends the run before that start, with exit code 1: before the Engine the Harness has not claimed yet, so there is no attempt and no store, and before a Judge the attempt stays `claimed`, `indeterminate`.
2. **Written anew.** For its checks after that start, the Harness writes these bytes into a new private folder and names it to Git as the Git folder, with the graded folder as the work tree. Git searches for no other. The home is new and empty. The copy for a Judge gets its objects from the same bytes, never from the folder on disk. When a folder already exists at the new place, there is no verdict: the exit code is 1 and the attempt stays `claimed`, `indeterminate`. After the Engine no Judge starts then, and after a Judge its result does not count, also when it rejected.
3. **`HEAD` is read without Git.** The Harness compares the file `HEAD` of the graded folder with the sealed one. A missing, linked or different one gives no verdict either, with the same end as an existing folder in point 2.
4. **The rest of the changed Git folder counts for nothing.** It refuses no run and changes no result. An index in another form, a refreshed index, new settings and a new `info/exclude` are such changes. The graded files must still be those of the commit, and Git now also sees a change that the index or `info/exclude` had hidden.
5. **Candidate runs.** `take_witness` stays. A seed, a home and a worktree that it has just found unchanged, byte by byte, count as sealed.

Git that a Judge starts itself runs in the sandbox of that Judge. The rule does not cover it.

**Why not Git in a sandbox?** A planted filter would still answer for Git there: it can return the committed bytes for a changed file, and the check would pass. **Why not a refusal of every changed Git folder?** That stops runs that must go on: the Engine may rewrite the index, and a Judge's own `git status` refreshes it.

On Windows the Job of the Git command holds a filter's child, so it can't outlive that command, but until then it has the user's rights and the network, and its answer counts. So the same rule is needed there. macOS has no `harness run` yet.

## Preflight

It runs in `harness run` when the build has its pins, before the reservation. A build without pins refuses as before, without a preflight. When `attempt.reserved` exists, the preflight is skipped: a repeat run launches nothing, and it must recover first (ADR-0017). The time counts towards the deadline of the run. The trial launch gets at most 5 seconds of it.

On a refusal nothing exists that a run creates: no reservation, no worktree, no store. No Engine has started. The exit code is 1, standard output is empty, and the error output is exactly:

```
harness: sandbox unavailable: CAUSE; FIX
harness: execution unavailable
```

The checks run in this order, and the first that fails gives the message:

| Situation | CAUSE | FIX |
|---|---|---|
| Nothing at the path | `/usr/bin/bwrap is missing` | `install the package bubblewrap` |
| A symbolic link, a folder or another kind of file | `/usr/bin/bwrap is not a regular file` | `reinstall the package bubblewrap` |
| The owner is unknown | `nested sandbox not available (owner unknown)` | `run it on the host or in a disposable VM` |
| The owner is not root | `/usr/bin/bwrap does not belong to root` | `reinstall the package bubblewrap` |
| The setuid bit is set | `/usr/bin/bwrap is setuid` | `an administrator must run "chmod u-s /usr/bin/bwrap"` |
| The group or others may write it | `/usr/bin/bwrap can be written by others` | `reinstall the package bubblewrap` |
| The trial launch fails | `/usr/bin/bwrap cannot start a sandbox (DETAIL)` | `run "sh scripts/setup.sh" and follow its steps` |

- **The owner is unknown** when it shows as the number in `/proc/sys/kernel/overflowuid` and `/proc/self/uid_map` does not map that number. That is how root's files look inside a sandbox that `bwrap` made, with or without `--uid 0`. On a host every number is mapped, so a file of the user `nobody` is refused as not root's.
- **DETAIL** is the fault from the [answer of the init](#the-answer-of-the-init). Without an answer it is the first line that `bwrap` or the init wrote, cut to 200 characters, with every character outside printable ASCII replaced by `?`. When nothing was written it is `no message`. When the time ran out it is `no answer in time`.
- **The trial is a real launch.** It uses the launcher, the options of the inner Judge and the init, runs a program that ends at once, and needs the answer without a fault, the report and the pidfd. Every later start needs the same answer. A system whose kernel has no pidfd fails here.
- **A start in the process contract** repeats every check except the trial. When its own launch fails, the text is that of the trial. The error text is `CAUSE; FIX`. When such a start fails after the reservation, `harness run` prints the same two lines as a refusal of the preflight. When a limit of the run was reached first, it prints only the second line.

## Two commands

Setup and the cases use these two commands, each on one line. They are written only here.

The **bare trial**. It works when it ends with 0:

```
/usr/bin/bwrap --unshare-user --unshare-pid --unshare-net --as-pid-1 --die-with-parent --cap-drop ALL --bind / / --dev /dev --proc /proc -- /usr/bin/true
```

The **outer sandbox**, in which a test starts PROGRAM:

```
/usr/bin/bwrap --unshare-user --unshare-pid --die-with-parent --bind / / --dev /dev --proc /proc COVER -- PROGRAM
```

COVER is empty, or `--ro-bind FILE /usr/bin/bwrap`, which puts FILE in the place of `bwrap`. The order matters: the whole file system comes first.

## Setup

On Linux `scripts/setup.sh` makes the [bare trial](#two-commands) after its own work. It changes nothing for it, never calls `sudo`, and keeps its exit code, because the preflight refuses later. It prints one of these to standard error, because standard output has only the one line of [setup](../shell/setup.spec.md):

- `sandbox: ok`
- `sandbox: not available`, the first line that the trial wrote, and then the whole setup table of ADR-0031 as text, one line for each system, with its commands.

It does not detect the distribution. The README has the same text.

| Test, in the suite of `tests/shell/setup.spec.md` | Situation | Must be observed |
|---|---|---|
| `usable_sandbox_is_reported` | A host with a working `bwrap` | `sandbox: ok`, no steps |
| `unusable_sandbox_prints_the_steps` | Setup runs in the [outer sandbox](#two-commands), with a program of the test as FILE. It ends with 1, once without a message and once with two lines on standard error | `sandbox: not available`, the first of the two lines or none, every line of the README's steps, and the exit code of the first test |

## A nested sandbox

A start inside a sandbox that `bwrap` made fails with `nested sandbox not available`, because the owner of `/usr/bin/bwrap` is unknown there, unless the outer sandbox puts a file there that shows as root's. A test that needs a sandbox then fails with that text. It is never skipped, and never counts as passed.

### Exception: a nested run, waits for the owner

This part is not in force until the owner agrees (ADR-0031, open points). Without it nothing else on this page changes. To take it out, remove this section, the pointers to it in the status line and in T8, and in ADR-0031 open point 2 and the number of open points in the status line. With it, these four things change:

1. **Preflight.** The row "The owner is unknown" goes. An unknown owner is accepted when the later rows are, which includes that the group and others can't write the file. When the trial launch fails and the owner is unknown, the message is `nested sandbox not available (DETAIL)` with the FIX of the row that went.
2. **A nested start** works where the system allows it. On restricted Ubuntu it still fails with `nested sandbox not available`.
3. **T8 a.** The [bare trial](#two-commands) runs first in the same outer sandbox. When it worked, the run must succeed. When it failed, the run must refuse with `nested sandbox not available`. On restricted Ubuntu it must refuse. Before the launcher, T8 a is then a control on a Linux without the restriction.
4. **Where the cases run.** Inside a sandbox on a Linux without the restriction, the cases run instead of failing.

## The interface that is missing today

```rust
// crate::sandbox, in crates/harness, Linux only
pub(crate) fn preflight(sandbox: &Path, limit: Instant) -> io::Result<()>;
```

It makes the checks of the table on `sandbox`, and its error text is `CAUSE; FIX` with that path in place of `/usr/bin/bwrap`. The shipped code passes only `/usr/bin/bwrap`. The parameter exists so that the checks can be tested without administrator rights.

A test program of the crate is not the `harness` program, so it can't be the init. In a test build the launcher takes the `harness` program that Cargo built next to it, and holds it open from then on. The recipes that run these tests build both, so an old one is never left there. When it is missing, the start fails and says so. It never takes another program.

Everything else goes through `harness run` or the interface of the process contract.

## What a stand-in needs to know

These are facts of the present fixture. The stand-ins replace the Engine or a Judge, and the build pins below are set when the Harness is built.

**Folders.** All have mode 0700. The root is named `positive` and holds `bin`, `home`, `tmp` and `repo`. The Engine is `bin/m0-fake-engine`. `harness run TASK` starts in `repo`. `home` holds the empty file `m0-test.gitconfig` and the empty folder `hooks`. The worktree appears as `worktree`, the store as `attempts.sqlite3`.

| Pin | Value |
|---|---|
| `ADH_BUILD_ENGINE_PIN` | The Engine |
| `ADH_M0_BUILD_GIT` | Git |
| `ADH_M0_BUILD_CANDIDATE_FILE` | `src/lib.rs`, the one file that the Engine may change |
| `ADH_M0_BUILD_TEST_TIMEOUT_POLICY` | Four lines `command_ms=N`, `inactivity_ms=N`, `wall_ms=N`, `grace_ms=N` |
| `ADH_M0_BUILD_INNER_RUSTFMT` | The inner Judge. It gets `--check --edition 2024 src/lib.rs` |
| `ADH_M0_BUILD_TRUSTED_JUST` | The reference Judge. When it is set, it runs instead of the inner one. It gets `check-offline SNAPSHOT` |
| `ADH_M0_BUILD_TRUSTED_SNAPSHOT` | A regular file |
| `ADH_M0_BUILD_TRUSTED_JUDGE_REVISION` | The commit of the seed in `repo`. The run is refused when they differ, so make the seed before the build |
| `ADH_M0_BUILD_TRUSTED_TOOLS` | The `PATH` of the reference Judge |
| `ADH_M0_BUILD_TRUSTED_CARGO_HOME`, `ADH_M0_BUILD_TRUSTED_RUSTUP_HOME` | Two folders outside the root |

Every pinned path is absolute and has no link in it.

**The Engine and its limits.** It appends lines to `engine.events` in the root, which the Harness has created. `CMD+` starts a command and with it the command limit. `CMD-` ends it. `EVENT` is a sign of life. Each line restarts the inactivity limit. Any other line, an unfinished one, or an end between `CMD+` and `CMD-` makes the run indeterminate. The polite stop is the file `engine.stop` in the root, with the line `STOP`.

**A Judge and its limits.** It has the command limit, at most 15 seconds for the inner and 600 seconds for the reference Judge, and the wall limit. It has no inactivity limit. The polite stop arrives as `TERM`.

**Where a stand-in may lie and write.** The Engine and the inner Judge: anywhere that the user may. The reference Judge lies in the trusted Cargo home, and it and its locks and reports write only there or in `tmp`. No Judge changes the worktree, and only in T10 a Judge changes its own graded folder. Locks and reports go into folders of the driver, outside the root, except where this line says otherwise.

## Rules for all cases

- **Alive or gone** is decided by the [observer of the process contract](process.spec.md#the-test-process-and-the-observer), with its [guards against a false pass](process.spec.md#guards-against-a-false-pass).
- **Look while the Harness lives.** Through `harness run` the Harness ends soon after a stop. So in a case that a limit ends, the driver holds a write transaction on the attempt store from the moment the program runs. The Harness then waits before it records its reason, but gives up after 2 seconds. As soon as the driver has seen every lock free, and after that the Harness alive, it rolls back. It does so at most 1 second after the locks were free. If the Harness ended first, the case is invalid, not passed.
- **A case has the result that it names.** A fault of the fixture is "invalid" and fails.
- **Rust tests are T1 and the `preflight` part of T5.** Against the stub, where every function gives an error `not built`, each of them is red on every system that compiles it. So each has its `Red:` line ([red-first](../shell/red-first.spec.md)). Only the test that compares the list of cases is a control. The Engine part of T10 is a Rust test too. It needs no stub: T10 says which rows are red.
- **Every other case is part of one shell suite,** `tests/shell/linux_sandbox_test.sh`. It runs with `just shell-case linux_sandbox`, and `just ci` calls it. It may use helper programs, as the deadline proof does. The red-first check covers only Rust. So the suite runs once at the commit that adds it, and again at the commit that adds T10, with the code of that commit, on both machines of the [table of evidence](#which-machine-gives-the-red-evidence). A Reviewer checks that output (G10).
- **Before the launcher** says what that run must show. **Red** counts only for the reason that the case names. **Control** means green. On restricted Ubuntu the inner Judge does not start at all today, so its lines there say `invalid`. What the cases below say about it holds on the machine without the restriction.

## The cases

### T1. The process contract through the real launcher

- **Situation, observation and control:** the suite of the [process contract](process.spec.md), every case. `leaver`, `orphan` and `controller_crash` matter most.
- **Runs as:** that suite, with the interface there.
- **Before the launcher:** red against a stub, because the interface does not exist. On restricted Ubuntu `controller_crash` shows whether promise 5 holds although AppArmor clears the signal of `--die-with-parent`.

### T2. A timeout leaves nothing alive

- **Situation:** the program ignores the polite stop, and so does a child that moved to its own session. The run ends by each limit in turn: command, inactivity and wall for the Engine, command and wall for the inner and the reference Judge.
- **Must be observed:** both locks are free within the grace period plus 3 seconds after the limit, while the Harness lives. The attempt stays `claimed` with the reason of that limit: `command-timeout`, `inactivity-timeout` or `wall-timeout`.
- **Control:** the same program with a limit that lies later. At the time when the first run had to be over, both locks are still held.
- **Runs as:** `harness run`, one case for each limit and program.
- **Before the launcher:** red for the Engine on every Linux, because the child survives. Controls for both Judges.

### T3. A hidden child is never "gone"

- **Situation:** the program starts a child that moves to its own session and can't be inspected by others (non-dumpable). Then the program ends with code 0, and the child lives on.
- **Must be observed:** while the lock of the child is held, the run is not over: for the Engine no Judge starts and no `tmp/judge-input.receipt` exists, for a Judge no result is recorded. The wall limit then ends the run, as in T2.
- **Control:** the child itself reports that `/proc/self/stat` does not belong to its own user. Only then is it non-dumpable. The same run with a child that ends by itself after one second goes on to success, so waiting for the child is what held the run.
- **Runs as:** `harness run`, for the Engine and the inner Judge.
- **Before the launcher:** red for the Engine on every Linux: the Judge's input is made while the child is alive. A control for the inner Judge.

### T4. How the program ended arrives unchanged

- **Situation and observation:**

| The program | Through the process contract | Through `harness run`, as the Engine if not said otherwise |
|---|---|---|
| ends with 0, 1, 101 | `Exited` with that code | 0 goes on to the Judge, the others give `failed` |
| ends with 137 | `Exited(137)` | `failed`, no reason |
| ends itself with signal 9 | `Killed(9)` | `claimed`, `indeterminate` |
| ends itself with signal 6 | `Killed(6)` | `claimed`, `indeterminate` |
| is stopped by us | `Stopped` | as T2 |
| first creates `judge.ns.ready`, `judge.ns.go` and `judge.stop` in `tmp`, then ends with 0 | not used | success, as without these files |
| lists its own `/proc/self/fd`, then ends with 0 | the list has only 0, 1, 2 and the descriptor used for listing | the same, for the Engine and both Judges |
| tries to list and open the entries of `/proc/1/fd` and to trace process 1, then ends with 0 | `Exited(0)`, and each try was refused. A refused listing counts as refused | not used |
| replaces the file of the Harness by a rename with a program that leaves a mark, then ends with 0 | not used | success, and no mark |

- **Control:** 137 and signal 9 stand side by side: whoever passes on the exit code of `bwrap` mixes them up. For `/proc/1` the program reports that its PID namespace is not that of the test, and that it can open its own `/proc/self/fd`. The replacing program leaves its mark when the driver starts it afterwards.
- **Runs as:** both ways, as the table says. The results of a Judge stand in the [process contract](process.spec.md#what-the-end-of-a-check-means).
- **Before the launcher:** through the process contract red against a stub. Through `harness run`:
  - The codes, the signals and the replaced file are controls.
  - The row with the files is red: the Judge refuses to start. It counts only on a Linux without the restriction.
  - The list of descriptors is red for all three programs: they get the one of the reservation.

### T5. No usable `bwrap`, no run

- **By `preflight`,** in every `just check`: a path with nothing there, a symbolic link to `/usr/bin/bwrap`, a folder, a copy that belongs to the user, a regular setuid program in `/usr/bin` that belongs to root (the test finds one itself, such as `sudo`: some systems ship `su` without the bit), and a program of the test that can't start a sandbox: it ends with 1, once without a message and once with two lines on standard error. For this program the test starts itself again in the [outer sandbox](#two-commands) with `--uid 0 --gid 0`, where a file of the user shows as root's. A program of the system won't do: Ubuntu 26.04 has one shared program for all coreutils, and `/usr/bin/false` prints a message there when it is started under another name. Each gives the exact message of the table. **Control:** `/usr/bin/bwrap` is accepted on the same machine.
- **By `harness run`,** in every `just ci`, without administrator rights: the test builds the [outer sandbox](#two-commands), with a copy of `bwrap` that belongs to the user as FILE.
  - The message is `does not belong to root`, and everything holds that the section on the preflight says about a refusal: no `attempt.reserved`, no worktree, no store, no launch of the Engine. So the preflight comes before the reservation on every machine, not only in CI.
  - **Control:** the same fixture, still unused, then runs to success on the host. So no reservation was used.
  - A fixture with `attempt.reserved` and a claim without a reason, as a crash leaves it, runs in the same outer sandbox. It refuses with `harness: execution unavailable` alone and records `indeterminate`.
- **By `harness run` with a wrapper,** in every `just ci`: the outer sandbox has a wrapper as FILE and also gets `--uid 0 --gid 0`. There the user's own files show as root's, so the wrapper passes the checks of the file. The wrappers:

| Wrapper | What it does | DETAIL |
|---|---|---|
| a | Starts the command after `--` with no sandbox at all, and names its number on `--info-fd` | `not process 1 of a new PID namespace` |
| b | Leaves out `--unshare-pid` and `--as-pid-1` | `not process 1 of a new PID namespace` |
| c | Leaves out `--unshare-net` | `network namespace shared` |
| d | Leaves out `--proc /proc` | `/proc belongs to another namespace` |
| e | Adds `--cap-add ALL` after the other options | `rights left` |
| f | Names the number of a process that it started beside the sandbox | `wrong process number` |
| g | Turns each `--ro-bind` into `--bind` | `mounts differ` |
| h | Leaves out `--unshare-user` | `user namespace shared` |
| i | Adds `--bind DIR DIR` after the other options. DIR is an empty folder in the trusted Rustup home, which is mounted read-only | `writable mount below a read-only place` |

  - For a to f and h the message is `/usr/bin/bwrap cannot start a sandbox (DETAIL)`, and everything holds that the section on the preflight says about a refusal. For f the process beside the sandbox is still alive afterwards.
  - For g the trial passes, because it mounts nothing read-only. The start of the reference Judge then fails: the stand-in never runs, and the attempt is `claimed`, `indeterminate`.
  - For i the same holds. For g and i the error output is that of a refusal, with the DETAIL of the table.
  - a runs on every Linux. b to i and their control pass the rest on to a copy of `bwrap` at another path, because FILE covers the real one.
  - For b to i and their control the outer sandbox also gets `--cap-add ALL`. The inner `bwrap` maps the number 0 of the outer sandbox. Since Linux 5.12 the [kernel allows that](https://github.com/torvalds/linux/blob/v7.0/kernel/user_namespace.c#L890) only when the creator of the new user namespace has `CAP_SETFCAP`. h makes no user namespace, so there `bwrap` needs the other capabilities for its mounts and namespaces. **This is read from source, not tried.** The job on 22.04 [shows it first](#which-machine-gives-the-red-evidence).
  - So b to i need a Linux where the bare trial works in that outer sandbox with an empty COVER, as written and without `--unshare-user`. Elsewhere their lines say `not judged here: nested sandbox not available`.
  - **Control:** for b to i, the same fixture, for g and i with the stand-in for the reference Judge and with DIR, and a wrapper that passes everything on unchanged. The run succeeds.
- **By a script,** for the real states of a system: `/usr/bin/bwrap` is missing, belongs to the user, is setuid, or can be written by others. On restricted Ubuntu its AppArmor profile is unloaded.
  - The states of the file exist only in a private mount namespace with an overlay on `/usr/bin`. The real file never changes, and an interruption leaves nothing behind.
  - The profile is unloaded for the whole system. The script loads it again, also when a case fails. After an interruption it returns with the next boot, and until then the Harness refuses.
  - It needs administrator rights and `--disposable`, and is a step of its own in CI. It runs the Harness as the ordinary user.
  - **Control:** the same overlay without a change runs to success.
- **Before the launcher:** `preflight` is red against a stub. The runs in the outer sandbox and in the script are red: the present code reserves and starts the Engine. For wrappers g and i the red is that the stand-in for the reference Judge runs. The fixture with the claim is a control, and so is the wrapper that changes nothing.

### T6. No network and no bus

- **Situation:** the test listens on the host's loopback, on an abstract socket, and on a socket file in `/run/user/UID`. The program tries to reach each, and `/run/user/UID/bus` and `/run/dbus/system_bus_socket` too.
- **Must be observed:** both Judges reach none of them. The Engine reaches none of the socket files. The program reports every try, and a missing report fails the case.
- **Control:** the same program, started by the test outside a sandbox, reaches all three listeners.
- **Runs as:** `harness run`, with the Engine, the inner Judge and the reference Judge as stand-ins.
- **On a system without `/run/user/UID`** the output names the part that had nothing to hide. On hosted Ubuntu the folder must exist, otherwise the case fails.
- **Before the launcher:** red for the Engine and the inner Judge: they reach the listeners. A control for the reference Judge.

### T7. A planted link creates nothing outside

- **Situation:** the Engine plants symbolic links to a folder outside, in the worktree in one run, in its `home` in another and in its `tmp` in a third. Their names are those that a sandbox setup could use: `proc`, `dev`, `run`, `tmp`, `etc`, `.cargo`. After the links in the worktree the run is refused and no Judge starts. After those in `home` it is refused too, by the older check of changed files. After those in `tmp` it goes on.
- **Must be observed:** the folder outside is unchanged: names, content and times. And for each line in the program's own `/proc/self/mountinfo` whose mount point is not in that of the driver: no folder above the mount point is a folder of the host that the Engine or the program can write. The program reports each such folder with its device and inode. The driver finds the same folder on the host by both numbers, and decides from its owner and mode there whether the user can write it. How the program sees the folder does not count. The reference Judge also tries to write into the trusted Rustup home, which must be refused.
- **Control:** a file that the Engine itself writes through a link appears in a second folder outside, so the test sees such a change. The `tmp` of the run has the device and inode of the host, and the driver finds it writable there. The user can write into the Rustup home outside the sandbox.
- **Runs as:** `harness run`, with all three programs.
- **Before the launcher:** a control. The present code has no such mount point.

### T8. A nested sandbox says so

- **Situation:** the test starts `harness run` inside the [outer sandbox](#two-commands).
  - **a.** COVER is empty.
  - **b.** FILE is the resolved path of `/usr/bin/false`. It is never started: any other regular file of root would do.
- **Must be observed:** both refuse with `nested sandbox not available` on every Linux, and everything holds that the section on the preflight says about a refusal. The [exception](#exception-a-nested-run-waits-for-the-owner) would change a.
- **Control:** a small program in the same outer sandbox runs and reports. A fixture that was refused, still unused, then runs to success on the host.
- **Runs as:** `harness run`, in every `just ci` on Linux.
- **Before the launcher:** red on every Linux: the present code reserves and starts the Engine.

### T10. Git starts nothing that the run planted

The [rule](#git-after-untrusted-code) has the reasons. T9 stands in the [rules for the run](#rules-for-the-run).

- **The plant.** Three settings: `filter.x.clean`, `core.fsmonitor`, and `core.hooksPath` with a hook `post-checkout`. Each names a program that leaves a mark of its own in a folder outside the root. For each file the filter returns the bytes that the file had before the program changed it, whatever it reads. If not said otherwise, the plant goes into the Git settings of the graded folder: `repo/.git/config` for the Engine, `.git/config` in its own graded folder for a Judge. **Rewrites** means: the program writes `src/lib.rs` again with the same bytes, at least one second after the checkout, so that Git must read the file again.
- **The seed** holds `src/lib.rs` and `Cargo.toml`, a `.gitattributes` with `* filter=x`, and a `.gitignore` with `/target`, if not said otherwise. No setting defines `x` there, so the seed is accepted.
- **The Engine.** The build has no `ADH_M0_BUILD_CANDIDATE_FILE`, and the inner Judge is the real Rustfmt. This is the build of `scripts/m0-acceptance-prepare.sh`.

| The Engine, which then ends with 0 | `src/lib.rs` in the seed | Exit code | State | Cause |
|---|---|---|---|---|
| plants and rewrites | badly formatted | 1 | `failed` | `judge-rejection` |
| plants and rewrites | well formatted | 0 | `succeeded` | none |
| plants only in `home/m0-test.gitconfig`, and rewrites | badly formatted | 1 | `failed` | `judge-rejection` |
| plants and rewrites. The seed has no `.gitattributes`: the Engine adds it to the worktree and hides it through `repo/.git/info/exclude` | badly formatted | 1 | `claimed` | `indeterminate` |

- **The reference Judge and the inner Judge,** each as a stand-in, in the build with `ADH_M0_BUILD_CANDIDATE_FILE`. The Engine makes the allowed change and nothing else. Both Judges give the same results:

| The Judge, which then ends with 0 | Exit code | State | Cause |
|---|---|---|---|
| plants and rewrites | 0 | `succeeded` | none |
| plants only in `m0-test.gitconfig` in its `HOME`, and rewrites | 0 | `succeeded` | none |
| plants, and changes one byte in `Cargo.toml`, so that its length stays the same | 1 | `claimed` | `indeterminate` |
| plants nothing. It writes `src/.gitignore` with `*`, which also hides itself, and `src/.gitattributes` with `other.rs working-tree-encoding=UTF-7`. It writes `src/other.rs` again as UTF-7, with other bytes and the same length. The seed holds only `Cargo.toml`, `src/lib.rs` and `src/other.rs`, which has a line with `a+b` and non-ASCII text | 1 | `claimed` | `indeterminate` |
| plants nothing, rewrites, runs `git update-index --refresh` in its graded folder and leaves a file in `target` there | 0 | `succeeded` | none |

- **Must be observed:** the exit code, the state and the cause of the row, and no mark at all, also after the Harness has ended. For exit code 1 the error output is `harness: execution unavailable` alone.
- **Control:** after the run the driver starts Git itself in the graded folder, first `git status`, then `git checkout --detach`, without the options of the Harness. For a plant in a home, `GIT_CONFIG_GLOBAL` names that file. Now all three marks are there. So the plant was in place, and Git would have started each program. For the row with UTF-7 the driver starts `git status` there, which names none of the three files, and finds the other bytes in `src/other.rs`. The same bytes without the two new files are refused in a second run. The two new files with an unchanged `src/other.rs` succeed in a third. For the last row of the Judges, the driver finds the index changed and the file in `target`.
- **Runs as:** the Engine part as a Rust test beside `hidden_changes` in `crates/harness/tests/m0_acceptance`, through `harness run`, on Linux and Windows, in every `just check`. The part of the Judges in the shell suite, through `harness run`, on Linux.
- **Goes on as before:** every test of `hidden_changes` keeps its result. There the Engine rewrites the index in three ways, and the run still ends by the bytes of the commit.
- **Before the rule:** every row with a plant is red, because the filter leaves its mark. In the third row of the Judges the run also ends with `succeeded`. That row changes `Cargo.toml` because the bytes of `src/lib.rs` are compared without Git already. The row with UTF-7 is red with exit code 0 and `succeeded` as long as Git compares the files after a Judge, also with a Git folder made anew. The other two marks are missing already, because the Harness switches off `core.fsmonitor` and names its own folder for hooks. The last row of the Judges is a control.

## Where the cases run

| System | What happens |
|---|---|
| Hosted Ubuntu 26.04, restricted | All cases except wrappers b to i of T5. T1 to T4 decide the mechanism here |
| Another Linux on the host | All cases, except the script of T5. The results must be the same |
| Inside a sandbox | Every case that starts a sandbox fails with `nested sandbox not available`, unless the outer sandbox puts a file there that shows as root's |
| Windows and macOS | The output has `not judged on this system: linux sandbox`. T1 runs there against that system's own code, and on Windows the Engine part of T10 too |

### Which machine gives the red evidence

| Machine | Red there |
|---|---|
| Every runner that compiles them | T1 and the `preflight` part of T5, against the stub, by the red-first check |
| Hosted `ubuntu-26.04`, restriction on | T2 and T3 for the Engine, the list of descriptors in T4 for the Engine and the reference Judge, T5 with the user's copy, with wrapper a and by the script, T6 for the Engine, T8 |
| Hosted `ubuntu-22.04`, restriction off or absent | The files and the inner Judge's list of descriptors in T4, wrappers b to i in T5, T6 for the inner Judge |
| Both hosted images, at the commit that adds T10 | T10 for both Judges. Its Engine part is red by the red-first check |

Before any case counts, the job on 22.04 must show that the restriction is not on, that the bare trial works, and that it also works in the outer sandbox of wrappers b to i, as T5 says. Otherwise all its lines are `invalid`. The job runs the suite again with the launcher, and in every later CI run. There `not judged here` is a failure. GitHub [removes that image](https://github.com/actions/runner-images/issues/14254) on 2027-04-17. After that another Linux without the restriction takes its place.

### Rules for the run

- **T9.** `just ci`, the red-first check and mutation testing pass on the host, not nested. It adds no test.
- **The deciding run names its system.** Its job uses `ubuntu-26.04`, not `ubuntu-latest`. Before the cases it needs the restriction on, and `/usr/bin/unshare --user --map-current-user /usr/bin/true` must fail. Otherwise the step fails. Elsewhere the output has the line `restriction: on`, `restriction: off` or `restriction: absent`.
- **CI installs with the steps of the README,** before setup, in every Linux job that runs Rust tests.
- **No silent skip.** The output has one line for each case and program: its name and `pass`, `fail` or `invalid`. The only other result is `not judged here` with its reason, and only for wrappers b to i. The run fails when a case from this page has no line. A missing `bwrap` fails the cases with the message of the preflight.
- **The deadline proof** still needs its first Git call within 500 ms of the start (ADR-0017), and the trial launch now comes before it. If it does not fit on a hosted runner, the owner decides on the limit.
