import argparse
import contextlib
import fcntl
import os
import re
import shutil
import socket
import sqlite3
import stat
import subprocess
import sys
import tempfile
import time
from pathlib import Path

SOURCES = Path(__file__).resolve().parent
WORKSPACE = SOURCES.parents[2]
BWRAP = "/usr/bin/bwrap"
RESTRICTION = Path("/proc/sys/kernel/apparmor_restrict_unprivileged_userns")
TASK = "sandbox check"
ATTEMPT = "offline-m0"
SEED = b"#![forbid(unsafe_code)]\n"
UNAVAILABLE = "harness: execution unavailable\n"
CANNOT = f"{BWRAP} cannot start a sandbox"
STEPS = 'run "sh scripts/setup.sh" and follow its steps'
REINSTALL = "reinstall the package bubblewrap"
NESTED = "nested sandbox not available"
ON_THE_HOST = "run it on the host or in a disposable VM"
COMMAND, INACTIVITY, WALL, LATE = "command", "inactivity", "wall", "late"
SECONDS = {COMMAND: 3.0, INACTIVITY: 3.0, WALL: 10.0}
FAR = 60.0
GRACE = 1.0
ALLOWANCE = 3.0
START = 30.0
END = 45.0
QUIET = 5.0
PAUSE = 0.002
GRADED = ((".gitattributes", "* filter=x\n"), (".gitignore", "/target\n"))
OTHER = 'pub const OTHER: &str = "a+b ' + "\u6f22" * 6 + '";\n'
ENCODED = (("src/other.rs", OTHER),)
PROGRAMS = ["clean", "fsmonitor", "post-checkout"]
ENGINE, INNER, REFERENCE = "engine", "inner", "reference"
TARGETS = ("loopback", "abstract", "user-socket", "user-bus", "system-bus")
OUTER = ("--unshare-user", "--unshare-pid", "--die-with-parent")
OUTER_MOUNTS = ("--bind", "/", "/", "--dev", "/dev", "--proc", "/proc")
BARE = (
    BWRAP, "--unshare-user", "--unshare-pid", "--unshare-net", "--as-pid-1", "--die-with-parent",
    "--cap-drop", "ALL", "--bind", "/", "/", "--dev", "/dev", "--proc", "/proc", "--", "/usr/bin/true",
)
AS_ROOT = ("--uid", "0", "--gid", "0")
CAPABLE = ("--cap-add", "ALL")
RUNNER = (
    '"$1" run "$2"; printf "%s\\n" "$?" >"$3.partial"; mv "$3.partial" "$3"; '
    'while [ ! -e "$4" ]; do sleep 0.05; done'
)
DETAILS = {
    "a": "not process 1 of a new PID namespace",
    "b": "not process 1 of a new PID namespace",
    "c": "network namespace shared",
    "d": "/proc belongs to another namespace",
    "e": "rights left",
    "f": "wrong process number",
    "g": "mounts differ",
    "h": "user namespace shared",
    "i": "writable mount below a read-only place",
}
STATES = {
    "missing": f"{BWRAP} is missing; install the package bubblewrap",
    "user": f"{BWRAP} does not belong to root; {REINSTALL}",
    "setuid": f'{BWRAP} is setuid; an administrator must run "chmod u-s {BWRAP}"',
    "writable": f"{BWRAP} can be written by others; {REINSTALL}",
}
clock = time.monotonic


class Invalid(Exception):
    pass


class Failure(Exception):
    pass


class NotJudged(Exception):
    pass


def require(condition, text):
    if not condition:
        raise Failure(text)


def fixture(condition, text):
    if not condition:
        raise Invalid(text)


def restriction():
    try:
        return "on" if RESTRICTION.read_text().strip() == "1" else "off"
    except FileNotFoundError:
        return "absent"


def quick(command, **options):
    return subprocess.run(
        command, stdin=subprocess.DEVNULL, capture_output=True, timeout=START, **options
    )


def policy(limit):
    seconds = {name: SECONDS[name] if name == limit else FAR for name in SECONDS}
    lines = [f"{name}_ms={int(seconds[name] * 1000)}" for name in (COMMAND, INACTIVITY, WALL)]
    return "\n".join([*lines, f"grace_ms={int(GRACE * 1000)}"])


def written_by_user(status):
    if status.st_uid == os.getuid():
        return bool(status.st_mode & stat.S_IWUSR)
    if status.st_gid in {os.getgid(), *os.getgroups()}:
        return bool(status.st_mode & stat.S_IWGRP)
    return bool(status.st_mode & stat.S_IWOTH)


