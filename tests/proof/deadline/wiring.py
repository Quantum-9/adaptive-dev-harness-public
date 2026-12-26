import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

WINDOWS = sys.platform == "win32"
SUFFIX = ".exe" if WINDOWS else ""
ROOT = Path(__file__).resolve().parents[3]
DRIVER = Path("tests", "proof", "deadline", "run.py")
TOOLCHAIN = Path("rust-toolchain.toml")
WORKFLOW = ROOT / ".github" / "workflows" / "ci.yml"
CONDITION = "github.event_name != 'schedule' && (runner.os == 'Linux' || runner.os == 'Windows')"
DEADLINE_RUN = re.compile(r"\s*(-\s+)?run:\s*(['\"]?)just deadline\2\s*")
TOOLS = ("rustc", "rustfmt", "cargo", "git", *(("pwsh",) if WINDOWS else ()))
OPTIONS = ("workspace", "scratch", *TOOLS)
STAGES = ("proposal-commit", "proposal-returned", "decided", "attested")
ORDINARY = (
    ("blocked-git", "ordinary"), ("final-write", "ordinary"), ("control", "ordinary"),
    ("engine-entry-crash", "ordinary"), ("recovery-bare-success", "synthetic-recovery"),
    ("engine-write", "ordinary"), ("judge-write", "ordinary"),
    ("judge-abort", "ordinary"), ("judge-exit-101", "ordinary"),
    ("judge-exit-1", "ordinary"), ("judge-exit-1-text", "ordinary"),
    ("rustfmt-unparsable", "ordinary"), ("rustfmt-not-utf8", "ordinary"),
)
GATES = {
    0: "GATE COMPLETE", 1: "GATE FAILED", 2: "GATE INVALID",
    3: "GATE INCOMPLETE: partial proof, 1 gaps remain",
}
MARK = "recording-driver: stderr forwarded"
TEMP_KEYS = ("TMPDIR", "TEMP", "TMP", "RUNNER_TEMP")
SKIPPED = {".git", "target", "__pycache__"}
LIMIT = 600
DRIVER_BODY = r'''
import json, os, stat, sys
record = {"argv": sys.argv, "executable": sys.executable, "cwd": os.getcwd(), "major": sys.version_info[0]}
if "--scratch" in sys.argv[:-1]:
    scratch = sys.argv[sys.argv.index("--scratch") + 1]
    try:
        info = os.lstat(scratch)
        record["scratch"] = {
            "real": os.path.realpath(scratch),
            "mode": stat.S_IMODE(info.st_mode),
            "directory": stat.S_ISDIR(info.st_mode),
            "link": stat.S_ISLNK(info.st_mode),
            "reparse": bool(getattr(info, "st_file_attributes", 0) & 0x400),
            "owned": not hasattr(os, "getuid") or info.st_uid == os.getuid(),
            "entries": sorted(os.listdir(scratch)),
        }
    except OSError as error:
        record["scratch"] = {"error": type(error).__name__}
try:
    record["parent"] = os.path.realpath(os.readlink(f"/proc/{os.getppid()}/exe"))
except OSError:
    record["parent"] = None
with open(RECORD, "a", encoding="utf-8") as log:
    log.write(json.dumps(record) + "\n")
sys.stdout.write(OUTPUT)
sys.stdout.flush()
sys.stderr.write(MARK + "\n")
sys.exit(CODE)
'''
results = []


def check(label, passed):
    results.append((label, bool(passed)))
    return bool(passed)


def canonical(path):
    return os.path.normcase(os.path.realpath(path))


def same(left, right):
    return canonical(left) == canonical(right)


def inside(path, parent):
    return Path(canonical(path)).is_relative_to(Path(canonical(parent)))


def indent(line):
    return len(line) - len(line.lstrip(" "))


def meaningful(lines):
    return [line for line in lines if line.strip() and not line.lstrip().startswith("#")]


