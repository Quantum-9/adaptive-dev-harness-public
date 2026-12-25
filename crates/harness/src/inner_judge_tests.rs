use super::verdict;
use crate::containment::Ending;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};

#[path = "inner_judge_settings_tests.rs"]
mod settings;

fn judged(case: &str, code: u32, output: &str) -> io::Result<Option<bool>> {
    let name = format!("adh-inner-judge-{case}-{}", std::process::id());
    let path = std::env::temp_dir().join(name);
    let mut file = OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .open(&path)?;
    let written = file.write_all(output.as_bytes());
    let result = verdict(Ending::Exited(code), &mut file).ok();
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
