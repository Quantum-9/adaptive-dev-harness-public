#Requires -Version 7.4
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string] $Snapshot,
    [Parameter(Mandatory)][string] $Workspace,
    [Parameter(Mandatory)][string] $Registry,
    [Parameter(Mandatory)][string] $PrivateRoot,
    [Parameter(Mandatory)][string] $CargoDeny,
    [Parameter(Mandatory)][string] $Cargo,
    [Parameter(Mandatory)][string] $Git
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$stamp = 1797513823L
$digest = '6ddb9a8db5e07c223d8cc2b34ced4b5318d3b9fe90a0e1b732eb89984022f350'
$commit = '79da0be5562ad9d0ef2455b2ec0144c376375db4'
$tree = '826f2118ae0f855cb0d297ba55683a8e6423f66f'
$origin = 'https://github.com/RustSec/advisory-db'
$archiveLength = 5130240L

function Assert-OrdinaryPath([string] $Path, [bool] $Directory) {
    if ($Path -notmatch '^[A-Za-z]:\\' -or $Path.Contains('/') -or
        [IO.Path]::GetFullPath($Path) -ine $Path) {
        throw 'expected a canonical local DOS path'
    }
    $item = Get-Item -LiteralPath $Path -Force
    if (($item -is [IO.DirectoryInfo]) -ne $Directory) { throw 'unexpected file type' }
    while ($null -ne $item) {
        if ($item.Attributes -band [IO.FileAttributes]::ReparsePoint) {
            throw 'reparse points are not approved inputs'
        }
        if (($item -is [IO.DirectoryInfo])) { $item = $item.Parent } else { $item = $item.Directory }
    }
}

function Assert-PrivateDirectory([string] $Path, [Security.Principal.SecurityIdentifier] $Sid) {
    $acl = Get-Acl -LiteralPath $Path
    $rules = $acl.GetAccessRules($true, $true, [Security.Principal.SecurityIdentifier])
    if (-not $acl.AreAccessRulesProtected -or
        $acl.GetOwner([Security.Principal.SecurityIdentifier]) -ne $Sid -or
        $rules.Count -ne 1 -or $rules[0].IdentityReference -ne $Sid -or
        $rules[0].IsInherited -or
        $rules[0].AccessControlType -ne [Security.AccessControl.AccessControlType]::Allow) {
        throw 'private directory must have a protected owner-only DACL'
    }
}

function New-PrivateSecurity([Security.Principal.SecurityIdentifier] $Sid) {
    $security = [Security.AccessControl.DirectorySecurity]::new()
    $security.SetOwner($Sid)
    $security.SetAccessRuleProtection($true, $false)
    $inherit = [Security.AccessControl.InheritanceFlags]::ContainerInherit -bor
        [Security.AccessControl.InheritanceFlags]::ObjectInherit
    $rule = [Security.AccessControl.FileSystemAccessRule]::new(
        $Sid, [Security.AccessControl.FileSystemRights]::FullControl, $inherit,
        [Security.AccessControl.PropagationFlags]::None, [Security.AccessControl.AccessControlType]::Allow)
    $security.AddAccessRule($rule)
    return $security
}

function Copy-OrdinaryTree([string] $Source, [string] $Destination) {
    [IO.Directory]::CreateDirectory($Destination) | Out-Null
    foreach ($entry in Get-ChildItem -LiteralPath $Source -Force) {
        if ($entry.Attributes -band [IO.FileAttributes]::ReparsePoint) {
            throw 'registry cache contains a reparse point'
        }
        $target = Join-Path $Destination $entry.Name
        if ($entry.PSIsContainer) {
            Copy-OrdinaryTree $entry.FullName $target
        } else {
            [IO.File]::Copy($entry.FullName, $target, $false)
        }
    }
}