def block(lines, start):
    base = indent(lines[start])
    end = start + 1
    while end < len(lines) and (
        indent(lines[end]) > base or (indent(lines[end]) == base and lines[end].lstrip().startswith("- "))
    ):
        end += 1
    return lines[start:end]


def child(lines, key):
    body = meaningful(lines[1:])
    if not body:
        return None
    level = min(indent(line) for line in body)
    for index, line in enumerate(body):
        name = line.strip().split(":", 1)[0].strip("'\"")
        if indent(line) == level and name == key and ":" in line:
            return block(body, index)
    return None


def unquote(value):
    value = value.strip()
    if len(value) >= 2 and value[0] == value[-1] and value[0] in "'\"":
        value = value[1:-1]
    if value.startswith("${{") and value.endswith("}}"):
        value = value[3:-2].strip()
    return value


def steps(lines):
    body = meaningful(lines[1:])
    if not body:
        return []
    level = min(indent(line) for line in body)
    parsed = []
    for line in body:
        text = line.strip()
        if indent(line) == level and text.startswith("- "):
            parsed.append({})
            text = text[2:]
        elif not parsed or indent(line) != level + 2:
            continue
        match = re.fullmatch(r"([A-Za-z_-]+):\s*(.*)", text)
        if match:
            parsed[-1][match[1]] = unquote(match[2])
    return parsed


def verify_workflow():
    if not check("workflow .github/workflows/ci.yml exists", WORKFLOW.is_file()):
        return
    lines = ["workflow:", *WORKFLOW.read_text(encoding="utf-8").splitlines()]
    check(
        "workflow has exactly one `just deadline` step",
        sum(DEADLINE_RUN.fullmatch(line) is not None for line in lines) == 1,
    )
    triggers = child(lines, "on") or child(lines, "true") or []
    text = "\n".join(triggers)
    push = child(triggers, "push") or []
    check(
        "workflow runs on every pull request and push to main",
        re.search(r"\bpull_request\b", text) and re.search(r"\bpush\b", text)
        and ("branches" not in "\n".join(push) or re.search(r"\bmain\b", "\n".join(push))),
    )
    job = child(child(lines, "jobs") or [], "ci")
    if not check("workflow has the existing `ci` job", job):
        return
    matrix = "\n".join(job).lower()
    check("ci matrix includes Linux and Windows runners", "ubuntu" in matrix and "windows" in matrix)
    listed = steps(child(job, "steps") or [])
    runs = [step.get("run") for step in listed]
    if not check("ci job has exactly one `just ci` step", runs.count("just ci") == 1):
        return
    after = listed[runs.index("just ci") + 1:]
    step = after[0] if after else {}
    check("`just deadline` is the step right after `just ci`", step.get("run") == "just deadline")
    check("`just deadline` step selects event and OS exactly", step.get("if") == CONDITION)
    check("`just deadline` step is required", "continue-on-error" not in step)


def gate_output(code):
    lines = []
    if code == 0:
        lines += [f"PASS {name} [{kind}]" for name, kind in ORDINARY]
        lines += [f"PASS crash-{index + 1:03} [{STAGES[index % 4]}]" for index in range(100)]
        lines.append("KILLS " + json.dumps(dict.fromkeys(STAGES, 25)))
        lines.append("COVERED 113/113 selected fixtures passed")
    lines.append(GATES[code])
    return "".join(line + "\n" for line in lines)


def install_driver(copy, record, code):
    header = f"RECORD = {str(record)!r}\nOUTPUT = {gate_output(code)!r}\nMARK = {MARK!r}\nCODE = {code}\n"
    (copy / DRIVER).write_text(header + DRIVER_BODY, encoding="utf-8")


def environment(base):
    env = {
        key: value for key, value in os.environ.items()
        if not key.upper().startswith(("JUST_", "ADH_", "RUSTUP_TOOLCHAIN"))
    }
    env.update(dict.fromkeys(TEMP_KEYS, str(base)))
    return env


