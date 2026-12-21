use std::env;
use std::fs::OpenOptions;
use std::io::{self, Write};
use std::path::Path;

const TASK: &str = "deadline check";
const GREEN: &[u8] = b"\nconst _ADH_WORKTREE_WITNESS: bool = true;\n";
const POSITIVE: &str = env!("ADH_PROOF_POSITIVE");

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
    let worktree = positive.join("worktree").canonicalize()?;
    if env::current_dir()?.canonicalize()? != worktree {
        return Err(io::Error::other("engine is outside the managed worktree"));
    }
    let mut candidate = OpenOptions::new()
        .append(true)
        .open(worktree.join("src/lib.rs"))?;
    candidate.write_all(GREEN)?;
    candidate.sync_all()?;
    let mut witness = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(positive.join("task.witness"))?;
    witness.write_all(format!("1\0{TASK}\0").as_bytes())?;
    witness.sync_all()
}