class Kit:
    def __init__(self, scratch):
        self.scratch = scratch
        self.stage = scratch / "stage"
        self.programs = scratch / "programs"
        self.programs.mkdir()
        self.git = Path(shutil.which("git")).resolve()
        self.harnesses = {}
        self.revisions = {}
        self.used = 0
        for role in (ENGINE, INNER, REFERENCE):
            self.compile("stand_in.rs", role, ADH_SANDBOX_ROLE=role)
        self.compile("wrapper.rs", "wrapper")

    def environment(self, **extra):
        kept = {key: value for key, value in os.environ.items() if not key.upper().startswith("ADH_")}
        kept.pop("CARGO_BUILD_TARGET", None)
        return {**kept, "ADH_SANDBOX_STAGE": str(self.stage), **extra}

    def build(self, label, command, environment):
        log = self.scratch / f"{label}.log"
        with open(log, "wb") as output:
            result = subprocess.run(
                command, cwd=WORKSPACE, env=environment, stdin=subprocess.DEVNULL,
                stdout=output, stderr=subprocess.STDOUT,
            )
        if result.returncode != 0:
            sys.stderr.write(log.read_text(errors="replace")[-4000:])
            raise Invalid(f"{label} was not built")

    def compile(self, source, name, **extra):
        command = ["rustc", "--edition", "2024", "-o", str(self.programs / name), str(SOURCES / source)]
        self.build(name, command, self.environment(**extra))

    def harness(self, judge, limit, extra):
        name = f"harness-{judge}-{limit}-{list(self.revisions).index(extra)}"
        if name not in self.harnesses:
            trusted = self.stage / "trusted"
            pins = {
                "ADH_BUILD_ENGINE_PIN": self.stage / "positive/bin/m0-fake-engine",
                "ADH_M0_BUILD_GIT": self.git,
                "ADH_M0_BUILD_CANDIDATE_FILE": "src/lib.rs",
                "ADH_M0_BUILD_TEST_TIMEOUT_POLICY": policy(limit),
                "ADH_M0_BUILD_INNER_RUSTFMT": self.stage / "tools/rustfmt",
            }
            if judge == REFERENCE:
                pins.update(
                    ADH_M0_BUILD_TRUSTED_JUST=trusted / "cargo/bin/just",
                    ADH_M0_BUILD_TRUSTED_SNAPSHOT=trusted / "snapshot",
                    ADH_M0_BUILD_TRUSTED_JUDGE_REVISION=self.revisions[extra],
                    ADH_M0_BUILD_TRUSTED_TOOLS="/usr/bin",
                    ADH_M0_BUILD_TRUSTED_CARGO_HOME=trusted / "cargo",
                    ADH_M0_BUILD_TRUSTED_RUSTUP_HOME=trusted / "rustup",
                )
            target = self.scratch / "cargo"
            self.build(
                name,
                [
                    "cargo", "build", "--locked", "-p", "harness", "--bin", "harness",
                    "--target-dir", str(target),
                ],
                self.environment(
                    CARGO_PROFILE_DEV_DEBUG="0", **{key: str(value) for key, value in pins.items()}
                ),
            )
            shutil.copyfile(target / "debug/harness", self.programs / name)
            self.harnesses[name] = self.programs / name
        return self.harnesses[name]


class Run:
    def __init__(self, stage, label, command, environment=None):
        self.out = stage.evidence / f"{label}.stdout"
        self.err = stage.evidence / f"{label}.stderr"
        with open(self.out, "xb") as out, open(self.err, "xb") as err:
            self.start = clock()
            self.code = None
            self.process = subprocess.Popen(
                command, cwd=stage.root / "repo", env=environment or stage.environment(),
                stdin=subprocess.DEVNULL, stdout=out, stderr=err,
            )

    def alive(self):
        return self.process.poll() is None

    def errors(self):
        return self.err.read_text(errors="replace")

    def wait(self):
        try:
            code = self.process.wait(timeout=END)
        except subprocess.TimeoutExpired as error:
            raise Failure("the Harness did not end") from error
        if self.code is None:
            self.code = code
        return self.code


