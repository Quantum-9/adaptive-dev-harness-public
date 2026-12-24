use super::verdict;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::process::ExitStatus;

#[path = "inner_judge_settings_tests.rs"]
mod settings;

#[cfg(windows)]
fn exited(code: u8) -> ExitStatus {
    use std::os::windows::process::ExitStatusExt;
    ExitStatus::from_raw(u32::from(code))
}

#[cfg(unix)]
fn exited(code: u8) -> ExitStatus {
    use std::os::unix::process::ExitStatusExt;
    ExitStatus::from_raw(i32::from(code) << 8)
}

fn judged(case: &str, code: u8, output: &str) -> io::Result<Option<bool>> {
    let name = format!("adh-inner-judge-{case}-{}", std::process::id());
    let path = std::env::temp_dir().join(name);
    let mut file = OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .open(&path)?;
    let written = file.write_all(output.as_bytes());
    let result = verdict(exited(code), &mut file).ok();
    drop(file);
    fs::remove_file(path)?;
    written.map(|()| result)
}

#[test]
fn only_a_conclusive_formatter_result_is_a_verdict() -> io::Result<()> {
    let diff = "Diff in src/lib.rs:1:\n-a\n+b\n";
    for (case, code, output, expected) in [
        ("clean", 0, "", Some(true)),
        ("diff", 1, diff, Some(false)),
        ("silent", 1, "", None),
        ("syntax", 1, "error: expected item\n", None),
        ("mention", 1, "error: no Diff in sight\n", None),
        ("crash", 101, diff, None),
        ("usage", 2, "", None),
    ] {
        assert_eq!(judged(case, code, output)?, expected, "{case}");
    }
    Ok(())
}