def run_recipe(just, copy, base, record, code):
    install_driver(copy, record, code)
    try:
        result = subprocess.run(
            [just, "deadline"], cwd=copy, env=environment(base), stdin=subprocess.DEVNULL,
            capture_output=True, text=True, errors="replace", timeout=LIMIT,
        )
    except subprocess.TimeoutExpired:
        return None, []
    records = []
    if record.is_file():
        records = [json.loads(line) for line in record.read_text(encoding="utf-8").splitlines()]
    if result.returncode != code:
        tail = (result.stdout + result.stderr).splitlines()[-20:]
        print(f"  just deadline (driver {code}) exited {result.returncode}:", *tail, sep="\n    ")
    return result, records


def version(path, cwd):
    env = {key: value for key, value in os.environ.items() if key.upper() != "RUSTUP_TOOLCHAIN"}
    try:
        result = subprocess.run(
            [str(path), "--version"], cwd=cwd, env=env, stdin=subprocess.DEVNULL,
            capture_output=True, text=True, errors="replace", timeout=60,
        )
    except (OSError, subprocess.TimeoutExpired):
        return ""
    return result.stdout if result.returncode == 0 else ""


def verify_tools(paths, neutral):
    pinned = re.search(r'^channel\s*=\s*"([^"]+)"', (ROOT / TOOLCHAIN).read_text(encoding="utf-8"), re.M)
    channel = pinned[1] if pinned else "unpinned"
    check("rustc is the pinned toolchain", version(paths["rustc"], neutral).startswith(f"rustc {channel} "))
    check("cargo is the pinned toolchain", version(paths["cargo"], neutral).startswith(f"cargo {channel} "))
    check("rustfmt is real Rustfmt", version(paths["rustfmt"], neutral).startswith("rustfmt "))
    check("git is real Git", version(paths["git"], neutral).startswith("git version "))
    if WINDOWS:
        check("pwsh is native PowerShell 7", version(paths["pwsh"], neutral).startswith("PowerShell 7."))


def verify_invocation(label, copy, base, records):
    if not check(f"{label}: driver launched exactly once", len(records) == 1):
        return None
    record = records[0]
    argv = record["argv"]
    check(f"{label}: launches the checkout driver", same(Path(record["cwd"], argv[0]), copy / DRIVER))
    exact = argv[1::2] == [f"--{name}" for name in OPTIONS] and len(argv) == 1 + 2 * len(OPTIONS)
    if not check(f"{label}: exactly the contract arguments in order", exact):
        print(f"  {label} argv: {argv[1:]}")
        return None
    paths = dict(zip(OPTIONS, map(Path, argv[2::2])))
    check(f"{label}: absolute native paths", all(path.is_absolute() for path in paths.values()))
    check(f"{label}: workspace is the checkout root", same(paths["workspace"], copy))
    check(
        f"{label}: driver runs with installed Python 3 as the launcher",
        Path(record["executable"]).is_absolute() and record["major"] == 3
        and (WINDOWS or record["parent"] == os.path.realpath(record["executable"])),
    )
    scratch, info = paths["scratch"], record.get("scratch", {})
    check(f"{label}: scratch canonical", info.get("real") is not None and canonical(info["real"]) == os.path.normcase(scratch))
    check(f"{label}: scratch fresh under temporary storage", inside(scratch, base) and not same(scratch, base))
    check(f"{label}: scratch outside the checkout", not inside(scratch, copy) and not inside(scratch, ROOT))
    check(
        f"{label}: scratch is a new empty real directory",
        (info.get("directory"), info.get("link"), info.get("reparse"), info.get("entries")) == (True, False, False, []),
    )
    if not WINDOWS:
        check(f"{label}: scratch owned with mode 0700", (info.get("mode"), info.get("owned")) == (0o700, True))
    for tool in TOOLS:
        path = paths[tool]
        check(
            f"{label}: {tool} is a native executable outside checkout and scratch",
            path.name.lower() == tool + SUFFIX and path.is_file() and os.access(path, os.X_OK)
            and not any(inside(path, area) for area in (copy, ROOT, base)),
        )
    check(
        f"{label}: Rust tools come from one toolchain",
        same(paths["rustc"].parent, paths["rustfmt"].parent) and same(paths["rustc"].parent, paths["cargo"].parent),
    )
    return paths


