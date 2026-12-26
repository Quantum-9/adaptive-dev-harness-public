use super::{FORMAT_REJECTION, Scratch};
use crate::containment::Ending;
use crate::reference_judge::verdict;
use std::fs;
use std::io;

const KILL: i32 = 9;
const ABORT: i32 = 6;

#[test]
fn a_judge_that_did_not_end_with_code_one_gives_no_verdict() -> io::Result<()> {
    let scratch = Scratch::new("ending")?;
    let log = scratch.dir.join("judge-output.log");
    fs::write(&log, FORMAT_REJECTION)?;
    assert_eq!(
        verdict(Ending::Exited(1), &log).ok(),
        Some(false),
        "control: exit code 1 with this output is a rejection"
    );
    for (ending, status) in [
        ("exit 137", Ending::Exited(137)),
        ("exit 134", Ending::Exited(134)),
        ("exit 101", Ending::Exited(101)),
        ("signal 9", Ending::Killed(KILL)),
        ("signal 6", Ending::Killed(ABORT)),
    ] {
        assert_eq!(
            verdict(status, &log).ok(),
            None,
            "rule: {ending} is inconclusive, whatever the output holds"
        );
    }
    Ok(())
}
