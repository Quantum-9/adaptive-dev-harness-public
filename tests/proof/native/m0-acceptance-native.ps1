param(
    [Parameter(Mandatory)]
    [ValidateSet('usage', 'refusal', 'positive', 'receipts', IgnoreCase = $false)]
    [string] $Mode
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

Add-Type -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.ComponentModel;
using System.IO;
using System.Runtime.InteropServices;
using System.Security.AccessControl;
using System.Security.Principal;
using System.Text;
using Microsoft.Win32.SafeHandles;

public sealed class M0Scratch : IDisposable
{
    [StructLayout(LayoutKind.Sequential)]
    struct SecurityAttributes
    {
        public int Size;
        public IntPtr Descriptor;
        public int Inherit;
    }

    [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    static extern bool CreateDirectoryW(string path, ref SecurityAttributes security);

    [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    static extern SafeFileHandle CreateFileW(string path, uint access, uint share,
        IntPtr security, uint disposition, uint flags, IntPtr template);

    [DllImport("kernel32.dll", SetLastError = true)]
    static extern bool GetFileInformationByHandleEx(SafeFileHandle file, int kind,
        [Out] byte[] data, int size);

    [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    static extern uint GetFinalPathNameByHandleW(SafeFileHandle file, StringBuilder name,
        int size, uint flags);

    [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    static extern bool GetBinaryTypeW(string path, out uint kind);

    static readonly SecurityIdentifier User = WindowsIdentity.GetCurrent().User;
    readonly List<SafeFileHandle> guards = new List<SafeFileHandle>();
    string acquired;
    string identity;

    static FileSystemSecurity PrivateAcl(bool directory)
    {
        FileSystemSecurity acl = directory ? (FileSystemSecurity)new DirectorySecurity() : new FileSecurity();
        acl.SetOwner(User);
        acl.SetAccessRuleProtection(true, false);
        acl.AddAccessRule(new FileSystemAccessRule(User, FileSystemRights.FullControl,
            directory ? InheritanceFlags.ContainerInherit | InheritanceFlags.ObjectInherit : InheritanceFlags.None,
            PropagationFlags.None, AccessControlType.Allow));
        return acl;
    }

    static void CheckAcl(FileSystemSecurity acl, bool directory)
    {
        var descriptor = new RawSecurityDescriptor(acl.GetSecurityDescriptorBinaryForm(), 0);
        var rules = descriptor.DiscretionaryAcl;
        var flags = directory ? AceFlags.ContainerInherit | AceFlags.ObjectInherit : AceFlags.None;
        if (!User.Equals(descriptor.Owner) || !acl.AreAccessRulesProtected || rules == null ||
            rules.Count != 1 || !(rules[0] is CommonAce rule) || rule.AceType != AceType.AccessAllowed ||
            rule.AceFlags != flags || !User.Equals(rule.SecurityIdentifier) ||
            rule.AccessMask != (int)FileSystemRights.FullControl)
            throw new IOException("Unexpected private fixture ACL");
    }

    static byte[] Query(SafeFileHandle file, int kind, int size)
    {
        var data = new byte[size];
        if (!GetFileInformationByHandleEx(file, kind, data, size)) throw new Win32Exception();
        return data;
    }

    static string Inspect(SafeFileHandle file, bool directory, bool single)
    {
        var attributes = (FileAttributes)BitConverter.ToUInt32(Query(file, 9, 8), 0);
        var state = Query(file, 1, 24);
        uint links = BitConverter.ToUInt32(state, 16);
        if ((attributes & (FileAttributes.ReparsePoint | FileAttributes.Device)) != 0 ||
            attributes.HasFlag(FileAttributes.Directory) != directory ||
            (state[21] != 0) != directory || state[20] != 0 || links == 0 || (single && links != 1))
            throw new IOException("Expected an ordinary fixture node");
        var path = new StringBuilder(32768);
        uint length = GetFinalPathNameByHandleW(file, path, path.Capacity, 0);
        if (length == 0 || length >= path.Capacity) throw new Win32Exception();
        if (!path.ToString().StartsWith(@"\\?\", StringComparison.Ordinal))
            throw new IOException("Expected a native DOS path");
        return path.ToString(4, (int)length - 4);
    }

    public static string Identity(SafeFileHandle file)
    {
        var info = Query(file, 18, 24);
        return BitConverter.ToUInt64(info, 0).ToString("x16") +
            BitConverter.ToString(info, 8, 16).Replace("-", "").ToLowerInvariant();
    }

    static string Resolve(string input, bool directory, List<SafeFileHandle> hold)
    {
        string path = input.Replace('/', '\\').TrimEnd('\\');
        if (path.Length < 4 || path[1] != ':' || path[2] != '\\' ||
            path.IndexOf(':', 2) >= 0 || path.IndexOfAny(new[] { '\r', '\n', ';' }) >= 0 ||
            !String.Equals(Path.GetFullPath(path), path, StringComparison.OrdinalIgnoreCase))
            throw new IOException("Expected an absolute local path");
        var drive = new DriveInfo(path.Substring(0, 3).ToUpperInvariant());
        if (drive.DriveType != DriveType.Fixed || drive.DriveFormat != "NTFS")
            throw new IOException("Expected fixed NTFS");
        var parts = path.Substring(3).Split('\\');
        string current = drive.Name;
        for (int i = -1; i < parts.Length; ++i)
        {
            if (i >= 0)
            {
                string part = parts[i];
                if (part.Length == 0 || part.TrimEnd(' ', '.') != part)
                    throw new IOException("Invalid path component");
                current = Path.Combine(current, part);
            }
            bool folder = directory || i < parts.Length - 1;
            var handle = CreateFileW(current, 0x80, 3, IntPtr.Zero, 3, 0x02200000, IntPtr.Zero);
            try
            {
                if (handle.IsInvalid) throw new Win32Exception();
                string actual = Inspect(handle, folder, false);
                if (!String.Equals(Path.GetDirectoryName(actual), Path.GetDirectoryName(current),
                    StringComparison.OrdinalIgnoreCase) ||
                    !String.Equals(Path.GetPathRoot(actual), drive.Name, StringComparison.OrdinalIgnoreCase))
                    throw new IOException("Redirected fixture path");
                current = actual;
                if (hold != null)
                {
                    hold.Add(handle);
                    handle = null;
                }
            }
            finally
            {
                if (handle != null) handle.Dispose();
            }
        }
        return current;
    }

    public static string Folder(string path) { return Resolve(path, true, null); }

    public static string FilePath(string path)
    {
        string actual = Resolve(path, false, null);
        if (new FileInfo(actual).Length == 0) throw new IOException("Empty input file");
        return actual;
    }

    public static string SourceFile(string path)
    {
        string actual = FilePath(path);
        using (var file = File.OpenRead(actual))
            if (Inspect(file.SafeFileHandle, false, true) != path)
                throw new IOException("Unexpected fixture source path");
        return actual;
    }

    public static string ProgramPath(string path)
    {
        string actual = FilePath(path);
        uint kind;
        if (!GetBinaryTypeW(actual, out kind) || kind != 6)
            throw new IOException("Expected a native x64 executable");
        return actual;
    }

    public static void MakeDirectory(string path)
    {
        var descriptor = GCHandle.Alloc(PrivateAcl(true).GetSecurityDescriptorBinaryForm(), GCHandleType.Pinned);
        try
        {
            var security = new SecurityAttributes {
                Size = Marshal.SizeOf(typeof(SecurityAttributes)), Descriptor = descriptor.AddrOfPinnedObject()
            };
            if (!CreateDirectoryW(path, ref security)) throw new Win32Exception();
        }
        finally { descriptor.Free(); }
        CheckAcl(new DirectoryInfo(path).GetAccessControl(), true);
    }

    public string Acquire(string prefix)
    {
        string parent = Resolve(Path.GetTempPath(), true, guards);
        var bytes = new byte[8];
        System.Security.Cryptography.RandomNumberGenerator.Fill(bytes);
        string path = Path.Combine(parent, prefix + BitConverter.ToString(bytes).Replace("-", "").ToLowerInvariant());
        MakeDirectory(path);
        if (Resolve(path, true, guards) != path) throw new IOException("Unexpected scratch location");
        identity = Identity(guards[guards.Count - 1]);
        acquired = path;
        return path;
    }

    public static FileStream CreatePrivate(string path)
    {
        var stream = new FileInfo(path).Create(FileMode.CreateNew, FileSystemRights.FullControl,
            FileShare.None, 4096, FileOptions.WriteThrough, (FileSecurity)PrivateAcl(false));
        try
        {
            if (Inspect(stream.SafeFileHandle, false, true) != path)
                throw new IOException("Unexpected private file location");
            CheckAcl(stream.GetAccessControl(), false);
            return stream;
        }
        catch { stream.Dispose(); throw; }
    }

    public static void Write(string path, string contents)
    {
        using (var stream = CreatePrivate(path))
        {
            var bytes = Encoding.UTF8.GetBytes(contents);
            stream.Write(bytes, 0, bytes.Length);
            stream.Flush(true);
        }
    }

    public static void Detach(string source, string destination, bool single)
    {
        if (ProgramPath(source) != source) throw new IOException("Unexpected build artifact path");
        using (var input = File.OpenRead(source))
        using (var output = CreatePrivate(destination))
        {
            if (Inspect(input.SafeFileHandle, false, single) != source ||
                !User.Equals(input.GetAccessControl().GetOwner(typeof(SecurityIdentifier))))
                throw new IOException("Unexpected build artifact");
            input.CopyTo(output);
            output.Flush(true);
            input.Position = output.Position = 0;
            if (output.Length != input.Length) throw new IOException("Artifact size differs");
            var original = new byte[65536];
            var copy = new byte[original.Length];
            int count;
            while ((count = input.Read(original, 0, original.Length)) != 0)
            {
                int offset = 0;
                while (offset < count)
                {
                    int read = output.Read(copy, offset, count - offset);
                    if (read == 0) throw new EndOfStreamException();
                    offset += read;
                }
                if (!original.AsSpan(0, count).SequenceEqual(copy.AsSpan(0, count)))
                    throw new IOException("Artifact copy differs");
            }
        }
        if (ProgramPath(destination) != destination) throw new IOException("Unexpected executable path");
    }

    static void RemoveTree(DirectoryInfo directory)
    {
        foreach (var entry in directory.EnumerateFileSystemInfos())
        {
            if ((entry.Attributes & FileAttributes.ReparsePoint) != 0)
                throw new IOException("Refusing cleanup through a reparse point");
            var folder = entry as DirectoryInfo;
            FileSystemSecurity acl = folder != null ? (FileSystemSecurity)folder.GetAccessControl() :
                ((FileInfo)entry).GetAccessControl();
            if (!User.Equals(acl.GetOwner(typeof(SecurityIdentifier))))
                throw new IOException("Refusing cleanup of a foreign node");
            if (folder != null) RemoveTree(folder);
            else
            {
                if (entry.Attributes.HasFlag(FileAttributes.ReadOnly))
                {
                    using (var file = File.OpenRead(entry.FullName)) Inspect(file.SafeFileHandle, false, true);
                    entry.Attributes &= ~FileAttributes.ReadOnly;
                }
                entry.Delete();
            }
        }
        directory.Delete();
    }

    public void Cleanup()
    {
        if (acquired == null) return;
        var directory = new DirectoryInfo(acquired);
        CheckAcl(directory.GetAccessControl(), true);
        using (var file = CreateFileW(acquired, 0x80, 3, IntPtr.Zero, 3, 0x02200000, IntPtr.Zero))
            if (file.IsInvalid || Inspect(file, true, false) != acquired || Identity(file) != identity)
                throw new IOException("Refusing cleanup of a replaced base");
        guards[guards.Count - 1].Dispose();
        RemoveTree(directory);
    }

    public void Dispose()
    {
        foreach (var handle in guards) handle.Dispose();
    }
}
'@

function Invoke-FixtureTool([string] $Program, [string[]] $Arguments, [hashtable] $Variables, [string] $Directory) {
    $info = [Diagnostics.ProcessStartInfo]::new()
    $info.FileName = $Program
    $info.WorkingDirectory = $Directory
    $info.UseShellExecute = $false
    $info.RedirectStandardInput = $true
    $info.RedirectStandardOutput = $true
    $info.RedirectStandardError = $true
    $info.StandardOutputEncoding = [Text.Encoding]::UTF8
    $info.Environment.Clear()
    foreach ($key in $Variables.Keys) { $info.Environment[$key] = $Variables[$key] }
    foreach ($argument in $Arguments) { $info.ArgumentList.Add($argument) }
    $child = [Diagnostics.Process]::Start($info)
    try {
        $child.StandardInput.Close()
        $output = $child.StandardOutput.ReadToEndAsync()
        $errors = $child.StandardError.ReadToEndAsync()
        $child.WaitForExit()
        $result = $output.GetAwaiter().GetResult()
        $diagnostic = $errors.GetAwaiter().GetResult()
        if ($child.ExitCode -ne 0) {
            throw "$([IO.Path]::GetFileName($Program)) $($Arguments[0]) failed ($($child.ExitCode)) $diagnostic"
        }
        return $result
    } finally {
        $child.Dispose()
    }
}

function New-Seed([string] $Root, [string] $Git, [hashtable] $System) {
    $repo = "$Root\repo"
    $profileRoot = "$Root\home"
    $temp = "$Root\tmp"
    foreach ($path in @($repo, $profileRoot, "$profileRoot\hooks", $temp, "$repo\src")) {
        [M0Scratch]::MakeDirectory($path)
    }
    $globalConfig = "$profileRoot\m0-test.gitconfig"
    [M0Scratch]::Write($globalConfig, '')
    $variables = $System + @{
        HOME = $profileRoot
        USERPROFILE = $profileRoot
        XDG_CONFIG_HOME = $profileRoot
        TEMP = $temp
        TMP = $temp
        TMPDIR = $temp
        LC_ALL = 'C'
        GIT_CONFIG_NOSYSTEM = '1'
        GIT_CONFIG_GLOBAL = $globalConfig
        GIT_ATTR_NOSYSTEM = '1'
        GIT_TERMINAL_PROMPT = '0'
        GIT_ALLOW_PROTOCOL = ''
        GIT_AUTHOR_NAME = 'Offline M0 Fixture'
        GIT_AUTHOR_EMAIL = 'fixture@example.invalid'
        GIT_AUTHOR_DATE = '2000-01-01T00:00:00Z'
        GIT_COMMITTER_NAME = 'Offline M0 Fixture'
        GIT_COMMITTER_EMAIL = 'fixture@example.invalid'
        GIT_COMMITTER_DATE = '2000-01-01T00:00:00Z'
    }
    $options = @('-c', "core.hooksPath=$profileRoot\hooks", '-c', 'gc.auto=0')
    $init = $options + @('init', '--quiet', '--initial-branch=main', '--template=', '--ref-format=files')
    $null = Invoke-FixtureTool $Git $init $variables $repo
    if ([M0Scratch]::Folder("$repo\.git") -cne "$repo\.git") { throw 'Missing standalone repository' }
    [M0Scratch]::Write("$repo\src\lib.rs", "pub fn m0_fixture() {}`n")
    $null = Invoke-FixtureTool $Git ($options + @('add', '--', 'src/lib.rs')) $variables $repo
    $commit = $options + @('commit', '--quiet', '--no-gpg-sign', '-m', "Offline M0 $Mode fixture")
    $null = Invoke-FixtureTool $Git $commit $variables $repo
    $revision = Invoke-FixtureTool $Git ($options + @('rev-parse', '--verify', 'HEAD^{commit}')) $variables $repo
    $branch = [M0Scratch]::FilePath("$repo\.git\refs\heads\main")
    $status = Invoke-FixtureTool $Git ($options + @('status', '--porcelain=v1', '-z', '--untracked-files=all')) $variables $repo
    if ($status.Length -ne 0 -or [IO.File]::ReadAllText($branch).TrimEnd() -cne $revision.TrimEnd()) {
        throw 'Expected a clean main fixture'
    }
}

function Get-VersionFolders([string] $Directory) {
    Get-ChildItem -LiteralPath ([M0Scratch]::Folder($Directory)) -Directory |
        Where-Object { $_.Name -cmatch '^\d+(\.\d+){2,3}$' } |
        Sort-Object -Property { [version]$_.Name } -Descending
}

function Get-KnownFolder([Environment+SpecialFolder] $Name) {
    $path = [Environment]::GetFolderPath($Name)
    if ([string]::IsNullOrWhiteSpace($path)) { throw "Missing Windows known folder $Name" }
    return [M0Scratch]::Folder($path)
}

function Find-WindowsSdk([string] $Root) {
    try {
        $sdk = [M0Scratch]::Folder($Root)
        $versions = Get-VersionFolders "$sdk\Lib"
    } catch [ComponentModel.Win32Exception] {
        # A registered root can be stale or lack Lib when only the certification kit is installed.
        if ($_.Exception.GetBaseException().NativeErrorCode -in 2, 3) { return }
        throw
    }
    foreach ($folder in $versions) {
        $version = $folder.Name
        $include = "$sdk\Include\$version"
        $libs = "$sdk\Lib\$version"
        $files = @("$include\ucrt\stdio.h", "$include\shared\winapifamily.h", "$include\um\Windows.h",
            "$libs\um\x64\kernel32.lib", "$libs\ucrt\x64\ucrt.lib", "$sdk\bin\$version\x64\rc.exe")
        if ($files | Where-Object { -not [IO.File]::Exists($_) }) { continue }
        foreach ($path in $files) { $null = [M0Scratch]::FilePath($path) }
        return @{ Root = $sdk; Version = $version }
    }
}

function Get-WindowsSdk([string] $ProgramFiles32) {
    # Read machine configuration without expanding variables from the caller.
    foreach ($view in @([Microsoft.Win32.RegistryView]::Registry64, [Microsoft.Win32.RegistryView]::Registry32)) {
        $machine = [Microsoft.Win32.RegistryKey]::OpenBaseKey([Microsoft.Win32.RegistryHive]::LocalMachine, $view)
        try {
            $key = $machine.OpenSubKey('SOFTWARE\Microsoft\Windows Kits\Installed Roots', $false)
            if ($null -eq $key) { continue }
            try {
                $kits = $key.GetValue('KitsRoot10', $null, [Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames)
                if ($null -eq $kits) { continue }
                if ($kits -isnot [string] -or [string]::IsNullOrWhiteSpace($kits)) { throw 'Invalid KitsRoot10' }
                $prefix = '%ProgramFiles(x86)%\'
                if ($kits.StartsWith($prefix, [StringComparison]::OrdinalIgnoreCase)) {
                    $kits = "$ProgramFiles32\" + $kits.Substring($prefix.Length)
                }
                $candidate = Find-WindowsSdk $kits
                if ($candidate) { return $candidate }
            } finally {
                $key.Dispose()
            }
        } finally {
            $machine.Dispose()
        }
    }
    $candidate = Find-WindowsSdk "$ProgramFiles32\Windows Kits\10"
    if (-not $candidate) { throw 'Missing Windows SDK for x64' }
    return $candidate
}

function Set-NativeBuildEnvironment([hashtable] $Variables, [string] $Workspace) {
    $programFiles32 = Get-KnownFolder ProgramFilesX86
    $Variables['ProgramFiles(x86)'] = $programFiles32
    $Variables.ProgramFiles = Get-KnownFolder ProgramFiles
    $Variables.ProgramData = Get-KnownFolder CommonApplicationData
    $locator = "$programFiles32\Microsoft Visual Studio\Installer\vswhere.exe"
    if ([IO.File]::Exists($locator)) {
        $query = @('-latest', '-products', '*', '-requires', 'Microsoft.VisualStudio.Component.VC.Tools.x86.x64',
            '-property', 'installationPath', '-utf8')
        $installation = Invoke-FixtureTool ([M0Scratch]::FilePath($locator)) $query $Variables $Workspace
        if ([string]::IsNullOrWhiteSpace($installation)) {
            throw 'vswhere returned no Visual Studio installation with MSVC x64 tools'
        }
        $installation = [M0Scratch]::Folder($installation.TrimEnd([char[]]"`r`n"))
        $tools = Get-VersionFolders "$installation\VC\Tools\MSVC" |
            Where-Object { [IO.File]::Exists("$($_.FullName)\bin\Hostx64\x64\cl.exe") } |
            Select-Object -First 1
        if (-not $tools) { throw 'Missing MSVC x64 toolset' }
        $msvc = [M0Scratch]::Folder($tools.FullName)
    } else {
        if ([string]::IsNullOrWhiteSpace($env:VCToolsInstallDir)) { throw 'Missing vswhere and VCToolsInstallDir' }
        $msvc = [M0Scratch]::Folder($env:VCToolsInstallDir)
    }
    $candidate = Get-WindowsSdk $programFiles32
    $sdk = $candidate.Root
    $version = $candidate.Version
    $vcBin = [M0Scratch]::Folder("$msvc\bin\Hostx64\x64")
    $sdkBin = [M0Scratch]::Folder("$sdk\bin\$version\x64")
    $include = "$sdk\Include\$version"
    $libs = "$sdk\Lib\$version"
    foreach ($path in @("$msvc\include\vcruntime.h", "$msvc\lib\x64\libcmt.lib")) {
        $null = [M0Scratch]::FilePath($path)
    }
    $Variables.PATH = "$vcBin;$sdkBin;$($Variables.PATH)"
    $Variables.INCLUDE = "$msvc\include;$include\ucrt;$include\shared;$include\um"
    $Variables.LIB = "$msvc\lib\x64;$libs\ucrt\x64;$libs\um\x64"
    $Variables.VCToolsInstallDir = "$msvc\"
    $Variables.WindowsSdkDir = "$sdk\"
    $Variables.WindowsSDKVersion = "$version\"
    $Variables.CC_x86_64_pc_windows_msvc = [M0Scratch]::ProgramPath("$vcBin\cl.exe")
    $Variables.AR_x86_64_pc_windows_msvc = [M0Scratch]::ProgramPath("$vcBin\lib.exe")
    $Variables.CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_LINKER = [M0Scratch]::ProgramPath("$vcBin\link.exe")
}

function Get-PathProgram([string] $Name) {
    $command = Get-Command -Name $Name -CommandType Application -ErrorAction Stop | Select-Object -First 1
    $program = [M0Scratch]::ProgramPath($command.Source)
    if (-not [string]::Equals([IO.Path]::GetFileName($program), $Name, [StringComparison]::OrdinalIgnoreCase)) {
        throw "Unexpected application path for $Name"
    }
    return $program
}

function Assert-RustVersion([string] $Program, [hashtable] $Variables, [string] $Workspace,
    [string] $Release, [string] $Triple) {
    $details = (Invoke-FixtureTool $Program @('-vV') $Variables $Workspace) -split '\r?\n'
    $releases = @($details -cmatch '^release:')
    $hosts = @($details -cmatch '^host:')
    if ($releases.Count -ne 1 -or $releases[0] -cne "release: $Release" -or
        $hosts.Count -ne 1 -or $hosts[0] -cne "host: $Triple") {
        throw "Expected Rust $Release for $Triple from $Program"
    }
}

function Get-RustSysroot([string] $Compiler, [hashtable] $Variables, [string] $Workspace) {
    $reported = Invoke-FixtureTool $Compiler @('--print', 'sysroot') $Variables $Workspace
    if ([string]::IsNullOrWhiteSpace($reported)) { throw 'rustc returned an empty sysroot' }
    $path = $reported.TrimEnd([char[]]"`r`n")
    if ($path -cmatch '^\\\\\?\\[A-Za-z]:\\') { $path = $path.Substring(4) }
    $canonical = [M0Scratch]::Folder($path)
    if (-not [string]::Equals($canonical, $path.Replace('/', '\').TrimEnd('\'), [StringComparison]::OrdinalIgnoreCase)) {
        throw 'Noncanonical Rust sysroot'
    }
    return $canonical
}

function Assert-BuildProfile([string] $Path) {
    if ([M0Scratch]::Folder($Path) -cne $Path) { throw 'Unexpected build profile location' }
    # Include hidden and system entries, checking each before descending.
    foreach ($entry in [IO.DirectoryInfo]::new($Path).EnumerateFileSystemInfos()) {
        if ($entry.Attributes -band [IO.FileAttributes]::ReparsePoint) {
            throw "Reparse point in build profile: $($entry.FullName)"
        }
        if ($entry -is [IO.DirectoryInfo]) { Assert-BuildProfile $entry.FullName }
    }
}

function New-Positive([string] $Base, [string] $Root, [string] $Git, [hashtable] $System) {
    # Installed at tests\proof\native under the workspace being exercised.
    $native = [M0Scratch]::Folder($PSScriptRoot)
    $workspace = [IO.DirectoryInfo]::new($native).Parent.Parent.Parent.FullName
    $source = [M0Scratch]::SourceFile("$workspace\tests\proof\m0_fake_engine.rs")
    $toolchain = [M0Scratch]::FilePath("$workspace\rust-toolchain.toml")
    if ([IO.File]::ReadAllText($toolchain) -cnotmatch '(?m)^channel = "(\d+\.\d+\.\d+)"\r?$') {
        throw 'Missing Rust version pin'
    }
    $release = $Matches[1]
    $triple = 'x86_64-pc-windows-msvc'
    $userRoot = Get-KnownFolder UserProfile
    $cache = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { "$userRoot\.cargo" }
    $work = "$Base\build"
    foreach ($path in @("$Root\bin", $work, "$work\tmp", "$work\home", "$work\target", "$work\intermediate")) {
        [M0Scratch]::MakeDirectory($path)
    }
    # Occupy the legacy cache name before discovery or linking can create a junction.
    $legacyCache = "$work\home"
    foreach ($part in @('AppData', 'Local', 'Microsoft', 'Windows', 'INetCache', 'Content.IE5')) {
        $legacyCache = "$legacyCache\$part"
        [M0Scratch]::MakeDirectory($legacyCache)
        if ([M0Scratch]::Folder($legacyCache) -cne $legacyCache) { throw 'Unexpected private cache location' }
    }
    $variables = $System + @{
        TEMP = "$work\tmp"
        TMP = "$work\tmp"
        TMPDIR = "$work\tmp"
        USERPROFILE = "$work\home"
        HOME = "$work\home"
        CARGO_HOME = [M0Scratch]::Folder($cache)
        CARGO_NET_OFFLINE = 'true'
        CARGO_TARGET_DIR = "$work\target"
        CARGO_BUILD_BUILD_DIR = "$work\intermediate"
        RUSTUP_AUTO_INSTALL = '0'
    }
    if ($env:RUSTUP_HOME) {
        $variables.RUSTUP_HOME = [M0Scratch]::Folder($env:RUSTUP_HOME)
    } elseif ([IO.Directory]::Exists("$userRoot\.rustup")) {
        $variables.RUSTUP_HOME = [M0Scratch]::Folder("$userRoot\.rustup")
    }
    $rustup = Get-PathProgram rustup.exe
    $reportedRustc = Invoke-FixtureTool $rustup @('which', '--toolchain', "$release-$triple", 'rustc') $variables $workspace
    $rustc = [M0Scratch]::ProgramPath($reportedRustc.TrimEnd([char[]]"`r`n"))
    $bin = [IO.Path]::GetDirectoryName($rustc)
    if ($rustc -cne "$bin\rustc.exe") { throw 'Unexpected Rust compiler path' }
    $cargo = [M0Scratch]::ProgramPath("$bin\cargo.exe")
    $formatter = [M0Scratch]::ProgramPath("$bin\rustfmt.exe")
    $variables.RUSTC = $rustc
    $variables.PATH = "$bin;$($variables.PATH)"
    Set-NativeBuildEnvironment $variables $workspace
    Assert-RustVersion $rustc $variables $workspace $release $triple
    $sysroot = Get-RustSysroot $rustc $variables $workspace
    if ("$sysroot\bin" -cne $bin) { throw 'Unexpected Rust sysroot' }
    Assert-RustVersion $cargo $variables $workspace $release $triple
    $compile = @('--edition=2024', '--crate-name', 'm0_fake_engine', '--target', $triple, '-D', 'warnings',
        '-C', "linker=$($variables.CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_LINKER)", $source, '-o', "$work\engine.exe")
    $null = Invoke-FixtureTool $rustc $compile $variables $workspace
    $engine = "$Root\bin\m0-fake-engine.exe"
    [M0Scratch]::Detach("$work\engine.exe", $engine, $true)
    $slot = [M0Scratch]::CreatePrivate("$Root\native-epoch.slot")
    try {
        $slot.WriteByte(70)
        $slot.Flush($true)
        $pinned = $variables + @{
            ADH_BUILD_ENGINE_PIN = $engine
            ADH_M0_BUILD_GIT = $Git
            ADH_M0_BUILD_INNER_RUSTFMT = $formatter
            ADH_M0_BUILD_NATIVE_EPOCH = [M0Scratch]::Identity($slot.SafeFileHandle)
        }
        $build = @('build', '--locked', '--offline', '--package', 'harness', '--bin', 'harness',
            '--target', $triple, '--target-dir', "$work\target", '--profile', 'dev')
        $null = Invoke-FixtureTool $cargo $build $pinned $workspace
    } finally {
        $slot.Dispose()
    }
    $harness = "$work\harness.exe"
    [M0Scratch]::Detach("$work\target\$triple\debug\harness.exe", $harness, $false)
    if ([M0Scratch]::Folder($legacyCache) -cne $legacyCache) { throw 'Unexpected private cache location' }
    Assert-BuildProfile "$work\home"
    [M0Scratch]::Write("$Root\pinned-harness.path", "$harness`n")
}

$scratch = [M0Scratch]::new()
try {
    if ($Mode -ceq 'receipts') {
        $base = $scratch.Acquire('adh-results-')
    } else {
        $base = $scratch.Acquire('adh-m0-')
        $root = "$base\$Mode"
        [M0Scratch]::MakeDirectory($root)
        $windows = [M0Scratch]::Folder([Environment]::GetFolderPath('Windows'))
        $system = @{ SystemRoot = $windows; WINDIR = $windows; PATH = "$windows\System32;$windows" }
        $git = [M0Scratch]::ProgramPath((Get-Command git.exe -CommandType Application -ErrorAction Stop | Select-Object -First 1).Source)
        $nativeGit = [IO.Path]::GetDirectoryName([IO.Path]::GetDirectoryName($git)) + '\mingw64\bin\git.exe'
        if ([IO.File]::Exists($nativeGit)) { $git = [M0Scratch]::ProgramPath($nativeGit) }
        New-Seed $root $git $system
        if ($Mode -ceq 'positive') { New-Positive $base $root $git $system }
        foreach ($path in @("$root\tmp", "$root\home\hooks")) {
            if ([IO.Directory]::GetFileSystemEntries($path).Length -ne 0) { throw 'Expected an empty fixture directory' }
        }
    }
    $bytes = [Text.Encoding]::UTF8.GetBytes("$base`n")
    $stdout = [Console]::OpenStandardOutput()
    $stdout.Write($bytes, 0, $bytes.Length)
    $stdout.Flush()
} catch {
    [Console]::Error.WriteLine("Native M0 preparation failed. $($_.Exception.Message)")
    try { $scratch.Cleanup() } catch {
        [Console]::Error.WriteLine("Native M0 cleanup failed. $($_.Exception.Message)")
    }
    exit 1
} finally {
    $scratch.Dispose()
}