class Stage:
    def __init__(self, kit, judge=REFERENCE, limit=LATE, extra=()):
        self.kit = kit
        self.judge = judge
        self.top = kit.stage
        self.root = self.top / "positive"
        self.evidence = self.top / "evidence"
        self.store = self.root / "attempts.sqlite3"
        self.limit = limit
        self.extra = extra
        self.runs = []
        self.writer = None

    def prepare(self):
        kit = self.kit
        for leaf in (
            "", "evidence", "watch", "tools", "outside", "outside/folder", "second", "trusted",
            "trusted/cargo", "trusted/cargo/bin", "trusted/cargo/watch", "trusted/rustup",
            "trusted/rustup/empty", "positive", "positive/bin", "positive/home",
            "positive/home/hooks", "positive/tmp", "positive/repo", "positive/repo/src",
        ):
            (self.top / leaf).mkdir(mode=0o700)
        (self.top / "trusted/snapshot").write_bytes(b"snapshot\n")
        (self.top / "outside/kept").write_bytes(b"kept\n")
        self.seed()
        self.install(kit.programs / ENGINE, self.root / "bin/m0-fake-engine")
        self.install(kit.programs / INNER, self.top / "tools/rustfmt")
        self.install(kit.programs / REFERENCE, self.top / "trusted/cargo/bin/just")
        self.install(kit.programs / "wrapper", self.top / "tools/wrapper")
        self.install(kit.harness(self.judge, self.limit, self.extra), self.top / "tools/harness")

    def install(self, source, destination, mode=0o700):
        shutil.copyfile(source, destination)
        destination.chmod(mode)

    def seed(self):
        repo = self.root / "repo"
        (self.root / "home/m0-test.gitconfig").touch(exist_ok=False)
        self.seed_git("init", "--quiet", "--initial-branch=main", "--template=")
        manifest = b'[package]\nname = "sandbox-seed"\nversion = "0.0.0"\nedition = "2024"\n'
        (repo / "Cargo.toml").write_bytes(manifest)
        (repo / "src/lib.rs").write_bytes(SEED)
        for name, text in self.extra:
            (repo / name).write_bytes(text.encode())
        self.seed_git("add", "--", "Cargo.toml", "src/lib.rs", *(name for name, _ in self.extra))
        self.seed_git(
            "-c", "user.name=Sandbox Fixture", "-c", "user.email=fixture@example.invalid",
            "commit", "--quiet", "--no-gpg-sign", "-m", "Offline sandbox seed",
        )
        revision = self.seed_git("rev-parse", "--verify", "HEAD^{commit}")
        known = self.kit.revisions.setdefault(self.extra, revision)
        fixture(known == revision, "the seed has another revision")

    def seed_git(self, *arguments):
        date = "2026-01-01T00:00:00 +0000"
        environment = dict(self.environment(), GIT_AUTHOR_DATE=date, GIT_COMMITTER_DATE=date)
        result = quick([str(self.kit.git), *arguments], cwd=self.root / "repo", env=environment)
        fixture(result.returncode == 0, f"seed git {arguments[0]} failed")
        return result.stdout.decode().strip()

    def environment(self):
        return {
            "HOME": str(self.root / "home"),
            "TMPDIR": str(self.root / "tmp"),
            "LC_ALL": "C",
            "GIT_CONFIG_NOSYSTEM": "1",
            "GIT_CONFIG_GLOBAL": str(self.root / "home/m0-test.gitconfig"),
            "PATH": "/usr/bin:/bin",
        }

    def watch(self, role, kind):
        folder = "trusted/cargo/watch" if role.startswith(REFERENCE) else "watch"
        return self.top / folder / f"{role}.{kind}"

    def scene(self, role, text):
        self.watch(role, "scene").write_text(text)

    def started(self, role):
        return self.watch(role, "launches").exists()

    def report(self, role, kind):
        path = self.watch(role, kind)
        self.require_no_fault(role)
        require(path.exists(), f"no report {role}.{kind}{self.complaint()}")
        return path.read_text()

    def require_no_fault(self, role):
        for name in (role, f"{role}-child"):
            failed = self.watch(name, "failed")
            if failed.exists():
                raise Invalid(f"{name}: {failed.read_text().strip()}")

    def held(self, name):
        try:
            descriptor = os.open(self.watch(name, "lock"), os.O_RDONLY | os.O_CLOEXEC)
        except FileNotFoundError:
            return False
        try:
            fcntl.flock(descriptor, fcntl.LOCK_EX | fcntl.LOCK_NB)
            return False
        except BlockingIOError:
            return True
        finally:
            os.close(descriptor)

    def holders(self):
        names = [path.stem for path in self.top.glob("**/watch/*.lock")]
        return [name for name in names if self.held(name)]

    def host(self, label="host"):
        return self.track(Run(self, label, [str(self.top / "tools/harness"), "run", TASK]))

    def outer(self, options=(), cover=None, label="outer"):
        fixture(Path(BWRAP).exists(), STATES["missing"])
        bind = ("--ro-bind", str(cover), BWRAP) if cover else ()
        self.code = self.evidence / f"{label}.code"
        self.done = self.evidence / f"{label}.done"
        return self.track(Run(self, label, [
            BWRAP, *OUTER, *options, *OUTER_MOUNTS, *bind, "--", "/bin/sh", "-c", RUNNER, "sh",
            str(self.top / "tools/harness"), TASK, str(self.code), str(self.done),
        ]))

    def outer_code(self, run):
        limit = clock() + END
        while not self.code.exists():
            fixture(run.alive(), f"the outer sandbox did not start: {run.errors().strip()}")
            require(clock() < limit, "the Harness did not end in the outer sandbox")
            time.sleep(PAUSE)
        run.code = int(self.code.read_text())
        return run.code

    def leave_outer(self, run):
        self.done.touch()
        run.wait()

    def track(self, run):
        self.runs.append(run)
        return run

    def complaint(self):
        text = self.runs[-1].errors().strip() if self.runs else ""
        return f", the Harness wrote: {text!r}" if text else ""

    def outcome(self):
        if not self.store.exists():
            return None
        with contextlib.closing(self.connect("ro")) as store:
            store.execute("BEGIN")
            states = [row[0] for row in store.execute("SELECT state FROM attempts")]
            reasons = store.execute("SELECT id, reason FROM attempt_observations").fetchall()
            proposals = store.execute("SELECT count(*) FROM attempt_proposals").fetchone()[0]
        return states, reasons, proposals

    def connect(self, mode):
        return sqlite3.connect(
            f"{self.store.as_uri()}?mode={mode}", uri=True, timeout=1.0, isolation_level=None
        )

    def hold_store(self):
        self.writer = self.connect("rw")
        try:
            self.writer.execute("BEGIN IMMEDIATE")
        except sqlite3.Error as error:
            raise Invalid("the attempt store cannot be held") from error

    def release_store(self):
        if self.writer is not None:
            self.writer.close()
            self.writer = None

    def close(self):
        self.release_store()
        for run in self.runs:
            if run.alive():
                run.process.kill()
                run.process.wait()
        for folder in ("watch", "trusted/cargo/watch"):
            if (self.top / folder).is_dir():
                (self.top / folder / "release").touch()
        limit = clock() + QUIET
        while self.holders() and clock() < limit:
            time.sleep(PAUSE)
        left = self.holders()
        self.kit.used += 1
        self.top.rename(self.kit.scratch / f"used-{self.kit.used}")
        return left


@contextlib.contextmanager
def prepared(kit, *arguments):
    stage = Stage(kit, *arguments)
    try:
        stage.prepare()
        yield stage
    except BaseException:
        stage.close()
        raise
    left = stage.close()
    fixture(not left, f"still alive after the case: {left}")


def judge_of(role):
    return INNER if role == INNER else REFERENCE


def require_start(stage, role):
    if stage.started(role):
        return
    text = f"{role} never started{stage.complaint()}"
    if role == INNER and stage.started(ENGINE) and restriction() == "on":
        raise Invalid(text)
    raise Failure(text)


def wait_report(stage, run, role, kind):
    limit = clock() + START
    while not stage.watch(role, kind).exists():
        if not run.alive():
            require_start(stage, role.removesuffix("-child"))
            stage.report(role, kind)
        stage.require_no_fault(role)
        require(clock() < limit, f"no report {role}.{kind}")
        time.sleep(PAUSE)
    return clock()


