use super::{Case, Report, TestResult};
use crate::native_acl::tests::change_access;
use crate::reservation::tests::git;
use crate::windows_judge::{Pins, judge};
use std::env;
use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

const EVERYONE: &str = "*S-1-1-0";
const REFUSAL: &str = "Judge scratch must be protected and owner-only.";
const PROBE: &str = r#"
param([string]$Temp)
$ErrorActionPreference = 'Stop'
$sid = [Security.Principal.WindowsIdentity]::GetCurrent().User
$folders = [ordered]@{ argument = $Temp }
foreach ($name in 'HOME', 'USERPROFILE', 'TMP', 'TEMP') {
    $folders[$name] = [Environment]::GetEnvironmentVariable($name)
}
$report = foreach ($name in $folders.Keys) {
    $acl = Get-Acl -LiteralPath $folders[$name]
    $rules = @($acl.GetAccessRules($true, $true, [Security.Principal.SecurityIdentifier]))
    $private = $acl.AreAccessRulesProtected -and
        $acl.GetOwner([Security.Principal.SecurityIdentifier]) -eq $sid -and
        $rules.Count -eq 1 -and $rules[0].IdentityReference -eq $sid -and
        $rules[0].AccessControlType -eq [Security.AccessControl.AccessControlType]::Allow
    "$name=$private"
}
[IO.File]::WriteAllText("$PSScriptRoot\private.txt", ($report -join ' '))
"#;

fn powershell() -> io::Result<PathBuf> {
    let path = env::var_os("PATH").ok_or(io::ErrorKind::NotFound)?;
    let program = env::split_paths(&path)
        .map(|folder| folder.join("pwsh.exe"))
        .find(|program| program.is_absolute() && program.is_file())
        .ok_or(io::ErrorKind::NotFound)?;
    crate::native_boundary::plain_path(&program.canonicalize()?)
}

fn script_with(script: &str, arguments: &[(&str, &Path)]) -> Vec<OsString> {
    let fixed = ["-NoProfile", "-NonInteractive", "-File", script];
    let named = arguments
        .iter()
        .flat_map(|(name, value)| [OsString::from(name), value.into()]);
    fixed.into_iter().map(OsString::from).chain(named).collect()
}

fn for_the_probe(script: &str, _: &Path, _: &Path, temp: &Path) -> io::Result<Vec<OsString>> {
    if !temp.is_dir() {
        return Err(io::ErrorKind::NotFound.into());
    }
    Ok(script_with(script, &[("-Temp", temp)]))
}

fn for_the_sealed_script(
    script: &str,
    workspace: &Path,
    git: &Path,
    temp: &Path,
) -> io::Result<Vec<OsString>> {
    let trusted = Path::new(script).parent().ok_or(io::ErrorKind::NotFound)?;
    let shell = trusted.join("bin").join(super::PROGRAM);
    Ok(script_with(
        script,
        &[
            ("-Workspace", workspace),
            ("-PrivateRoot", temp),
            ("-Snapshot", &trusted.join("snapshot.tar")),
            ("-Git", git),
            ("-Sh", &shell),
            ("-ToolBin", trusted),
            ("-CargoHome", trusted),
            ("-RustupHome", trusted),
            ("-RustToolchain", trusted),
            ("-MsvcToolset", trusted),
            ("-WindowsSdk", trusted),
            ("-WindowsSdkVersion", Path::new("none")),
        ],
    ))
}

type Arguments = fn(&str, &Path, &Path, &Path) -> io::Result<Vec<OsString>>;

fn judged(case: &Case, script: &Path, arguments: Arguments) -> io::Result<bool> {
    let pwsh = powershell()?;
    let pins = Pins {
        pwsh: pwsh.to_str().ok_or(io::ErrorKind::InvalidData)?,
        script: script.to_str().ok_or(io::ErrorKind::InvalidData)?,
        revision: &case.target.base_revision,
        arguments,
    };
    let seed = &case.seed;
    judge(
        &pins,
        &case.target,
        &git()?,
        &seed.home,
        &seed.temp,
        &seed.run,
    )
}

