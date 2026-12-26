#Requires -Version 7.4
param(
    [Parameter(Mandatory)][string]$Workspace,
    [Parameter(Mandatory)][string]$PrivateRoot,
    [Parameter(Mandatory)][string]$Snapshot,
    [Parameter(Mandatory)][string]$Git,
    [Parameter(Mandatory)][string]$Sh,
    [Parameter(Mandatory)][string]$ToolBin,
    [Parameter(Mandatory)][string]$CargoHome,
    [Parameter(Mandatory)][string]$RustupHome,
    [Parameter(Mandatory)][string]$RustToolchain,
    [Parameter(Mandatory)][string]$MsvcToolset,
    [Parameter(Mandatory)][string]$WindowsSdk,
    [Parameter(Mandatory)][string]$WindowsSdkVersion
)
Set-StrictMode -Version Latest
$ErrorActionPreference='Stop'
foreach($inputPath in @($Workspace,$PrivateRoot,$Snapshot,$Git,$Sh,$ToolBin,$CargoHome,$RustupHome,$RustToolchain)) {
    if (-not [IO.Path]::IsPathFullyQualified($inputPath)) { throw 'Expected absolute Judge input.' }
    $item=Get-Item -LiteralPath $inputPath -Force
    while ($null -ne $item) {
        if ($item.Attributes -band [IO.FileAttributes]::ReparsePoint) { throw 'Redirected Judge input.' }
        if ($item -is [IO.DirectoryInfo]) {$item=$item.Parent} else {$item=$item.Directory}
    }
}
$workspacePrefix=[IO.Path]::GetFullPath($Workspace).TrimEnd('\')+'\'
if (([IO.Path]::GetFullPath($PrivateRoot).TrimEnd('\')+'\').StartsWith($workspacePrefix,[StringComparison]::OrdinalIgnoreCase)) {
    throw 'Judge scratch must not be inside the workspace.'
}
$sid=[Security.Principal.WindowsIdentity]::GetCurrent().User
$parentAcl=Get-Acl -LiteralPath $PrivateRoot
$parentRules=@($parentAcl.GetAccessRules($true,$true,[Security.Principal.SecurityIdentifier]))
if (-not $parentAcl.AreAccessRulesProtected -or $parentAcl.GetOwner([Security.Principal.SecurityIdentifier]) -ne $sid -or
    $parentRules.Count -ne 1 -or $parentRules[0].IdentityReference -ne $sid -or $parentRules[0].IsInherited -or
    $parentRules[0].AccessControlType -ne [Security.AccessControl.AccessControlType]::Allow) {
    throw 'Judge scratch must be protected and owner-only.'
}
function New-CleanDirectory([string]$Path) {
    $acl=[Security.AccessControl.DirectorySecurity]::new()
    $acl.SetOwner($sid)
    $acl.SetAccessRuleProtection($true,$false)
    $flags=[Security.AccessControl.InheritanceFlags]'ContainerInherit,ObjectInherit'
    $acl.AddAccessRule([Security.AccessControl.FileSystemAccessRule]::new(
        $sid,[Security.AccessControl.FileSystemRights]::FullControl,$flags,
        [Security.AccessControl.PropagationFlags]::None,[Security.AccessControl.AccessControlType]::Allow))
    if (Test-Path -LiteralPath $Path) { throw 'Judge scratch collision.' }
    [IO.FileSystemAclExtensions]::Create([IO.DirectoryInfo]::new($Path),$acl)
}
$stopFile=Join-Path $PrivateRoot 'judge.stop'
function Assert-GradeContinues {
    if ((Test-Path -LiteralPath $stopFile -PathType Leaf) -and [IO.File]::ReadAllText($stopFile) -ceq "STOP`n") {
        throw 'Controller requested a graceful Judge stop.'
    }
}
$root=Join-Path $PrivateRoot ('judge-win-'+[guid]::NewGuid().ToString('N').Substring(0,12))
New-CleanDirectory $root
foreach($child in @('home','tmp','cargo-home','deny','nextest')) { New-CleanDirectory (Join-Path $root $child) }
$registry=Join-Path $CargoHome 'registry'
New-Item -ItemType Directory -Path "$root\cargo-home\registry" | Out-Null
foreach($part in @('cache','index')) {
    Copy-Item -LiteralPath (Join-Path $registry $part) -Destination "$root\cargo-home\registry" -Recurse
}
$emptyConfig="$root\home\gitconfig"
[IO.File]::WriteAllBytes($emptyConfig,[byte[]]::new(0))
$system=[Environment]::SystemDirectory
$windows=[IO.Path]::GetDirectoryName($system)
$common=@{
    HOME="$root\home"; USERPROFILE="$root\home"; TMPDIR="$root\tmp"; TEMP="$root\tmp"; TMP="$root\tmp"
    SystemRoot=$windows; WINDIR=$windows; LC_ALL='C'; LANG='C'
    ProgramFiles=[Environment]::GetFolderPath('ProgramFiles')
    'ProgramFiles(x86)'=[Environment]::GetFolderPath('ProgramFilesX86')
    ProgramData=[Environment]::GetFolderPath('CommonApplicationData')
    PROCESSOR_ARCHITECTURE='AMD64'; PATHEXT='.COM;.EXE;.BAT;.CMD'
    PATH="$(Split-Path -Parent $Git);$(Split-Path -Parent $Sh);$RustToolchain\bin;$ToolBin;$system;$windows"
    RUSTC="$RustToolchain\bin\rustc.exe"; RUSTUP_HOME=$RustupHome
    CARGO_HOME="$root\cargo-home"; CARGO_NET_OFFLINE='true'; CARGO_TERM_COLOR='never'
    GIT_CONFIG_GLOBAL=$emptyConfig; GIT_CONFIG_NOSYSTEM='1'; GIT_TERMINAL_PROMPT='0'
    GIT_ALLOW_PROTOCOL='file'; GIT_NO_REPLACE_OBJECTS='1'
}
function Invoke-JudgeTool([string]$Exe,[string[]]$Operands,[string]$Directory,[string]$Label) {
    Assert-GradeContinues
    $options=[Diagnostics.ProcessStartInfo]::new($Exe)
    $options.WorkingDirectory=$Directory
    $options.UseShellExecute=$false
    $options.CreateNoWindow=$true
    $options.RedirectStandardInput=$true
    $options.RedirectStandardOutput=$true
    $options.RedirectStandardError=$true
    $options.Environment.Clear()
    foreach($pair in $common.GetEnumerator()){$options.Environment[$pair.Key]=$pair.Value}
    foreach($operand in $Operands){$options.ArgumentList.Add($operand)}
    $child=[Diagnostics.Process]::Start($options)
    try {
        $child.StandardInput.Close()
        $out=$child.StandardOutput.ReadToEndAsync()
        $err=$child.StandardError.ReadToEndAsync()
        while (-not $child.WaitForExit(25)) {
            Assert-GradeContinues
        }
        Assert-GradeContinues
        [IO.File]::WriteAllText("$root\$Label.log",$out.Result+$err.Result)
        if($child.ExitCode -ne 0){ throw "Judge check failed: $Label (exit $($child.ExitCode)); see $root" }
        $out.Result
    } finally {$child.Dispose()}
}
"Native offline Judge evidence: $root"
$head=(Invoke-JudgeTool $Git @('--no-optional-locks','-C',$Workspace,'rev-parse','--verify','HEAD^{commit}') $root 'input-head').Trim()
if ($head -cnotmatch '^[a-f0-9]{40}$') { throw 'Expected an exact frozen Git commit.' }
$status=Invoke-JudgeTool $Git @('--no-optional-locks','-C',$Workspace,'status','--porcelain=v1','--untracked-files=all') $root 'input-status'
if ($status -cne '') { throw 'Judge input is not frozen.' }
$proof="$root\copy"
$null=Invoke-JudgeTool $Git @('clone','--quiet','--no-local','--no-hardlinks','--no-checkout','--template=','--',$Workspace,$proof) $root 'clone'
$null=Invoke-JudgeTool $Git @('-C',$proof,'-c','core.autocrlf=false','checkout','--quiet','--detach',$head) $root 'checkout'
$null=Invoke-JudgeTool $Git @('-C',$proof,'remote','remove','origin') $root 'remove-origin'
$common.GIT_ALLOW_PROTOCOL=''
foreach($gate in @('packages','shellcheck','shfmt','actionlint')) {
    $null=Invoke-JudgeTool $Sh @('scripts/gate.sh',$gate) $proof $gate
    "pass $gate"
}
Assert-GradeContinues
& "$PSScriptRoot\m0-offline-deny-windows.ps1" -Snapshot $Snapshot -Workspace $proof -Registry $registry -PrivateRoot "$root\deny" -CargoDeny "$ToolBin\cargo-deny.exe" -Cargo "$RustToolchain\bin\cargo.exe" -Git $Git
. "$PSScriptRoot\m0-windows-msvc-env.ps1"
$native=Get-OfflineMsvcEnvironment $MsvcToolset $WindowsSdk $WindowsSdkVersion
foreach($pair in $native.Values.GetEnumerator()){$common[$pair.Key]=$pair.Value}
$common.PATH="$($native.Bin);$(Split-Path -Parent $Git);$RustToolchain\bin;$ToolBin;$system;$windows"
$cargo="$RustToolchain\bin\cargo.exe"
try {
    $null=Invoke-JudgeTool $cargo @('fmt','--all','--check') $proof 'fmt'
} catch {
    $fmtLog=Join-Path $root 'fmt.log'
    if ((Test-Path -LiteralPath $fmtLog -PathType Leaf) -and
        (Select-String -LiteralPath $fmtLog -Pattern '^Diff in ' -Quiet)) {
        exit 3
    }
    throw
}
'pass fmt'
$null=Invoke-JudgeTool $cargo @('clippy','--locked','--workspace','--all-targets','--','-D','warnings') $proof 'clippy'
'pass clippy'
Assert-GradeContinues
& "$PSScriptRoot\m0-windows-acceptance.ps1" -Workspace $proof -PrivateRoot "$root\nextest" -Git $Git -Sh $Sh -ToolBin $ToolBin -CargoHome $CargoHome -RustupHome $RustupHome -RustToolchain $RustToolchain -MsvcToolset $MsvcToolset -WindowsSdk $WindowsSdk -WindowsSdkVersion $WindowsSdkVersion -StopFile $stopFile
Assert-GradeContinues
$after=(Invoke-JudgeTool $Git @('--no-optional-locks','-C',$Workspace,'rev-parse','--verify','HEAD^{commit}') $root 'input-head-after').Trim()
if ($after -cne $head) { throw 'Judge input revision changed.' }
"pass native offline Judge ($head)"
