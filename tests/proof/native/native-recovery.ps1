param(
    [Parameter(Mandatory)][string]$Controller,
    [Parameter(Mandatory)][string]$Git,
    [Parameter(Mandatory)][string]$Positive,
    [Parameter(Mandatory)][ValidateSet('Timeout','Crash')][string]$Case
)
$ErrorActionPreference = 'Stop'
if (-not $IsWindows) { throw 'Native Windows only' }
function Require([bool]$Condition, [string]$Reason) {
    if (-not $Condition) { throw "M0_WINDOWS_RECOVERY_ORACLE_FAILED: $Reason" }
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
function Begin-Local([string]$Exe, [string[]]$Operands, [string]$WorkingDir) {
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
    $child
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

function Observe-Claim {
    $result = Run-Local $engine @('--m0-observe-durable-state') $repo
    Require ($result.Exit -eq 0) "read-only SQLite observer failed: $($result.Err)"
    $result.Out.TrimEnd()
}
function Is-Unlocked([string]$Path) {
    Require (Test-Path -LiteralPath $Path -PathType Leaf) "missing lock witness $Path"
    try {
        $lock = [IO.File]::Open($Path,[IO.FileMode]::Open,[IO.FileAccess]::Read,[IO.FileShare]::None)
        $lock.Dispose()
        $true
    } catch {
        $cause = $_.Exception
        while ($null -ne $cause.InnerException) { $cause = $cause.InnerException }
        if (($cause.HResult -band 0xffff) -ne 32) { throw }
        $false
    }
}
$entry = Join-Path $Positive 'entries'
$parentLock = Join-Path $Positive 'parent.lock'
$childLock = Join-Path $Positive 'child.lock'
$parentReady = Join-Path $Positive 'parent.ready'
$childReady = Join-Path $Positive 'child.ready'
foreach ($name in @('entries','parent.lock','child.lock','parent.ready','child.ready','attempts.sqlite3','attempt.reserved','worktree')) {
    Require (-not (Test-Path -LiteralPath (Join-Path $Positive $name))) "fixture not fresh: $name"
}
$head = Run-Local $Git @('rev-parse','--verify','HEAD^{commit}') $repo
$status = Run-Local $Git @('status','--porcelain=v1') $repo
$remotes = Run-Local $Git @('remote') $repo
Require ($head.Exit -eq 0 -and $head.Out.Trim() -match '^[a-f0-9]{40,64}$') 'real committed seed required'
Require ($status.Exit -eq 0 -and $status.Out -ceq '' -and $remotes.Exit -eq 0 -and $remotes.Out -ceq '') 'seed must be clean with no remotes'
$self = Run-Local $engine @('--m0-fixture-self-check') $repo
Require ($self.Exit -eq 0 -and $self.Out.TrimEnd() -ceq 'm0-fake-engine:self-check:ok') 'inert fixture self-check failed'
$clock = [Diagnostics.Stopwatch]::StartNew()
$child = Begin-Local $Controller @('run','offline acceptance task') $repo
try {
    $errorTask = $child.StandardError.ReadToEndAsync()
    $outputTask = $child.StandardOutput.ReadToEndAsync()
    while (-not $child.HasExited -and -not ((Test-Path -LiteralPath $childReady) -and (Test-Path -LiteralPath $parentReady)) -and $clock.Elapsed.TotalSeconds -lt 6) {
        Start-Sleep -Milliseconds 50
    }
    if ($child.HasExited -and -not (Test-Path -LiteralPath $entry)) {
        Require ($child.ExitCode -eq 1 -and $errorTask.Result.TrimEnd() -ceq 'harness: execution unavailable') 'unexpected pre-admission return'
        throw "M0_WINDOWS_RECOVERY_ADMISSION_MISSING: $Case valid fixture did not enter the inert task"
    }
    Require ((Test-Path -LiteralPath $childReady) -and (Test-Path -LiteralPath $parentReady)) 'own inert process family never started'
    Require ((Get-Content -LiteralPath $parentReady -Raw) -ceq 'durable claim observed') 'engine did not attest durable claim'
    Require ((Observe-Claim) -ceq 'claimed:-') 'durable claim missing during job'
    Require (-not (Is-Unlocked $parentLock) -and -not (Is-Unlocked $childLock)) 'expected two live exclusive locks'
    if ($Case -eq 'Crash') {
        Require ($clock.Elapsed.TotalSeconds -lt 7 -and -not $child.HasExited) 'cannot crash before normal timeout'
        $child.Kill()
    }
    Require ($child.WaitForExit(25000)) 'controller outlived bounded test'
    $clock.Stop()
    if ($Case -eq 'Timeout') {
        Require ($clock.Elapsed.TotalSeconds -ge 6 -and $clock.Elapsed.TotalSeconds -lt 22) "unexpected timeout elapsed: $($clock.Elapsed.TotalSeconds)"
        Require ($child.ExitCode -ne 0 -and (Observe-Claim) -ceq 'claimed:wall-timeout') 'durable timeout hold missing'
    } else {
        Require ((Observe-Claim) -ceq 'claimed:-') 'crash removed or completed unobserved claim'
    }
    $drain = [Diagnostics.Stopwatch]::StartNew()
    while (-not ((Is-Unlocked $parentLock) -and (Is-Unlocked $childLock))) {
        Require ($drain.Elapsed.TotalSeconds -lt 4) 'native job family retained live handles'
        Start-Sleep -Milliseconds 100
    }
    $replay = Run-Local $Controller @('run','offline acceptance task') $repo
    Require ($replay.Exit -ne 0 -and @((Get-Content -LiteralPath $entry)).Count -eq 1) 'attempt relaunched'
    if ($Case -eq 'Timeout') { Require ((Observe-Claim) -ceq 'claimed:wall-timeout') 'replay changed timeout hold' }
    else { Require ((Observe-Claim) -ceq 'claimed:indeterminate') 'restart did not durably hold the unobserved crash' }
    $after = Run-Local $Git @('rev-parse','--verify','HEAD^{commit}') $repo
    Require ($after.Exit -eq 0 -and $head.Out -ceq $after.Out) 'seed changed'
    "PASS M0_WINDOWS_$($Case.ToUpperInvariant()): durable startup claim, two live job witnesses then quiescence, one inert launch across restart."
} finally {
    if (-not $child.HasExited) { $child.Kill($true) }
    $child.Dispose()
}