fn sealed_script(case: &Case) -> io::Result<PathBuf> {
    let trusted = case.trusted();
    let script = trusted.join("m0-windows-offline-judge.ps1");
    let source = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/proof/native/m0-windows-offline-judge.ps1");
    fs::copy(source, &script)?;
    fs::write(trusted.join("snapshot.tar"), "")?;
    fs::write(trusted.join("bin/ending"), "silent 1")?;
    for part in ["cache", "index"] {
        fs::create_dir_all(trusted.join("registry").join(part))?;
    }
    Ok(script)
}

fn reached_the_first_gate(case: &Case) -> io::Result<bool> {
    Report::read(&case.trusted().join("bin/report")).map(|report| report.is_some())
}

#[test]
fn the_sealed_script_accepts_the_folder_that_the_judge_gives_it() -> TestResult {
    let case = Case::new("sealed-script", &[])?;
    let script = sealed_script(&case)?;
    let verdict = judged(&case, &script, for_the_sealed_script);
    assert!(
        reached_the_first_gate(&case)?,
        "rule: the scratch folder is protected and owner-only: {verdict:?}"
    );
    Ok(())
}

#[test]
fn control_the_sealed_script_refuses_a_folder_that_others_can_read() -> TestResult {
    let case = Case::new("sealed-control", &[])?;
    let script = sealed_script(&case)?;
    let name = script.to_str().ok_or("script name")?;
    let folder = &case.seed.temp;
    let run = || -> io::Result<(bool, bool)> {
        let output = Command::new(powershell()?)
            .args(for_the_sealed_script(
                name,
                &case.target.path,
                &git()?,
                folder,
            )?)
            .env("NO_COLOR", "1")
            .output()?;
        let refused = String::from_utf8_lossy(&output.stderr).contains(REFUSAL);
        Ok((reached_the_first_gate(&case)?, refused))
    };
    assert_eq!(run()?, (true, false), "control: a private folder");
    change_access(folder, &["/grant", &format!("{EVERYONE}:R")])?;
    assert_eq!(run()?, (false, true), "control: a folder open to others");
    Ok(())
}

#[test]
fn the_home_and_temporary_folders_of_the_judge_are_for_the_owner_only() -> TestResult {
    let case = Case::new("private", &[])?;
    let script = case.trusted().join("probe.ps1");
    fs::write(&script, PROBE)?;
    let verdict = judged(&case, &script, for_the_probe);
    assert_eq!(verdict.map_err(|error| error.to_string()), Ok(true));
    assert_eq!(
        fs::read_to_string(case.trusted().join("private.txt"))?,
        "argument=True HOME=True USERPROFILE=True TMP=True TEMP=True",
        "rule: each folder has a protected list with its owner alone"
    );
    Ok(())
}

#[test]
fn control_the_probe_sees_a_folder_that_others_can_read() -> TestResult {
    let case = Case::new("probe-control", &[])?;
    let script = case.trusted().join("probe.ps1");
    fs::write(&script, PROBE)?;
    let name = script.to_str().ok_or("script name")?;
    let folder = &case.seed.temp;
    let run = || -> io::Result<String> {
        let mut command = Command::new(powershell()?);
        command.args(for_the_probe(name, folder, folder, folder)?);
        for variable in ["HOME", "USERPROFILE", "TMP", "TEMP"] {
            command.env(variable, folder);
        }
        command.output()?;
        fs::read_to_string(case.trusted().join("private.txt"))
    };
    let private = run()?;
    assert_eq!(private.matches("True").count(), 5, "control: {private}");
    change_access(folder, &["/grant", &format!("{EVERYONE}:R")])?;
    let open = run()?;
    assert_eq!(open.matches("False").count(), 5, "control: {open}");
    Ok(())
}
