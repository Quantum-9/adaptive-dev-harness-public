param(
    [Parameter(Mandatory)][string]$Controller,
    [Parameter(Mandatory)][string]$Git,
    [Parameter(Mandatory)][string]$Positive
)
$ErrorActionPreference = 'Stop'
if (-not $IsWindows) { throw 'Native Windows only' }
function Require([bool]$Condition, [string]$Reason) {
    if (-not $Condition) { throw "M0_WINDOWS_ADMISSION_ORACLE_FAILED: $Reason" }
}
function Run-Local([string]$Exe, [string[]]$Operands, [string]$WorkingDir) {
    $options = [Diagnostics.ProcessStartInfo]::new($Exe)
    $options.UseShellExecute = $false
    $options.CreateNoWindow = $true
    $options.RedirectStandardOutput = $true
    $options.RedirectStandardError = $true
    $options.WorkingDirectory = $WorkingDir
    $options.Environment.Clear()
    $options.Environment['SystemRoot'] = $env:SystemRoot
    $options.Environment['WINDIR'] = $env:SystemRoot
    $options.Environment['HOME'] = Join-Path $Positive 'home'
    $options.Environment['USERPROFILE'] = Join-Path $Positive 'home'
    $options.Environment['TEMP'] = Join-Path $Positive 'tmp'
    $options.Environment['TMP'] = Join-Path $Positive 'tmp'
    $options.Environment['GIT_CONFIG_GLOBAL'] = Join-Path $Positive 'home\m0-test.gitconfig'
    $options.Environment['GIT_CONFIG_NOSYSTEM'] = '1'
    $options.Environment['GIT_TERMINAL_PROMPT'] = '0'
    foreach ($arg in $Operands) { $options.ArgumentList.Add($arg) }
    $child = [Diagnostics.Process]::Start($options)
    try {
        $outTask = $child.StandardOutput.ReadToEndAsync()
        $errTask = $child.StandardError.ReadToEndAsync()
        if (-not $child.WaitForExit(30000)) {
            $child.Kill($true)
            throw 'M0_WINDOWS_ADMISSION_ORACLE_FAILED: command did not terminate'
        }
        [pscustomobject]@{ Exit = $child.ExitCode; Out = $outTask.Result; Err = $errTask.Result }
    } finally {
        $child.Dispose()
    }
}
foreach ($p in @($Controller, $Git, $Positive)) {
    Require ([IO.Path]::IsPathFullyQualified($p)) 'absolute input path required'
    Require (-not ((Get-Item -LiteralPath $p).Attributes -band [IO.FileAttributes]::ReparsePoint)) 'input is redirected'
}
Require ((Split-Path $Positive -Leaf) -ceq 'positive') 'wrong fixture spelling'
Require (([IO.DriveInfo]::new([IO.Path]::GetPathRoot($Positive))).DriveFormat -ceq 'NTFS') 'native NTFS required'
$sid = [Security.Principal.WindowsIdentity]::GetCurrent().User
$acl = Get-Acl -LiteralPath $Positive
$rules = @($acl.GetAccessRules($true, $true, [Security.Principal.SecurityIdentifier]))
Require ($acl.AreAccessRulesProtected -and $acl.GetOwner([Security.Principal.SecurityIdentifier]).Value -ceq $sid.Value) 'wrong fixture owner or inherited root ACL'
Require ($rules.Count -eq 1 -and $rules[0].IdentityReference.Value -ceq $sid.Value -and -not $rules[0].IsInherited -and $rules[0].AccessControlType -eq 'Allow') 'root DACL is not explicitly owner-only'
$repo = Join-Path $Positive 'repo'
$engine = Join-Path $Positive 'bin\m0-fake-engine.exe'
$worktree = Join-Path $Positive 'worktree'
$witness = Join-Path $Positive 'task.witness'
$effects = @('task.witness', 'attempt.reserved', 'attempts.sqlite3', 'worktree')
foreach ($name in $effects) {
    Require (-not (Test-Path -LiteralPath (Join-Path $Positive $name))) "fixture not fresh: $name"
}
function Git-Ok([string[]]$ArgsToGit, [string]$At) {
    $result = Run-Local $Git $ArgsToGit $At
    Require ($result.Exit -eq 0) "Git failed: $($result.Err)"
    $result.Out
}
$head = (Git-Ok @('rev-parse','--verify','HEAD^{commit}') $repo).Trim()
Require ($head -match '^[a-f0-9]{40,64}$') 'fixture lacks real seed commit'
Require ((Git-Ok @('status','--porcelain=v1') $repo) -ceq '') 'fixture seed is not clean'
Require ((Git-Ok @('remote') $repo) -ceq '') 'fixture seed must have no remotes'
$self = Run-Local $engine @('--m0-fixture-self-check') $repo
Require ($self.Exit -eq 0 -and $self.Out.TrimEnd() -ceq 'm0-fake-engine:self-check:ok' -and $self.Err -ceq '') 'inert fixture self-check failed'
Require (-not (Test-Path -LiteralPath $witness)) 'self-check produced task witness'
$bare = Run-Local $Controller @() $repo
Require ($bare.Exit -eq 0 -and $bare.Out -ceq '' -and $bare.Err -ceq '') 'baseline bare CLI smoke failed'
$result = Run-Local $Controller @('run', 'offline acceptance task') $repo
$afterHead = (Git-Ok @('rev-parse','--verify','HEAD^{commit}') $repo).Trim()
Require ($head -ceq $afterHead -and (Git-Ok @('status','--porcelain=v1') $repo) -ceq '') 'controller mutated the seed'
if ($result.Exit -ne 0 -and -not (Test-Path -LiteralPath $witness)) {
    $created = @($effects | Where-Object { Test-Path -LiteralPath (Join-Path $Positive $_) })
    Require (($created.Count -eq 0) -and $result.Exit -eq 1 -and $result.Err.TrimEnd() -ceq 'harness: execution unavailable') "unexpected failure or partial admission ($($result.Exit), $($result.Err.TrimEnd()), effects: $created)"
    throw 'M0_WINDOWS_ADMISSION_MISSING: valid NTFS seed and inert self-check passed, actual controller refused without a dispatch witness'
}
Require ($result.Exit -eq 0) "controller returned $($result.Exit): $($result.Err)"
Require (Test-Path -LiteralPath $witness -PathType Leaf) 'inert launch witness missing'
$actual = [Convert]::ToHexString([IO.File]::ReadAllBytes($witness))
$expected = [Convert]::ToHexString([Text.Encoding]::ASCII.GetBytes("1$([char]0)offline acceptance task$([char]0)"))
Require ($actual -ceq $expected) 'wrong inert argument witness'
Require (Test-Path -LiteralPath (Join-Path $Positive 'attempts.sqlite3') -PathType Leaf) 'durable DB absent'
$workHead = (Git-Ok @('rev-parse','--verify','HEAD^{commit}') $worktree).Trim()
$common = (Git-Ok @('rev-parse','--path-format=absolute','--git-common-dir') $worktree).Trim()
Require ($head -ceq $workHead -and [IO.Path]::GetFullPath($common) -ieq (Join-Path $repo '.git')) 'linked worktree does not match seed'
Move-Item -LiteralPath $witness -Destination (Join-Path $Positive 'first.task.witness')
$replay = Run-Local $Controller @('run', 'offline acceptance task') $repo
Require ($replay.Exit -ne 0 -and -not (Test-Path -LiteralPath $witness)) 'completed reservation relaunched'
'PASS M0_WINDOWS_ADMISSION: protected native seed admitted; exact inert witness, real linked worktree and durable DB; completed attempt refused replay.'
