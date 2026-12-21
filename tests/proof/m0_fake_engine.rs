use std::env;
use std::fs::OpenOptions;
use std::io::{self, Write};
use std::path::Path;

const TASK: &str = "offline acceptance task";

fn main() -> io::Result<()> {
    let mut arguments = env::args_os().skip(1);
    match (arguments.next(), arguments.next()) {
        (Some(argument), None) if argument == "--m0-fixture-self-check" => {
            writeln!(io::stdout().lock(), "m0-fake-engine:self-check:ok")
        }
        (Some(argument), None) if argument == TASK => {
            let executable = env::current_exe()?;
            let positive_root = executable
                .parent()
                .filter(|bin| bin.ends_with("bin"))
                .and_then(Path::parent)
                .filter(|root| root.ends_with("positive"))
                .ok_or_else(|| io::Error::other("fake engine is outside its positive bin"))?;
            let mut witness = OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(positive_root.join("task.witness"))?;
            write!(witness, "1\0{TASK}\0")
        }
        _ => Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "fake engine expected the self-check or the single synthetic task",
        )),
    }
}
