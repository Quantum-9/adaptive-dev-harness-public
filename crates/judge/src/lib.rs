pub mod audit;
mod cover;
pub mod events;
mod hash;
pub mod history;
pub mod identity;
mod json;
pub mod mutants;
pub mod owners;
pub mod red;
pub mod scan;
mod shell;

pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

pub fn run(args: &[String]) -> Result<u8> {
    let (command, rest) = args.split_first().ok_or("expected a command")?;
    match command.as_str() {
        "audit" => audit::run(rest),
        "red-first" => red::run(rest),
        "mutants" => mutants::run(rest),
        "mutants-diff" => mutants::diff(rest),
        _ => Err(format!("unknown check {command}").into()),
    }
}
