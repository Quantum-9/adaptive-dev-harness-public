param(
 [Parameter(Mandatory)][string]$Workspace,
 [Parameter(Mandatory)][string]$PrivateRoot,
 [Parameter(Mandatory)][string]$Git,
 [Parameter(Mandatory)][string]$Sh,
 [Parameter(Mandatory)][string]$ToolBin,
 [Parameter(Mandatory)][string]$CargoHome,
 [Parameter(Mandatory)][string]$RustupHome,
 [Parameter(Mandatory)][string]$RustToolchain,
 [Parameter(Mandatory)][string]$MsvcToolset,
 [Parameter(Mandatory)][string]$WindowsSdk,
 [Parameter(Mandatory)][string]$WindowsSdkVersion,
 [string]$StopFile
)
$ErrorActionPreference='Stop'
foreach($path in @($Workspace,$PrivateRoot,$ToolBin,$CargoHome,$RustupHome,$RustToolchain,$Git,$Sh)){
 if(-not [IO.Path]::IsPathFullyQualified($path) -or -not (Test-Path -LiteralPath $path) -or ((Get-Item -LiteralPath $path).Attributes -band [IO.FileAttributes]::ReparsePoint)){
  throw "Expected existing no-reparse absolute path: $path"
 }
}
$workspacePrefix=[IO.Path]::GetFullPath($Workspace).TrimEnd('\')+'\'
if(([IO.Path]::GetFullPath($PrivateRoot).TrimEnd('\')+'\').StartsWith($workspacePrefix,[StringComparison]::OrdinalIgnoreCase)){
 throw 'PrivateRoot must not be inside Workspace'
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

$root=Join-Path $PrivateRoot ('nextest-native-'+[guid]::NewGuid().ToString('N').Substring(0,12))
$parentAcl=Get-Acl -LiteralPath $PrivateRoot
if($parentAcl.GetOwner([Security.Principal.SecurityIdentifier]) -ne $sid -or -not $parentAcl.AreAccessRulesProtected){
 throw 'PrivateRoot must be owned by the current identity with inheritance disabled'
}
$rules=@($parentAcl.GetAccessRules($true,$true,[Security.Principal.SecurityIdentifier]))
if($rules.Count -eq 0 -or @($rules | Where-Object {
 $_.IdentityReference -ne $sid -or $_.IsInherited -or $_.AccessControlType -ne [Security.AccessControl.AccessControlType]::Allow
}).Count -ne 0){throw 'PrivateRoot must grant access only to its owner'}
New-PrivateDirectory $root
foreach($branch in @('positive','usage','refusal','target','runner','cargo-home')){New-PrivateDirectory (Join-Path $root $branch)}
foreach($branch in @('positive','usage','refusal')){
 foreach($leaf in @('repo','bin','home','tmp','home\hooks')){New-PrivateDirectory (Join-Path $root "$branch\$leaf")}
}
New-PrivateDirectory "$root\runner\home"
New-PrivateDirectory "$root\runner\tmp"
$positive="$root\positive"
$engine="$positive\bin\m0-fake-engine.exe"
$epoch="$positive\native-epoch.slot"
$git=$Git
$shell=$Sh
$rustc=Join-Path $RustToolchain 'bin\rustc.exe'
$cargo=Join-Path $RustToolchain 'bin\cargo.exe'
New-Item -ItemType Directory -Path "$root\cargo-home\registry" | Out-Null
foreach($part in @('cache','index')) {
    Copy-Item -LiteralPath (Join-Path (Join-Path $CargoHome 'registry') $part) -Destination "$root\cargo-home\registry" -Recurse
}
$system=[Environment]::SystemDirectory
$windows=[IO.Path]::GetDirectoryName($system)
$common=@{
 HOME="$root\runner\home"; USERPROFILE="$root\runner\home"; TEMP="$root\runner\tmp"; TMP="$root\runner\tmp"
 SystemRoot=$windows; WINDIR=$windows
 ProgramFiles=[Environment]::GetFolderPath('ProgramFiles')
 'ProgramFiles(x86)'=[Environment]::GetFolderPath('ProgramFilesX86')
 ProgramData=[Environment]::GetFolderPath('CommonApplicationData')
 PROCESSOR_ARCHITECTURE='AMD64'; PATHEXT='.COM;.EXE;.BAT;.CMD'; LC_ALL='C'
 PATH="$(Split-Path -Parent $Git);$(Split-Path -Parent $Sh);$RustToolchain\bin;$ToolBin;$system;$windows"
 CARGO_HOME="$root\cargo-home"; CARGO_NET_OFFLINE='true'; RUSTC=$rustc; RUSTUP_HOME=$RustupHome
 GIT_CONFIG_GLOBAL="$root\runner\home\gitconfig"; GIT_CONFIG_NOSYSTEM='1'; GIT_TERMINAL_PROMPT='0'
 GIT_ALLOW_PROTOCOL='file'; CARGO_TERM_COLOR='never'
}
. "$PSScriptRoot\m0-windows-msvc-env.ps1"
$native=Get-OfflineMsvcEnvironment $MsvcToolset $WindowsSdk $WindowsSdkVersion
foreach($pair in $native.Values.GetEnumerator()){$common[$pair.Key]=$pair.Value}
$common.PATH="$($native.Bin);$($common.PATH)"
function Assert-GradeContinues {
 if ($StopFile -and (Test-Path -LiteralPath $StopFile -PathType Leaf) -and [IO.File]::ReadAllText($StopFile) -ceq "STOP`n") {
    throw 'Controller requested a graceful acceptance stop.'
 }
}
function Invoke-FixtureTool([string]$Tool,[string[]]$Operands,[string]$Label,[string]$Directory=$root) {
 Assert-GradeContinues
 if(-not (Test-Path -LiteralPath $Tool -PathType Leaf) -or ((Get-Item -LiteralPath $Tool).Attributes -band [IO.FileAttributes]::ReparsePoint)){
   throw "Pinned non-reparse tool missing: $Tool"
 }
 $options=[Diagnostics.ProcessStartInfo]::new()
 $options.FileName=$Tool; $options.WorkingDirectory=$Directory; $options.UseShellExecute=$false
 $options.RedirectStandardInput=$true
 $options.RedirectStandardOutput=$true; $options.RedirectStandardError=$true
 $options.Environment.Clear()
 foreach($pair in $common.GetEnumerator()){$options.Environment[$pair.Key]=$pair.Value}
 foreach($operand in $Operands){$options.ArgumentList.Add($operand)}
 $process=[Diagnostics.Process]::Start($options)
 try{
  $process.StandardInput.Close()
  $out=$process.StandardOutput.ReadToEndAsync(); $err=$process.StandardError.ReadToEndAsync()
  while (-not $process.WaitForExit(25)) { Assert-GradeContinues }
  Assert-GradeContinues
  ($out.Result+$err.Result) | Set-Content -Encoding utf8NoBOM "$root\$Label.log"
  $process.ExitCode | Set-Content "$root\$Label.status"
  return $process.ExitCode
 } finally {$process.Dispose()}
}
function Run-Required([string]$Tool,[string[]]$Operands,[string]$Label){
 if((Invoke-FixtureTool $Tool $Operands $Label) -ne 0){throw "Fixture setup $Label failed; see $root\$Label.log"}
}
"Native nextest evidence root: $root"
[IO.File]::WriteAllBytes($common.GIT_CONFIG_GLOBAL,[byte[]]::new(0))
$source="$root\workspace"
Run-Required $git @('--no-optional-locks','-C',$Workspace,'rev-parse','--verify','HEAD^{commit}') 'source-input-head'
$head=[IO.File]::ReadAllText("$root\source-input-head.log").Trim()
if($head -cnotmatch '^[a-f0-9]{40}$'){throw 'Expected exact SHA-1 workspace commit'}
Run-Required $git @('clone','--quiet','--no-local','--no-hardlinks','--no-checkout','--template=','--',$Workspace,$source) 'exact-workspace-clone'
Run-Required $git @('-C',$source,'-c','core.autocrlf=false','checkout','--quiet','--detach',$head) 'exact-workspace-checkout'
Run-Required $git @('-C',$source,'remote','remove','origin') 'remove-workspace-origin'
Run-Required $git @('-C',$source,'rev-parse','--verify','HEAD^{commit}') 'source-replay-head'
if([IO.File]::ReadAllText("$root\source-replay-head.log").Trim() -cne $head){throw 'Workspace replay changed exact commit'}
$common.GIT_ALLOW_PROTOCOL=''
foreach($branch in @('positive','usage','refusal')){
 $seed="$root\$branch\repo"
 Run-Required $git @('-C',$seed,'init','--quiet','--initial-branch=main','--template=') "git-init-$branch"
 $manifest=@"
[package]
name = "m0-win-acceptance-seed"
version = "0.0.0"
edition = "2024"
"@
 [IO.File]::WriteAllText("$seed\Cargo.toml",$manifest+[char]10)
 New-PrivateDirectory "$seed\src"
 [IO.File]::WriteAllText("$seed\src\lib.rs",'#![forbid(unsafe_code)]'+[char]10)
 Run-Required $git @('-C',$seed,'add','--','Cargo.toml','src/lib.rs') "git-add-$branch"
 Run-Required $git @('-C',$seed,'-c','user.name=M0 Native Fixture','-c','user.email=fixture@example.invalid','commit','--quiet','--no-gpg-sign','-m','Offline native M0 seed') "git-commit-$branch"
}
Run-Required $rustc @('--edition','2024',"$Source\tests\proof\m0_fake_engine.rs",'-o',$engine) 'compile-engine'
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
$common.ADH_M0_BUILD_GIT=$git
$rustfmt=Join-Path $RustToolchain 'bin\rustfmt.exe'
if(-not (Test-Path -LiteralPath $rustfmt -PathType Leaf) -or ((Get-Item -LiteralPath $rustfmt).Attributes -band [IO.FileAttributes]::ReparsePoint)){throw 'Missing pinned native Rustfmt'}
$common.ADH_M0_BUILD_INNER_RUSTFMT=$rustfmt
Run-Required $cargo @('build','--offline','--locked','--manifest-path',"$Source\Cargo.toml",'-p','harness','--bin','harness','--target-dir',"$root\target\pinned") 'build-pinned-controller'
$exe="$root\target\pinned\debug\harness.exe"
Set-Acl -LiteralPath $exe -AclObject (FileAcl)
[IO.File]::WriteAllText("$positive\pinned-harness.path","$exe`n")
Set-Acl -LiteralPath "$positive\pinned-harness.path" -AclObject (FileAcl)
foreach($pin in @('ADH_BUILD_ENGINE_PIN','ADH_M0_BUILD_GIT','ADH_M0_BUILD_NATIVE_EPOCH','ADH_M0_BUILD_INNER_RUSTFMT')){$common.Remove($pin)}
$common.ADH_M0_JUDGE_ROOT=$root
$common.CARGO_TARGET_DIR="$root\target\unpinned"
$status=Invoke-FixtureTool $shell @('scripts/gate.sh','nextest') 'nextest-ordinary' $source
$receipts=@("$positive\task.ok","$root\refusal\refusal.ok")
$allReceipts=$true
foreach($receipt in $receipts){
 $valid=(Test-Path -LiteralPath $receipt -PathType Leaf) -and ([IO.File]::ReadAllText($receipt) -ceq "ok`n")
 "$valid $receipt" | Tee-Object -FilePath "$root\receipts.txt" -Append
 $allReceipts=$allReceipts -and $valid
}
if(Test-Path -LiteralPath "$Source\target\gate\nextest.log"){Copy-Item -LiteralPath "$Source\target\gate\nextest.log" -Destination "$root\nextest-full.log"}
if($status -ne 0 -or -not $allReceipts){throw "Ordinary unfiltered nextest or terminal receipts failed, status=$status; see $root"}
