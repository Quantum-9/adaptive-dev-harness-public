use std::env;
use std::fs::OpenOptions;
use std::io::{self, Write};
use std::path::Path;
use std::process;

const CASE: &str = env!("ADH_PROOF_CASE");
const BARRIER: &str = env!("ADH_PROOF_BARRIER");

fn main() -> io::Result<()> {
    let launch: &[u8] = if env::args_os().any(|argument| argument == "--check") {
        b"check\n"
    } else {
        b"other\n"
    };
    OpenOptions::new()
        .create(true)
        .append(true)
        .open(Path::new(BARRIER).join("judge.launches"))?
        .write_all(launch)?;
    match CASE {
        "judge-abort" => process::abort(),
        "judge-exit-101" => process::exit(101),
        "judge-exit-1" => process::exit(1),
        "judge-exit-1-text" => {
            let mut output = io::stdout().lock();
            output.write_all(b"the check did not finish\n")?;
            output.flush()?;
            process::exit(1)
        }
        _ => Err(io::Error::other("this case has no Judge stand-in")),
    }
}