def require_end(stage, run, state, reasons):
    expected = 0 if state == "succeeded" else 1
    text = "" if state == "succeeded" else UNAVAILABLE
    outcome = stage.outcome()
    require(outcome is not None, f"no attempt was recorded{stage.complaint()}")
    seen = (run.code, run.out.read_text(), run.errors(), outcome[0], outcome[1])
    wanted = (expected, "", text, [state], [(ATTEMPT, reason) for reason in reasons])
    require(seen == wanted, f"ended as {seen}, not {wanted}")


def require_success(stage, run):
    run.wait()
    require_start(stage, stage.judge)
    require_end(stage, run, "succeeded", [])


def succeed(stage, label="host"):
    require_success(stage, stage.host(label))


def limited(stage, run, limit, names, begin, asked=()):
    due = begin + SECONDS[limit]
    over = due + GRACE + ALLOWANCE
    while True:
        held = [name for name in names if stage.held(name)]
        if not held:
            break
        require(clock() <= over, f"{', '.join(held)} alive after the {limit} limit")
        time.sleep(PAUSE)
    fixture(run.alive(), "the Harness ended before the locks were seen free")
    stage.release_store()
    run.wait()
    require_end(stage, run, "claimed", [f"{limit}-timeout"])
    for name in asked:
        stage.report(name, "goes-on")


def timeout_case(limit, role):
    def begin(stage):
        stage.scene(role, f"stubborn {limit}")
        run = stage.host()
        ready = wait_report(stage, run, role, "ready")
        names = [role, f"{role}-child"]
        for name in names:
            fixture(stage.held(name), f"{name} is not alive first")
        return run, names, run.start if limit == WALL else ready

    def case(kit):
        with prepared(kit, judge_of(role), limit) as stage:
            run, names, start = begin(stage)
            stage.hold_store()
            limited(stage, run, limit, names, start, names if role == ENGINE else [role])
        with prepared(kit, judge_of(role), LATE) as stage:
            run, names, start = begin(stage)
            time.sleep(max(0.0, start + SECONDS[limit] + GRACE + ALLOWANCE - clock()))
            fixture(run.alive(), "control: the Harness ended by itself")
            for name in names:
                fixture(stage.held(name), f"control: {name} ended by itself")

    return case


def hidden_child(stage, role):
    child = f"{role}-child"
    run = stage.host()
    wait_report(stage, run, child, "ready")
    fixture(stage.held(child), "the hidden child is not alive first")
    fixture(stage.report(child, "ready") == "hidden", "control: the child can be inspected")
    limit = clock() + QUIET
    while stage.held(role):
        fixture(clock() < limit, f"{role} did not end")
        time.sleep(PAUSE)
    return run, child


def require_waiting(stage, run, role, child, begin):
    receipt = stage.root / "tmp/judge-input.receipt"
    while stage.held(child):
        problem = None
        if role == ENGINE and stage.started(stage.judge):
            problem = "a Judge started"
        elif role == ENGINE and receipt.exists():
            problem = "the input of the Judge was made"
        elif not run.alive():
            problem = "the Harness ended"
        elif stage.writer is None:
            states, reasons, proposals = stage.outcome()
            if (states, reasons, proposals) != (["claimed"], [], 0):
                problem = f"{states} {reasons} with {proposals} proposals was recorded"
        if problem and stage.held(child):
            raise Failure(f"{problem} while the hidden child was alive")
        over = begin + SECONDS[WALL] + GRACE + ALLOWANCE
        require(clock() <= over, "the hidden child is alive after the wall limit")
        time.sleep(PAUSE if stage.writer else 25 * PAUSE)


def hidden_case(role):
    def case(kit):
        for held in (True, False):
            with prepared(kit, judge_of(role), WALL) as stage:
                stage.scene(role, "hidden forever")
                run, child = hidden_child(stage, role)
                if held:
                    stage.hold_store()
                require_waiting(stage, run, role, child, run.start)
                if held:
                    limited(stage, run, WALL, [child], run.start)
                else:
                    run.wait()
                    require_end(stage, run, "claimed", ["wall-timeout"])
        with prepared(kit, judge_of(role), LATE) as stage:
            stage.scene(role, "hidden 1")
            run, _ = hidden_child(stage, role)
            require_success(stage, run)

    return case


def ending_case(scene, state, reasons):
    def case(kit):
        with prepared(kit) as stage:
            stage.scene(ENGINE, scene)
            run = stage.host()
            run.wait()
            require_start(stage, ENGINE)
            if state == "succeeded":
                require_success(stage, run)
            else:
                require_end(stage, run, state, reasons)
                require(not stage.started(stage.judge), "a Judge started")

    return case


def files_case(kit):
    with prepared(kit, INNER) as stage:
        succeed(stage)
    with prepared(kit, INNER) as stage:
        stage.scene(ENGINE, "files")
        succeed(stage)


def descriptors_case(role):
    def case(kit):
        with prepared(kit, judge_of(role)) as stage:
            stage.scene(role, "descriptors")
            run = stage.host()
            run.wait()
            require_start(stage, role)
            lines = [line.split(" ", 1) for line in stage.report(role, "descriptors").splitlines()]
            listing = [number for number, target in lines if re.fullmatch(r"/proc/\d+/fd", target)]
            fixture(len(listing) == 1, "the list does not hold its own descriptor once")
            others = [line for line in lines if line[0] != listing[0]]
            require(sorted(line[0] for line in others) == ["0", "1", "2"], f"it has {others}")
            require_success(stage, run)

    return case


def replaced_case(kit):
    with prepared(kit) as stage:
        mark = stage.root / "tmp/mark"
        planted = stage.top / "tools/planted"
        planted.write_text(f'#!/bin/sh\n: >"{mark}"\n')
        planted.chmod(0o700)
        stage.scene(ENGINE, "replace")
        succeed(stage)
        fixture(not planted.exists(), "the Engine did not replace the file")
        require(not mark.exists(), "the replaced file was started")
        quick([str(stage.top / "tools/harness")], env=stage.environment())
        fixture(mark.exists(), "control: the replacing program leaves no mark")


