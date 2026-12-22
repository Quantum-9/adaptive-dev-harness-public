use std::env;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::Path;
use std::process;
use std::thread;
use std::time::{Duration, Instant};

const TASK: &str = "deadline check";
const GREEN: &[u8] = b"\nconst _ADH_WORKTREE_WITNESS: bool = true;\n";
const UNFORMATTED: &[u8] = b"\nconst _ADH_WORKTREE_WITNESS:bool=true;\n";
const FAILURE_CODE: i32 = 7;
const CASE: &str = env!("ADH_PROOF_CASE");
const POSITIVE: &str = env!("ADH_PROOF_POSITIVE");
const BARRIER: &str = env!("ADH_PROOF_BARRIER");
const HOLD_LIMIT: Duration = Duration::from_secs(10);

fn main() -> io::Result<()> {
    let mut arguments = env::args_os().skip(1);
    match (arguments.next(), arguments.next()) {
        (Some(argument), None) if argument == "--m0-fixture-self-check" => {
            writeln!(io::stdout().lock(), "m0-fake-engine:self-check:ok")
        }
        (Some(argument), None) if argument == TASK => run(Path::new(POSITIVE)),
        _ => Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "expected the self-check or the single deadline task",
        )),
    }
}

fn run(positive: &Path) -> io::Result<()> {
    OpenOptions::new()
        .create(true)
        .append(true)
        .open(positive.join("engine.launches"))?
        .write_all(b"launch\n")?;
    enter(Path::new(BARRIER))?;
    let worktree = positive.join("worktree").canonicalize()?;
    if env::current_dir()?.canonicalize()? != worktree {
        return Err(io::Error::other("engine is outside the managed worktree"));
    }
    match CASE {
        "engine-write" => {}
        "judge-write" => edit(&worktree, UNFORMATTED)?,
        _ => edit(&worktree, GREEN)?,
    }
    let mut witness = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(positive.join("task.witness"))?;
    witness.write_all(format!("1\0{TASK}\0").as_bytes())?;
    witness.sync_all()?;
    if CASE == "engine-write" {
        process::exit(FAILURE_CODE);
    }
    Ok(())
}

fn edit(worktree: &Path, change: &[u8]) -> io::Result<()> {
    let mut candidate = OpenOptions::new()
        .append(true)
        .open(worktree.join("src/lib.rs"))?;
    candidate.write_all(change)?;
    candidate.sync_all()
}

fn enter(barrier: &Path) -> io::Result<()> {
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(barrier.join("engine.claimed"))?;
    let partial = barrier.join("engine.entered.partial");
    fs::write(&partial, format!("{}\n", process::id()))?;
    fs::rename(partial, barrier.join("engine.entered"))?;
    let start = Instant::now();
    while !barrier.join("engine.release").exists() {
        if barrier.join("abort").exists() {
            return Err(io::Error::other("driver aborted the Engine barrier"));
        }
        if start.elapsed() >= HOLD_LIMIT {
            return Err(io::Error::other("Engine barrier hold expired"));
        }
        thread::sleep(Duration::from_millis(5));
    }
    Ok(())
}
