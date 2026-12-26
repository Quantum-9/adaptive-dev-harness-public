param(
    [Parameter(Mandatory)][ValidateSet('Admission','Timeout','Crash')][string]$Case,
    [Parameter(Mandatory)][string]$ScratchParent,
    [Parameter(Mandatory)][string]$Git,
    [Parameter(Mandatory)][string]$CargoHome,
    [Parameter(Mandatory)][string]$RustToolchain
)
$ErrorActionPreference='Stop'
$repo=(Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..\..\..')).Path
foreach($path in @($ScratchParent,$Git,$CargoHome,$RustToolchain)) {
    if (-not [IO.Path]::IsPathFullyQualified($path)) { throw 'An absolute fixture/tool path is required.' }
    if ((Get-Item -LiteralPath $path).Attributes -band [IO.FileAttributes]::ReparsePoint) {
        throw 'A fixture/tool path is redirected.'
    }
}
$sid=[Security.Principal.WindowsIdentity]::GetCurrent().User
function New-PrivateDirectory([string]$Path) {
    $acl=[Security.AccessControl.DirectorySecurity]::new()
    $acl.SetOwner($sid)
    $acl.SetAccessRuleProtection($true,$false)
    $flags=[Security.AccessControl.InheritanceFlags]'ContainerInherit,ObjectInherit'
    $acl.AddAccessRule([Security.AccessControl.FileSystemAccessRule]::new(
        $sid,[Security.AccessControl.FileSystemRights]::FullControl,$flags,
        [Security.AccessControl.PropagationFlags]::None,[Security.AccessControl.AccessControlType]::Allow))
    if(Test-Path -LiteralPath $Path){throw "Fixture directory already exists: $Path"}
    [IO.FileSystemAclExtensions]::Create([IO.DirectoryInfo]::new($Path),$acl)
}
function FileAcl {
    $acl=[Security.AccessControl.FileSecurity]::new()
    $acl.SetOwner($sid)
    $acl.SetAccessRuleProtection($true,$false)
    $acl.AddAccessRule([Security.AccessControl.FileSystemAccessRule]::new(
        $sid,[Security.AccessControl.FileSystemRights]::FullControl,[Security.AccessControl.AccessControlType]::Allow))
    $acl
}

$root=Join-Path $ScratchParent ('adh-native-proof-'+[guid]::NewGuid().ToString('N'))
New-PrivateDirectory $root
$positive=Join-Path $root 'positive'
New-PrivateDirectory $positive
foreach($name in @('repo','bin','home','tmp','home\hooks')) {
    New-PrivateDirectory (Join-Path $positive $name)
}
$seed=Join-Path $positive 'repo'
$engine=Join-Path $positive 'bin\m0-fake-engine.exe'
$target=Join-Path $root 'target'
$epoch=Join-Path $positive 'native-epoch.slot'

$fixtureHome=Join-Path $positive 'home'
$fixtureTemp=Join-Path $positive 'tmp'
$fixtureConfig=Join-Path $fixtureHome 'm0-test.gitconfig'
$privateCargo=Join-Path $root 'cargo-home'
New-PrivateDirectory $privateCargo
Copy-Item -LiteralPath (Join-Path $CargoHome 'registry') -Destination $privateCargo -Recurse
$rustc=Join-Path $RustToolchain 'bin\rustc.exe'
$cargo=Join-Path $RustToolchain 'bin\cargo.exe'
$system=[Environment]::SystemDirectory
$windows=[IO.Path]::GetDirectoryName($system)
$common=@{
    HOME=$fixtureHome; USERPROFILE=$fixtureHome; TEMP=$fixtureTemp; TMP=$fixtureTemp
    SystemRoot=$windows; WINDIR=$windows
    ProgramFiles=[Environment]::GetFolderPath('ProgramFiles')
    'ProgramFiles(x86)'=[Environment]::GetFolderPath('ProgramFilesX86')
    ProgramData=[Environment]::GetFolderPath('CommonApplicationData')
    PROCESSOR_ARCHITECTURE='AMD64'
    PATHEXT='.COM;.EXE;.BAT;.CMD'
    PATH="$(Join-Path $RustToolchain 'bin');$system;$windows"
    CARGO_HOME=$privateCargo; CARGO_NET_OFFLINE='true'; RUSTC=$rustc
    GIT_CONFIG_GLOBAL=$fixtureConfig; GIT_CONFIG_NOSYSTEM='1'; GIT_TERMINAL_PROMPT='0'
    GIT_ALLOW_PROTOCOL=''
}
function Invoke-FixtureTool([string]$Tool,[string[]]$Operands) {
    if (-not (Test-Path -LiteralPath $Tool -PathType Leaf)) { throw "Pinned tool missing: $Tool" }
    if ((Get-Item -LiteralPath $Tool).Attributes -band [IO.FileAttributes]::ReparsePoint) {
        throw "Pinned tool is redirected: $Tool"
    }
    $options=[Diagnostics.ProcessStartInfo]::new()
    $options.FileName=$Tool
    $options.WorkingDirectory=$root
    $options.UseShellExecute=$false
    $options.Environment.Clear()
    foreach($pair in $common.GetEnumerator()) {$options.Environment[$pair.Key]=$pair.Value}
    foreach($operand in $Operands) {$options.ArgumentList.Add($operand)}
    $invocation=[Diagnostics.Process]::Start($options)
    try {
        $invocation.WaitForExit()
        if ($invocation.ExitCode -ne 0) { throw "Pinned tool failed ($($invocation.ExitCode)): $Tool" }
    } finally { $invocation.Dispose() }
}
[IO.File]::WriteAllBytes($fixtureConfig,[byte[]]::new(0))
Invoke-FixtureTool $Git @('-C',$seed,'init','--quiet','--initial-branch=main','--template=')
Invoke-FixtureTool $Git @('-C',$seed,'-c','user.name=M0 Native Fixture','-c','user.email=fixture@example.invalid','commit','--quiet','--allow-empty','--no-gpg-sign','-m','Offline native M0 seed')
if($Case -eq 'Admission') {
    Invoke-FixtureTool $rustc @('--edition','2024',(Join-Path $PSScriptRoot '..\m0_fake_engine.rs'),'-o',$engine)
} else {
    Invoke-FixtureTool $cargo @('build','--offline','--locked','--manifest-path',(Join-Path $repo 'Cargo.toml'),'-p','harness','--example','m0-native-inert-engine','--target-dir',"$target\fake")
    [IO.File]::Copy("$target\fake\debug\examples\m0-native-inert-engine.exe",$engine)
}
Set-Acl -LiteralPath $engine -AclObject (FileAcl)

Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;
using Microsoft.Win32.SafeHandles;
public static class AdhM0ProofIdentity {
    [StructLayout(LayoutKind.Sequential)]
    public struct FileId { public ulong Volume; public ulong Low; public ulong High; }
    [DllImport("kernel32.dll", SetLastError = true)]
    [return: MarshalAs(UnmanagedType.Bool)]
    public static extern bool GetFileInformationByHandleEx(SafeFileHandle file, int kind, out FileId id, uint bytes);
    public static string Pin(SafeFileHandle file) {
        FileId id;
        if (!GetFileInformationByHandleEx(file, 18, out id, 24))
            throw new System.ComponentModel.Win32Exception();
        string low = BitConverter.ToString(BitConverter.GetBytes(id.Low)).Replace("-", "");
        string high = BitConverter.ToString(BitConverter.GetBytes(id.High)).Replace("-", "");
        return (id.Volume.ToString("x16") + low + high).ToLowerInvariant();
    }
}
"@
$slot=[IO.FileSystemAclExtensions]::Create([IO.FileInfo]::new($epoch),
    [IO.FileMode]::CreateNew,[Security.AccessControl.FileSystemRights]::FullControl,
    [IO.FileShare]::None,4096,[IO.FileOptions]::WriteThrough,(FileAcl))
try {
    $slot.WriteByte(70)
    $slot.Flush($true)
    $common.ADH_M0_BUILD_NATIVE_EPOCH=[AdhM0ProofIdentity]::Pin($slot.SafeFileHandle)
} finally { $slot.Dispose() }

$common.ADH_BUILD_ENGINE_PIN=$engine
$common.ADH_M0_BUILD_GIT=$Git
Invoke-FixtureTool $cargo @('build','--offline','--locked','--manifest-path',(Join-Path $repo 'Cargo.toml'),'-p','harness','--bin','harness','--target-dir',"$target\controller")
$exe="$target\controller\debug\harness.exe"
"Evidence root: $root"
if($Case -eq 'Admission') {
    & "$PSScriptRoot\native-admission.ps1" -Controller $exe -Git $Git -Positive $positive
} else {
    & "$PSScriptRoot\native-recovery.ps1" -Controller $exe -Git $Git -Positive $positive -Case $Case
}