def created(stage):
    return {path.relative_to(stage.root).as_posix() for path in stage.root.rglob("*")}


def require_refusal(stage, run, code, message, before):
    new = sorted(created(stage) - before)
    require(not new, f"the run created {new[:4]}{stage.complaint()}")
    require(not stage.started(ENGINE), "an Engine started")
    seen = (code, run.out.read_text(), run.errors())
    wanted = (1, "", f"harness: sandbox unavailable: {message}\n{UNAVAILABLE}")
    require(seen == wanted, f"refused with {seen}, not {wanted}")


def refused_in_outer(stage, message, **options):
    before = created(stage)
    run = stage.outer(**options)
    require_refusal(stage, run, stage.outer_code(run), message, before)
    return run


def copied_sandbox(stage):
    fixture(Path(BWRAP).exists(), STATES["missing"])
    copy = stage.top / "tools/bwrap"
    if not copy.exists():
        stage.install(BWRAP, copy, 0o755)
    return copy


def user_copy_case(kit):
    with prepared(kit) as stage:
        run = refused_in_outer(stage, STATES["user"], cover=copied_sandbox(stage))
        stage.leave_outer(run)
        succeed(stage)


def crashed_claim_case(kit):
    with prepared(kit) as stage:
        stage.scene(ENGINE, "stubborn wall")
        run = stage.host("crashed")
        wait_report(stage, run, ENGINE, "ready")
        run.process.kill()
        run.wait()
        (stage.top / "watch/release").touch()
        limit = clock() + QUIET
        while stage.holders():
            fixture(clock() < limit, "the crashed run is not over")
            time.sleep(PAUSE)
        left = (stage.root / "attempt.reserved").exists(), stage.outcome()
        fixture(left == (True, (["claimed"], [], 0)), f"a crash leaves {left}")
        launches = stage.watch(ENGINE, "launches").read_bytes()
        run = stage.outer(cover=copied_sandbox(stage))
        seen = stage.outer_code(run), run.out.read_text(), run.errors()
        stage.leave_outer(run)
        require(seen == (1, "", UNAVAILABLE), f"ended as {seen}")
        require(
            stage.outcome() == (["claimed"], [(ATTEMPT, "indeterminate")], 0),
            f"recorded {stage.outcome()}",
        )
        require(stage.watch(ENGINE, "launches").read_bytes() == launches, "an Engine started again")


def wrapped(stage, mode):
    copied_sandbox(stage)
    (stage.top / "tools/wrapper.mode").write_text(f"{mode}\n")
    options = AS_ROOT if mode == "a" else (*AS_ROOT, *CAPABLE)
    return {"options": options, "cover": stage.top / "tools/wrapper"}


def bare_trial_works(options=None):
    trials = [BARE]
    if options is not None:
        shared = tuple(word for word in BARE if word != "--unshare-user")
        outer = (BWRAP, *OUTER, *options, *OUTER_MOUNTS, "--")
        trials = [(*outer, *BARE), (*outer, *shared)]
    try:
        return all(quick(trial).returncode == 0 for trial in trials)
    except FileNotFoundError as error:
        raise Failure(STATES["missing"]) from error


class Nested:
    works = None
    control = None

    @classmethod
    def require(cls, kit):
        if cls.works is None:
            cls.works = bare_trial_works((*AS_ROOT, *CAPABLE))
        if not cls.works:
            raise NotJudged(NESTED)
        if cls.control is None:
            cls.control = cls.unchanged(kit)
        if cls.control:
            raise cls.control

    @staticmethod
    def unchanged(kit):
        try:
            with prepared(kit) as stage:
                run = stage.outer(**wrapped(stage, "unchanged"))
                stage.outer_code(run)
                stage.leave_outer(run)
                require_success(stage, run)
        except (Failure, Invalid) as error:
            return type(error)(f"control, the wrapper that changes nothing: {error}")
        return False


def wrapper_case(mode):
    message = f"{CANNOT} ({DETAILS[mode]}); {STEPS}"

    def case(kit):
        if mode != "a":
            Nested.require(kit)
        with prepared(kit) as stage:
            options = wrapped(stage, mode)
            if mode not in "gi":
                run = refused_in_outer(stage, message, **options)
                if mode == "f":
                    fixture(stage.watch("beside", "pid").exists(), "no process beside the sandbox")
                    require(stage.held("beside"), "the process beside the sandbox was ended")
                stage.leave_outer(run)
                return
            run = stage.outer(**options)
            code = stage.outer_code(run)
            stage.leave_outer(run)
            require(not stage.started(REFERENCE), "the reference Judge ran")
            require_start(stage, ENGINE)
            seen = code, run.out.read_text(), run.errors(), stage.outcome()[:2]
            wanted = (
                1, "", f"harness: sandbox unavailable: {message}\n{UNAVAILABLE}",
                (["claimed"], [(ATTEMPT, "indeterminate")]),
            )
            require(seen == wanted, f"ended as {seen}, not {wanted}")

    return case


def nested_case(cover):
    def case(kit):
        message = f"{NESTED} (owner unknown); {ON_THE_HOST}"
        with prepared(kit) as stage:
            file = Path(cover).resolve(strict=True) if cover else None
            fixture(Path(BWRAP).exists(), STATES["missing"])
            bind = ("--ro-bind", str(file), BWRAP) if file else ()
            report = stage.evidence / "small"
            quick([
                BWRAP, *OUTER, *OUTER_MOUNTS, *bind, "--", "/bin/sh", "-c", ': >"$1"', "sh", str(report),
            ])
            fixture(report.exists(), "control: a small program does not run in the outer sandbox")
            run = refused_in_outer(stage, message, cover=file)
            stage.leave_outer(run)
            succeed(stage)

    return case