def propagation(just, copy, work, code):
    label = f"driver exit {code}"
    base = work / f"temp-{code}"
    base.mkdir(mode=0o700)
    before = base.stat()
    result, records = run_recipe(just, copy, base, work / f"record-{code}.jsonl", code)
    if not check(f"{label}: recipe finished within {LIMIT} s", result is not None):
        return None
    after = base.stat()
    check(f"{label}: temporary parent unchanged", (before.st_mode, before.st_uid) == (after.st_mode, after.st_uid))
    check(f"{label}: recipe exit propagated", result.returncode == code)
    output = result.stdout + result.stderr
    check(f"{label}: driver output forwarded", GATES[code] in output and MARK in output)
    return verify_invocation(label, copy, base, records)


def setup_failure(just, copy, work, label, base):
    result, records = run_recipe(just, copy, base, work / f"record-{label}.jsonl", 0)
    if not check(f"setup failure ({label}): recipe finished within {LIMIT} s", result is not None):
        return
    check(f"setup failure ({label}): recipe fails", result.returncode != 0)
    check(f"setup failure ({label}): driver never launched", records == [])


def tree_state(root):
    state = {}
    for directory, names, files in os.walk(root):
        skipped = SKIPPED if Path(directory) == root else {"__pycache__"}
        names[:] = [name for name in names if name not in skipped]
        for name in files:
            info = Path(directory, name).lstat()
            state[os.path.relpath(Path(directory, name), root)] = (info.st_size, info.st_mtime_ns)
    return state


def orchestrate(just, work):
    copy = work / "checkout"
    shutil.copytree(
        ROOT, copy, symlinks=True,
        ignore=lambda directory, names: [
            name for name in names if name in (SKIPPED if Path(directory) == ROOT else {"__pycache__"})
        ],
    )
    neutral = work / "neutral"
    neutral.mkdir(mode=0o700)
    paths = None
    for code in (0, 1, 2, 3):
        found = propagation(just, copy, work, code)
        paths = paths or found
    if paths:
        verify_tools(paths, neutral)
    inner = copy / "temp-inside-checkout"
    inner.mkdir(mode=0o700)
    setup_failure(just, copy, work, "temporary storage inside the checkout", inner)
    shutil.rmtree(inner, ignore_errors=True)
    pin = copy / TOOLCHAIN
    original = pin.read_text(encoding="utf-8")
    pin.write_text(re.sub(r'(?m)^channel\s*=.*$', 'channel = "adh-absent-toolchain"', original), encoding="utf-8")
    base = work / "temp-absent-toolchain"
    base.mkdir(mode=0o700)
    setup_failure(just, copy, work, "pinned toolchain unavailable", base)
    pin.write_text(original, encoding="utf-8")


def main():
    if sys.platform not in ("win32", "linux"):
        print("SETUP only native Windows and Linux are supported")
        return 2
    just = shutil.which("just")
    if just is None:
        print("SETUP just is not installed")
        return 2
    checkout = tree_state(ROOT)
    verify_workflow()
    work = Path(tempfile.mkdtemp(prefix="adh-deadline-wiring-")).resolve()
    try:
        orchestrate(just, work)
    finally:
        shutil.rmtree(work, ignore_errors=True)
    check("checkout unchanged by the run", tree_state(ROOT) == checkout)
    for label, passed in results:
        print(f"{'ok  ' if passed else 'FAIL'} {label}")
    failed = sum(not passed for _, passed in results)
    print(f"WIRING {'FAILED' if failed else 'PASSED'}: {len(results) - failed}/{len(results)} checks")
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
