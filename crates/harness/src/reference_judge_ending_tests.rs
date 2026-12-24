use super::{FORMAT_REJECTION, Scratch};
use crate::reference_judge::verdict;
use std::fs;
use std::io;
use std::os::unix::process::ExitStatusExt;
use std::process::ExitStatus;

const KILL: i32 = 9;
const ABORT: i32 = 6;

fn exited(code: i32) -> ExitStatus {
    ExitStatus::from_raw(code << 8)
}

#[test]
fn a_judge_that_did_not_end_with_code_one_gives_no_verdict() -> io::Result<()> {
    let scratch = Scratch::new("ending")?;
    let log = scratch.dir.join("judge-output.log");
    fs::write(&log, FORMAT_REJECTION)?;
    assert_eq!(
        verdict(exited(1), &log).ok(),
        Some(false),
        "control: exit code 1 with this output is a rejection"
    );
    for (ending, status) in [
        ("exit 137", exited(137)),
        ("exit 134", exited(134)),
        ("exit 101", exited(101)),
        ("signal 9", ExitStatus::from_raw(KILL)),
        ("signal 6", ExitStatus::from_raw(ABORT)),
    ] {
        assert_eq!(
            verdict(status, &log).ok(),
            None,
            "rule: {ending} is inconclusive, whatever the output holds"
        );
    }
    Ok(())
}