class Listeners:
    def __init__(self):
        self.name = f"adh-sandbox-{os.getpid()}"
        self.folder = Path(f"/run/user/{os.getuid()}")
        self.sockets = []
        self.file = None

    def __enter__(self):
        loopback = socket.create_server(("127.0.0.1", 0), backlog=16)
        self.port = loopback.getsockname()[1]
        self.sockets.append(loopback)
        self.listen(f"\0{self.name}")
        if self.folder.is_dir():
            self.file = self.folder / self.name
            self.listen(str(self.file))
        return self

    def listen(self, address):
        listener = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
        self.sockets.append(listener)
        listener.bind(address)
        listener.listen(16)

    def __exit__(self, *_):
        for listener in self.sockets:
            listener.close()
        if self.file:
            self.file.unlink()


def reached(stage, name):
    lines = [line.split(" ", 1) for line in stage.report(name, "reach").splitlines()]
    require([line[0] for line in lines] == list(TARGETS), f"{name} did not report every try")
    return [target for target, result in lines if result == "reached"]


def network_case(role):
    def case(kit):
        with Listeners() as listeners, prepared(kit, judge_of(role)) as stage:
            hosted = os.environ.get("RUNNER_ENVIRONMENT") == "github-hosted"
            fixture(listeners.file or not hosted, f"{listeners.folder} is missing on a hosted runner")
            if not listeners.file:
                print(f"note: {role}: no {listeners.folder}, it had nothing to hide", flush=True)
            stage.scene(role, f"reach {listeners.port} {listeners.name}")
            programs = {
                ENGINE: stage.root / "bin/m0-fake-engine",
                INNER: stage.top / "tools/rustfmt",
                REFERENCE: stage.top / "trusted/cargo/bin/just",
            }
            quick([str(programs[role]), "--outside"], env=stage.environment())
            outside = reached(stage, f"{role}-outside")
            wanted = ["loopback", "abstract", *(["user-socket"] if listeners.file else [])]
            fixture(outside[:len(wanted)] == wanted, f"control: outside it reaches only {outside}")
            stage.host().wait()
            require_start(stage, role)
            forbidden = TARGETS[2:] if role == ENGINE else TARGETS
            inside = [target for target in reached(stage, role) if target in forbidden]
            require(not inside, f"it reached {', '.join(inside)}")

    return case


def listing(folder):
    entries = {}
    for path in [folder, *sorted(folder.rglob("*"))]:
        status = path.lstat()
        content = path.read_bytes() if stat.S_ISREG(status.st_mode) else None
        numbers = (status.st_mode, status.st_uid, status.st_size, status.st_mtime_ns, status.st_ctime_ns)
        entries[str(path)] = (*numbers, content)
    return entries


def mount_points(table):
    return {line.split(" ")[4] for line in table.splitlines()}


def unescaped(path):
    return re.sub(r"\\([0-7]{3})", lambda match: chr(int(match[1], 8)), path)


def host_folder(stage, path, device, inode):
    table = Path("/proc/self/mountinfo").read_text()
    points = [Path(unescaped(point)) for point in mount_points(table)]
    near = [Path(unescaped(path)), *stage.top.parents, stage.top]
    near.extend(entry for entry in stage.top.rglob("*") if entry.is_dir() and not entry.is_symlink())
    roots = []
    for candidate in [*near, *points]:
        with contextlib.suppress(OSError):
            status = candidate.lstat()
            if (status.st_dev, status.st_ino) == (device, inode):
                return status
            if status.st_dev == device and candidate in points:
                roots.append(candidate)
    for point in roots:
        found = subprocess.run(
            ["find", str(point), "-xdev", "-type", "d", "-inum", str(inode), "-print0", "-quit"],
            stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL,
        ).stdout
        if found:
            return os.lstat(found.rstrip(b"\0"))
    fixture(not roots, f"{path} is a folder of the host that was not found there")
    return None


def require_safe_mounts(stage, role):
    folders = {}
    for line in stage.report(role, "folders").splitlines():
        first, second, path = line.split(" ", 2)
        folders[path] = first, second
    own = mount_points(stage.report(role, "mounts"))
    for point in sorted(own - mount_points(Path("/proc/self/mountinfo").read_text())):
        parts = point.split("/")[1:-1]
        above = ["/", *("/" + "/".join(parts[:count + 1]) for count in range(len(parts)))]
        for path in above if point != "/" else ():
            first, second = folders[path]
            require(first != "unknown", f"{path} above the mount point {point} cannot be examined")
            status = host_folder(stage, path, int(first), int(second))
            require(
                status is None or not written_by_user(status),
                f"the mount point {point} lies beneath {path}, which the user can write",
            )
    if role == ENGINE:
        temporary = stage.root / "tmp"
        first, second = folders[str(temporary)]
        status = temporary.lstat()
        same = (first, second) == (str(status.st_dev), str(status.st_ino))
        fixture(same and written_by_user(status), "control: tmp is not the writable folder of the host")


def links_case(place):
    def case(kit):
        with prepared(kit) as stage:
            before = listing(stage.top / "outside")
            stage.scene(ENGINE, f"links {place}")
            run = stage.host()
            code = run.wait()
            require_start(stage, ENGINE)
            stage.report(ENGINE, "mounts")
            require((code, run.errors()) == (1, UNAVAILABLE), f"it was not refused{stage.complaint()}")
            require(place == "home" or not stage.started(stage.judge), "a Judge started")
            require(listing(stage.top / "outside") == before, "the folder outside changed")
            fixture((stage.top / "second" / place).exists(), "control: the link leads nowhere")

    return case


