param(
    [Parameter(Mandatory)][ValidateSet('target','prepare','seal','epoch','processes')][string]$Action,
    [Parameter(Mandatory)][string]$Root
)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
if (-not [IO.Path]::IsPathFullyQualified($Root)) { throw 'Expected an absolute case root.' }
$sid = [Security.Principal.WindowsIdentity]::GetCurrent().User

function New-PrivateDirectory([string]$Path) {
    if (Test-Path -LiteralPath $Path) { throw 'Fixture directory already exists.' }
    $acl = [Security.AccessControl.DirectorySecurity]::new()
    $acl.SetOwner($sid)
    $acl.SetAccessRuleProtection($true, $false)
    $flags = [Security.AccessControl.InheritanceFlags]'ContainerInherit,ObjectInherit'
    $acl.AddAccessRule([Security.AccessControl.FileSystemAccessRule]::new(
        $sid, [Security.AccessControl.FileSystemRights]::FullControl, $flags,
        [Security.AccessControl.PropagationFlags]::None,
        [Security.AccessControl.AccessControlType]::Allow))
    [IO.FileSystemAclExtensions]::Create([IO.DirectoryInfo]::new($Path), $acl)
}

function New-FileAcl {
    $acl = [Security.AccessControl.FileSecurity]::new()
    $acl.SetOwner($sid)
    $acl.SetAccessRuleProtection($true, $false)
    $acl.AddAccessRule([Security.AccessControl.FileSystemAccessRule]::new(
        $sid, [Security.AccessControl.FileSystemRights]::FullControl,
        [Security.AccessControl.AccessControlType]::Allow))
    $acl
}

function Assert-PrivateParent([string]$Path) {
    $item = Get-Item -LiteralPath $Path -Force
    while ($null -ne $item) {
        if ($item.Attributes -band [IO.FileAttributes]::ReparsePoint) { throw 'Redirected scratch parent.' }
        $item = $item.Parent
    }
    $acl = Get-Acl -LiteralPath $Path
    if ($acl.GetOwner([Security.Principal.SecurityIdentifier]) -ne $sid -or -not $acl.AreAccessRulesProtected) {
        throw 'Scratch parent must be owned by the current identity with inheritance disabled.'
    }
    $rules = @($acl.GetAccessRules($true, $true, [Security.Principal.SecurityIdentifier]))
    $foreign = @($rules | Where-Object {
        $_.IdentityReference -ne $sid -or $_.IsInherited -or
        $_.AccessControlType -ne [Security.AccessControl.AccessControlType]::Allow
    })
    if ($rules.Count -eq 0 -or $foreign.Count -ne 0) { throw 'Scratch parent must grant access only to its owner.' }
}

switch ($Action) {
    'target' {
        Assert-PrivateParent (Split-Path -Parent $Root)
        New-PrivateDirectory $Root | Out-Null
    }
    'prepare' {
        Assert-PrivateParent (Split-Path -Parent $Root)
        New-PrivateDirectory $Root | Out-Null
        foreach ($leaf in @(
            'barrier', 'probe', 'tools', 'evidence', 'positive', 'positive\repo', 'positive\repo\src',
            'positive\bin', 'positive\home', 'positive\home\hooks', 'positive\tmp')) {
            New-PrivateDirectory (Join-Path $Root $leaf) | Out-Null
        }
    }
    'seal' {
        $leaves = @('positive\bin\m0-fake-engine.exe', 'tools\git.exe', 'tools\harness.exe')
        if (Test-Path -LiteralPath (Join-Path $Root 'tools\rustfmt.exe')) { $leaves += 'tools\rustfmt.exe' }
        foreach ($leaf in $leaves) {
            Set-Acl -LiteralPath (Join-Path $Root $leaf) -AclObject (New-FileAcl)
        }
    }
    'epoch' {
        Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;
using Microsoft.Win32.SafeHandles;
public static class AdhDeadlineIdentity {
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
        $slot = [IO.FileSystemAclExtensions]::Create(
            [IO.FileInfo]::new((Join-Path $Root 'positive\native-epoch.slot')),
            [IO.FileMode]::CreateNew, [Security.AccessControl.FileSystemRights]::FullControl,
            [IO.FileShare]::None, 4096, [IO.FileOptions]::WriteThrough, (New-FileAcl))
        try {
            $slot.WriteByte(70)
            $slot.Flush($true)
            [AdhDeadlineIdentity]::Pin($slot.SafeFileHandle)
        } finally { $slot.Dispose() }
    }
    'processes' {
        $ordinal = [StringComparison]::OrdinalIgnoreCase
        $live = @(Get-CimInstance Win32_Process | Where-Object {
            $_.ProcessId -ne $PID -and (
                ($_.ExecutablePath -and $_.ExecutablePath.IndexOf($Root, $ordinal) -ge 0) -or
                ($_.CommandLine -and $_.CommandLine.IndexOf($Root, $ordinal) -ge 0))
        })
        $live.Count
    }
}
