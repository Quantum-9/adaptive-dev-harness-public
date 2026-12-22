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
function Test-ExactReceipt([string]$Path) {
    if(-not (Test-Path -LiteralPath $Path -PathType Leaf)){return $false}
    $item=Get-Item -LiteralPath $Path -Force
    if(($item.Attributes -band [IO.FileAttributes]::ReparsePoint) -or $item.LinkType -or $item.Length -ne 3){return $false}
    [Convert]::ToHexString([IO.File]::ReadAllBytes($Path)) -ceq '6F6B0A'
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
foreach($branch in @('target','runner','cargo-home')){New-PrivateDirectory (Join-Path $root $branch)}
New-PrivateDirectory "$root\runner\home"
New-PrivateDirectory "$root\runner\tmp"
$rustc=Join-Path $RustToolchain 'bin\rustc.exe'
$cargo=Join-Path $RustToolchain 'bin\cargo.exe'
$rustfmt=Join-Path $RustToolchain 'bin\rustfmt.exe'
foreach($tool in @($rustc,$cargo,$rustfmt)){
 if(-not (Test-Path -LiteralPath $tool -PathType Leaf) -or ((Get-Item -LiteralPath $tool).Attributes -band [IO.FileAttributes]::ReparsePoint)){throw "Missing pinned native Rust tool: $tool"}
}
$pwshHome=[IO.Path]::GetFullPath($PSHOME)
$item=Get-Item -LiteralPath (Join-Path $pwshHome 'pwsh.exe') -Force
while($null -ne $item){
 if($item.Attributes -band [IO.FileAttributes]::ReparsePoint){throw 'Redirected PowerShell input'}
 if($item -is [IO.DirectoryInfo]){$item=$item.Parent}else{$item=$item.Directory}
}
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
 PATH="$(Split-Path -Parent $Git);$(Split-Path -Parent $Sh);$RustToolchain\bin;$ToolBin;$system;$windows;$pwshHome"
 CARGO_HOME="$root\cargo-home"; CARGO_NET_OFFLINE='true'; RUSTC=$rustc; RUSTUP_HOME=$RustupHome
 GIT_CONFIG_GLOBAL="$root\runner\home\gitconfig"; GIT_CONFIG_NOSYSTEM='1'; GIT_TERMINAL_PROMPT='0'
 GIT_ALLOW_PROTOCOL='file'; CARGO_TERM_COLOR='never'
}
. "$PSScriptRoot\m0-windows-msvc-env.ps1"
$native=Get-OfflineMsvcEnvironment $MsvcToolset $WindowsSdk $WindowsSdkVersion
foreach($pair in $native.Values.GetEnumerator()){$common[$pair.Key]=$pair.Value}
$common.PATH="$($native.Bin);$($common.PATH)"
$common.VCToolsInstallDir=$MsvcToolset.TrimEnd('\')+'\'
$common.WindowsSdkDir=$WindowsSdk.TrimEnd('\')+'\'
$common.WindowsSDKVersion=$WindowsSdkVersion+'\'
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
foreach($relative in @('Cargo.toml','scripts\m0-acceptance-prepare.sh','tests\proof\native\m0-acceptance-native.ps1','tests\proof\m0_fake_engine.rs')){
 $copied=Join-Path $source $relative
 if(-not (Test-Path -LiteralPath $copied -PathType Leaf) -or ((Get-Item -LiteralPath $copied -Force).Attributes -band [IO.FileAttributes]::ReparsePoint)){
  throw "Workspace replay lacks a regular acceptance input: $relative"
 }
}
$receiptName='adh-results-'+[Convert]::ToHexString([Security.Cryptography.RandomNumberGenerator]::GetBytes(8)).ToLowerInvariant()
if($receiptName -cnotmatch '\Aadh-results-[0-9a-f]{16}\z'){throw 'Malformed receipt directory name'}
$output="$root\runner\tmp\$receiptName"
New-PrivateDirectory $output
if(@(Get-ChildItem -LiteralPath $output -Force).Count -ne 0){throw 'Receipt directory is not fresh'}
$common.CARGO_TARGET_DIR="$root\target\unpinned"
$common.ADH_M0_RECEIPTS=$receiptName
$status=Invoke-FixtureTool $cargo @('nextest','run','--locked','--workspace') 'nextest-ordinary' $source
Copy-Item -LiteralPath "$root\nextest-ordinary.log" -Destination "$root\nextest-full.log"
$allReceipts=(Test-Path -LiteralPath $output -PathType Container) -and
 -not ((Get-Item -LiteralPath $output -Force).Attributes -band [IO.FileAttributes]::ReparsePoint)
if($allReceipts){
 $names=@(Get-ChildItem -LiteralPath $output -Force | ForEach-Object { $_.Name } | Sort-Object)
 $allReceipts=($names -join '|') -ceq 'refusal.ok|task.ok'
}
"$allReceipts $output" | Tee-Object -FilePath "$root\receipts.txt" -Append
foreach($receipt in @("$output\task.ok","$output\refusal.ok")){
 $valid=Test-ExactReceipt $receipt
 "$valid $receipt" | Tee-Object -FilePath "$root\receipts.txt" -Append
 $allReceipts=$allReceipts -and $valid
}
if($status -ne 0 -or -not $allReceipts){throw "Ordinary unfiltered nextest or terminal receipts failed, status=$status; see $root"}