def mounts_case(role):
    def case(kit):
        with prepared(kit, judge_of(role)) as stage:
            before = listing(stage.top / "outside")
            stage.scene(ENGINE, "links tmp")
            if role != ENGINE:
                stage.scene(role, "mounts")
            run = stage.host()
            run.wait()
            require_start(stage, role)
            require(listing(stage.top / "outside") == before, "the folder outside changed")
            fixture((stage.top / "second/tmp").exists(), "control: the link leads nowhere")
            require_safe_mounts(stage, role)
            if role == REFERENCE:
                written = stage.report(role, "written")
                require(written.startswith("refused "), "it wrote into the trusted Rustup home")
                probe = stage.top / "trusted/rustup/written"
                probe.touch(exist_ok=False)
            require_success(stage, run)

    return case


def planted_programs(stage, role):
    programs, marks = stage.top / "planted", stage.top / "marks"
    before = stage.watch(role, "graded").parent / "before"
    answers = {
        "clean": f'if [ -f "{before}/$1" ]; then cat "{before}/$1"; else cat; fi',
        "fsmonitor": "printf '1\\0/\\0'",
        "post-checkout": ":",
    }
    programs.mkdir(mode=0o700)
    marks.mkdir(mode=0o700)
    for name, answer in answers.items():
        (programs / name).write_text(f'#!/bin/sh\n: >"{marks}/{name}"\n{answer}\n')
        (programs / name).chmod(0o700)
    return marks


def taken(marks):
    names = sorted(path.name for path in marks.iterdir())
    for name in names:
        (marks / name).unlink()
    return names


def host_git(stage, folder, home):
    environment = stage.environment()
    if home:
        environment["GIT_CONFIG_GLOBAL"] = str(home / "m0-test.gitconfig")
    for arguments in (("status",), ("checkout", "--detach")):
        result = quick([str(stage.kit.git), *arguments], cwd=folder, env=environment)
        fixture(result.returncode == 0, f"control: git {arguments[0]}: {result.stderr.decode()}")


def graded_case(role, place, change, state, reasons):
    def case(kit):
        with prepared(kit, role, LATE, GRADED) as stage:
            marks = planted_programs(stage, role)
            stage.scene(role, f"graded {place} {change}")
            run = stage.host()
            run.wait()
            require_start(stage, role)
            folder, home = map(Path, stage.report(role, "graded").splitlines())
            left = taken(marks)
            if place == "none":
                before = stage.watch(role, "graded").parent / "before/index"
                changed = (folder / ".git/index").read_bytes() != before.read_bytes()
                fixture(changed, "control: the index did not change")
                fixture((folder / "target/left").exists(), "control: the file in target is gone")
            else:
                host_git(stage, folder, home if place == "home" else None)
                started = taken(marks)
                fixture(started == PROGRAMS, f"control: Git on the host starts only {started}")
            seen = stage.outcome()
            require(not left, f"Git on the host started {left}, and the run ended as {seen}")
            require_end(stage, run, state, reasons)

    return case


def encoded_run(kit, role, steps):
    with prepared(kit, role, LATE, ENCODED) as stage:
        rewritten = OTHER.encode("utf-7")
        same = rewritten.decode("utf-7") == OTHER and len(rewritten) == len(OTHER.encode())
        fixture(same and rewritten != OTHER.encode(), "the UTF-7 text is no equal of the same length")
        stage.watch(role, "scene").with_name("other.utf-7").write_bytes(rewritten)
        stage.scene(role, f"encoded {steps}")
        run = stage.host()
        run.wait()
        require_start(stage, role)
        folder = Path(stage.report(role, "graded").strip())
        left = (folder / "src/other.rs").read_bytes()
        wanted = rewritten if "rewrite" in steps else OTHER.encode()
        fixture(left == wanted, "control: src/other.rs does not hold the bytes of this run")
        status = quick(
            [str(kit.git), "status", "--porcelain", "--untracked-files=all"],
            cwd=folder, env=stage.environment(),
        )
        fixture(status.returncode == 0, f"control: git status: {status.stderr.decode()}")
        names = [line[3:] for line in status.stdout.decode().splitlines()]
        if "hide" in steps:
            seen = {"src/other.rs", "src/.gitignore", "src/.gitattributes"} & set(names)
            fixture("rewrite" not in steps or not seen, f"control: Git sees {sorted(seen)}")
        else:
            fixture("src/other.rs" in names, "control: Git does not see the change in the open")
        return run.code, run.errors(), stage.outcome()[:2]


def encoded_case(role):
    refused = 1, UNAVAILABLE, (["claimed"], [(ATTEMPT, "indeterminate")])
    accepted = 0, "", (["succeeded"], [])

    def case(kit):
        opened = encoded_run(kit, role, "rewrite")
        fixture(opened == refused, f"control: the change in the open ended as {opened}")
        twin = encoded_run(kit, role, "hide")
        require(twin == accepted, f"two ignored files without a changed one ended as {twin}")
        hidden = encoded_run(kit, role, "hide rewrite")
        require(hidden == refused, f"a changed file that Git does not see ended as {hidden}")

    return case


def state_case(state):
    def case(kit):
        with prepared(kit) as stage:
            fixture(Path("/mnt") not in stage.top.parents, "the scratch folder is below /mnt")
            before = created(stage)
            environment = [f"{key}={value}" for key, value in stage.environment().items()]
            command = [
                "sudo", "-n", "/usr/bin/unshare", "--mount", "--propagation", "private",
                "/bin/sh", str(SOURCES / "as_root.sh"), state, str(os.getuid()), str(os.getgid()),
                "/usr/bin/env", "-i", *environment, str(stage.top / "tools/harness"), "run", TASK,
            ]
            run = stage.track(Run(stage, "root", command, dict(os.environ)))
            code = run.wait()
            fixture("fixture:" not in run.errors() and "sudo:" not in run.errors(), run.errors().strip())
            if state == "unchanged":
                require_success(stage, run)
            elif state == "profile":
                pattern = rf"harness: sandbox unavailable: {re.escape(CANNOT)} \(bwrap: [ -~]+\); "
                match = re.match(pattern, run.errors())
                require(match, f"no refusal by the trial{stage.complaint()}")
                detail = match[0].split(" (", 1)[1].rsplit("); ", 1)[0]
                require(len(detail) <= 200, "the detail is longer than 200 characters")
                require_refusal(stage, run, code, f"{CANNOT} ({detail}); {STEPS}", before)
                fixture(bare_trial_works(), "the profile is not loaded again")
            else:
                require_refusal(stage, run, code, STATES[state], before)

    return case