function Expand-SealedTar([IO.Stream] $Stream, [string] $Destination) {
    $seen = [Collections.Generic.HashSet[string]]::new([StringComparer]::OrdinalIgnoreCase)
    $reader = [System.Formats.Tar.TarReader]::new($Stream, $true)
    try {
        while ($null -ne ($entry = $reader.GetNextEntry($false))) {
            $name = $entry.Name
            if ($name -eq './' -and $entry.EntryType -eq 'Directory') { continue }
            if ($name.StartsWith('./', [StringComparison]::Ordinal)) { $name = $name.Substring(2) }
            if ($entry.EntryType -eq 'Directory') { $name = $name.TrimEnd('/') }
            foreach ($segment in $name.Split('/')) {
                if ($segment -notmatch '^[A-Za-z0-9._+-]+$' -or $segment.EndsWith('.') -or
                    $segment -match '^(CON|PRN|AUX|NUL|COM[1-9]|LPT[1-9])(?:\.|$)') {
                    throw 'unsupported archive entry path'
                }
            }
            if (-not $seen.Add($name)) { throw 'duplicate archive entry' }
            $target = Join-Path $Destination $name
            switch ($entry.EntryType.ToString()) {
                Directory { [IO.Directory]::CreateDirectory($target) | Out-Null }
                { $_ -in 'RegularFile', 'V7RegularFile' } {
                    [IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($target)) | Out-Null
                    $file = [IO.File]::Open($target, [IO.FileMode]::CreateNew,
                        [IO.FileAccess]::Write, [IO.FileShare]::None)
                    try { if ($null -ne $entry.DataStream) { $entry.DataStream.CopyTo($file) } }
                    finally { $file.Dispose() }
                }
                default { throw 'unsupported archive entry type' }
            }
        }
    } finally { $reader.Dispose() }
}

function Invoke-Clean([string] $Tool, [string[]] $Arguments, [string] $Working,
                      [Collections.IDictionary] $Environment) {
    $start = [Diagnostics.ProcessStartInfo]::new($Tool)
    $start.WorkingDirectory = $Working
    $start.UseShellExecute = $false
    $start.RedirectStandardOutput = $true
    $start.RedirectStandardError = $true
    $start.CreateNoWindow = $true
    $start.Environment.Clear()
    foreach ($key in $Environment.Keys) { $start.Environment.Add($key, $Environment[$key]) }
    foreach ($argument in $Arguments) { $start.ArgumentList.Add($argument) }
    $process = [Diagnostics.Process]::Start($start)
    try {
        $out = $process.StandardOutput.ReadToEndAsync()
        $err = $process.StandardError.ReadToEndAsync()
        if (-not $process.WaitForExit(120000)) {
            $process.Kill($true)
            throw 'offline tool exceeded its deadline'
        }
        if (-not [Threading.Tasks.Task]::WaitAll([Threading.Tasks.Task[]]@($out, $err), 5000)) {
            throw 'could not drain offline tool output'
        }
        if ($process.ExitCode -ne 0) {
            [Console]::Error.Write($err.Result)
            [Console]::Error.Write($out.Result)
            throw "offline tool $Tool $($Arguments -join ' ') failed with exit $($process.ExitCode)"
        }
        if ($err.Result.Length -ne 0) { [Console]::Error.Write($err.Result) }
        return $out.Result
    } finally { $process.Dispose() }
}

