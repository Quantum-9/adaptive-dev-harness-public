use std::process::Command;

#[test]
fn binary_runs_silently_and_exits_zero() -> Result<(), std::io::Error> {
    let output = Command::new(env!("CARGO_BIN_EXE_harness")).output()?;
    assert_eq!(
        (output.status.code(), output.stdout, output.stderr),
        (Some(0), Vec::new(), Vec::new())
    );
    Ok(())
}