ORDINARY = {
    **{f"t2_{limit} {ENGINE}": timeout_case(limit, ENGINE) for limit in (COMMAND, INACTIVITY, WALL)},
    **{
        f"t2_{limit} {role}": timeout_case(limit, role)
        for role in (INNER, REFERENCE) for limit in (COMMAND, WALL)
    },
    **{f"t3_hidden_child {role}": hidden_case(role) for role in (ENGINE, INNER)},
    "t4_exit_0 engine": ending_case("exit 0", "succeeded", []),
    **{f"t4_exit_{code} engine": ending_case(f"exit {code}", "failed", []) for code in (1, 101, 137)},
    **{
        f"t4_signal_{number} engine": ending_case(f"signal {number}", "claimed", ["indeterminate"])
        for number in (9, 6)
    },
    "t4_control_files engine": files_case,
    **{f"t4_descriptors {role}": descriptors_case(role) for role in (ENGINE, INNER, REFERENCE)},
    "t4_replaced_harness engine": replaced_case,
    "t5_user_copy harness": user_copy_case,
    "t5_crashed_claim harness": crashed_claim_case,
    **{f"t5_wrapper_{mode} harness": wrapper_case(mode) for mode in DETAILS},
    **{f"t6_no_network_no_bus {role}": network_case(role) for role in (ENGINE, INNER, REFERENCE)},
    **{f"t7_links_in_{place} engine": links_case(place) for place in ("worktree", "home")},
    **{f"t7_links_in_tmp {role}": mounts_case(role) for role in (ENGINE, INNER, REFERENCE)},
    "t8_nested_empty_cover harness": nested_case(None),
    "t8_nested_false_cover harness": nested_case("/usr/bin/false"),
    **{
        f"t10_{name} {role}": graded_case(role, *row)
        for name, row in {
            "planted_settings": ("settings", "none", "succeeded", []),
            "planted_home": ("home", "none", "succeeded", []),
            "changed_file": ("settings", "byte", "claimed", ["indeterminate"]),
            "refreshed_index": ("none", "refresh", "succeeded", []),
        }.items()
        for role in (INNER, REFERENCE)
    },
    **{f"t10_encoded_file {role}": encoded_case(role) for role in (INNER, REFERENCE)},
}
DISPOSABLE = {f"t5_script_{state} harness": state_case(state) for state in ("unchanged", *STATES)}
PROFILE = {"t5_script_profile harness": state_case("profile")}


def judged(name, case, kit, strict):
    try:
        case(kit)
        return f"{name}: pass"
    except NotJudged as error:
        return f"{name}: fail: not judged: {error}" if strict else f"{name}: not judged here: {error}"
    except Failure as error:
        return f"{name}: fail: {error}"
    except Invalid as error:
        return f"{name}: invalid: {error}"
    except (OSError, sqlite3.Error, subprocess.SubprocessError, LookupError, ValueError) as error:
        return f"{name}: invalid: {type(error).__name__}: {error}"


def machine_problem(expected):
    if os.getuid() == 0:
        return "the suite runs as an ordinary user"
    if expected is None:
        return None
    seen = restriction()
    if expected == "on":
        if seen != "on":
            return f"the restriction is {seen}"
        mapped = quick(["/usr/bin/unshare", "--user", "--map-current-user", "/usr/bin/true"])
        return "unshare makes a user namespace here" if mapped.returncode == 0 else None
    if seen == "on":
        return "the restriction is on"
    try:
        if not bare_trial_works():
            return "the bare trial does not work"
        if not bare_trial_works((*AS_ROOT, *CAPABLE)):
            return "the bare trial does not work in the outer sandbox"
    except Failure as error:
        return str(error)
    return None


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--disposable", action="store_true")
    parser.add_argument("--restriction", choices=("on", "off"))
    parser.add_argument("--list", action="store_true")
    parser.add_argument("cases", nargs="*")
    options = parser.parse_args()
    cases = ORDINARY
    if options.disposable:
        cases = {**DISPOSABLE, **(PROFILE if restriction() == "on" else {})}
    if options.list:
        print("\n".join(cases))
        return 0
    if options.cases:
        cases = {name: case for name, case in cases.items() if name.split(" ")[0] in options.cases}
    print(f"restriction: {restriction()}", flush=True)
    os.umask(0o077)
    results = []
    problem = machine_problem(options.restriction)
    with tempfile.TemporaryDirectory(prefix="adh-sandbox-") as folder:
        kit = None
        if problem is None:
            try:
                kit = Kit(Path(folder).resolve())
            except (Invalid, OSError, TypeError) as error:
                problem = str(error)
        for name, case in cases.items():
            strict = options.restriction == "off"
            line = f"{name}: invalid: {problem}" if problem else judged(name, case, kit, strict)
            results.append(line)
            print(line.replace("\n", "\\n"), flush=True)
    passed = [line for line in results if line.endswith(": pass") or ": not judged here: " in line]
    return 0 if results and len(passed) == len(results) else 1


if __name__ == "__main__":
    sys.exit(main())