if (-not $IsWindows) { throw 'requires the native Windows cleanroom' }
$now = [DateTimeOffset]::UtcNow.ToUnixTimeSeconds()
if ($now -lt $stamp) { throw 'snapshot date is in the future' }
if ($now -gt ($stamp + 604800)) { throw 'snapshot is stale' }
foreach ($path in @($Workspace, $Registry, $PrivateRoot)) { Assert-OrdinaryPath $path $true }
foreach ($path in @($Snapshot, $CargoDeny, $Cargo, $Git)) { Assert-OrdinaryPath $path $false }
foreach ($name in @('cache', 'index', 'src')) {
    Assert-OrdinaryPath (Join-Path $Registry $name) $true
}
$sid = [Security.Principal.WindowsIdentity]::GetCurrent().User
Assert-PrivateDirectory $PrivateRoot $sid
$scratch = Join-Path $PrivateRoot ('m0-offline-deny-' + [Guid]::NewGuid().ToString('N'))
[IO.FileSystemAclExtensions]::Create([IO.DirectoryInfo]::new($scratch), (New-PrivateSecurity $sid))
Assert-PrivateDirectory $scratch $sid
try {
    $cargoHome = Join-Path $scratch 'cargo-home'
    $db = Join-Path $cargoHome 'advisory-dbs\advisory-db-3157b0e258782691'
    [IO.Directory]::CreateDirectory($db) | Out-Null
    $archive = [IO.File]::Open($Snapshot, [IO.FileMode]::Open, [IO.FileAccess]::Read, [IO.FileShare]::Read)
    try {
        if ($archive.Length -ne $archiveLength) { throw 'snapshot length did not match approved input' }
        $bytes = [byte[]]::new([int]$archiveLength)
        $archive.ReadExactly($bytes, 0, $bytes.Length)
        $actual = [Convert]::ToHexString([Security.Cryptography.SHA256]::HashData($bytes))
        if ($actual -ine $digest) { throw 'snapshot checksum did not match approved input' }
        $sealed = [IO.MemoryStream]::new($bytes, $false)
        try { Expand-SealedTar $sealed $db } finally { $sealed.Dispose() }
    } finally { $archive.Dispose() }

    $cargoBin = [IO.Path]::GetDirectoryName($Cargo)
    $system = [Environment]::GetFolderPath([Environment+SpecialFolder]::Windows)
    $gitConfig = Join-Path $scratch 'empty.gitconfig'
    [IO.File]::WriteAllText($gitConfig, '')
    $clean = @{
        SystemRoot = $system; WINDIR = $system
        PATH = (@($cargoBin, [IO.Path]::GetDirectoryName($CargoDeny),
                 [IO.Path]::GetDirectoryName($Git), (Join-Path $system 'System32')) -join ';')
        HOME = $scratch; USERPROFILE = $scratch; TEMP = $scratch; TMP = $scratch
        LC_ALL = 'C'; CARGO_HOME = $cargoHome; CARGO = $Cargo
        RUSTC = (Join-Path $cargoBin 'rustc.exe'); CARGO_NET_OFFLINE = 'true'
        GIT_CONFIG_NOSYSTEM = '1'; GIT_CONFIG_GLOBAL = $gitConfig
        GIT_NO_REPLACE_OBJECTS = '1'; GIT_OPTIONAL_LOCKS = '0'
        GIT_TERMINAL_PROMPT = '0'; GIT_ALLOW_PROTOCOL = ''
        GIT_CONFIG_COUNT = '1'; GIT_CONFIG_KEY_0 = 'core.longpaths'; GIT_CONFIG_VALUE_0 = 'true'
    }
    $head = (Invoke-Clean $Git @('rev-parse', '--verify', 'HEAD') $db $clean).TrimEnd("`r", "`n")
    if ($head -cne $commit) { throw 'snapshot commit did not match approved input' }
    $actualTree = (Invoke-Clean $Git @('show', '-s', '--format=%T', $head) $db $clean).TrimEnd("`r", "`n")
    if ($actualTree -cne $tree) { throw 'snapshot tree did not match approved input' }
    $epoch = (Invoke-Clean $Git @('show', '-s', '--format=%ct', $head) $db $clean).TrimEnd("`r", "`n")
    if ($epoch -cne "$stamp") { throw 'snapshot timestamp did not match approved input' }
    $remote = (Invoke-Clean $Git @('config', '--local', '--get-all', 'remote.origin.url') $db $clean).TrimEnd("`r", "`n")
    if ($remote -cne $origin) { throw 'snapshot origin did not match approved input' }

    Copy-OrdinaryTree $Registry (Join-Path $cargoHome 'registry')
    $denyVersion = (Invoke-Clean $CargoDeny @('--version') $Workspace $clean).TrimEnd("`r", "`n")
    if ($denyVersion -cne 'cargo-deny 0.22.3') { throw 'incorrect cargo-deny release' }
    Write-Output "offline-ci: verified RustSec snapshot $head (offline evidence only)"
    $result = Invoke-Clean $CargoDeny @('--offline', '--locked', 'check', '-D', 'warnings') $Workspace $clean
    if ($result.Length -ne 0) { [Console]::Write($result) }
    Write-Output 'pass deny'
} finally {
    $target = [IO.Path]::GetFullPath($scratch)
    if ([IO.Path]::GetDirectoryName($target) -ine $PrivateRoot -or
        [IO.Path]::GetFileName($target) -notmatch '^m0-offline-deny-[0-9a-f]{32}$') {
        throw 'refusing cleanup outside the verified private root'
    }
    Assert-OrdinaryPath $target $true
    [IO.Directory]::Delete($target, $true)
}
