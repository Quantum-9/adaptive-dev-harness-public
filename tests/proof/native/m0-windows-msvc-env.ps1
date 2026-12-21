function Get-OfflineMsvcEnvironment([string]$Toolset,[string]$Sdk,[string]$Version) {
    if ($Version -cnotmatch '^[0-9]+\.[0-9]+\.[0-9]+\.[0-9]+$') { throw 'Expected a pinned Windows SDK version.' }
    $bin=Join-Path $Toolset 'bin\Hostx64\x64'
    $sdkBin=Join-Path $Sdk "Bin\$Version\x64"
    $linker=Join-Path $bin 'link.exe'
    $compiler=Join-Path $bin 'cl.exe'
    $librarian=Join-Path $bin 'lib.exe'
    $libraries=@("$Toolset\lib\x64","$Sdk\Lib\$Version\um\x64","$Sdk\Lib\$Version\ucrt\x64")
    $headers=@("$Toolset\include","$Sdk\Include\$Version\ucrt","$Sdk\Include\$Version\shared","$Sdk\Include\$Version\um","$Sdk\Include\$Version\winrt","$Sdk\Include\$Version\cppwinrt")
    foreach($path in @($linker,$compiler,$librarian,$sdkBin)+$libraries+$headers) {
        if (-not [IO.Path]::IsPathFullyQualified($path)) { throw 'Expected absolute MSVC inputs.' }
        $item=Get-Item -LiteralPath $path -Force
        while ($null -ne $item) {
            if ($item.Attributes -band [IO.FileAttributes]::ReparsePoint) { throw 'Redirected MSVC input.' }
            if ($item -is [IO.DirectoryInfo]) {$item=$item.Parent} else {$item=$item.Directory}
        }
    }
    @{
        Bin="$bin;$sdkBin"
        Values=@{
            CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_LINKER=$linker
            CC=$compiler
            AR=$librarian
            LIB=($libraries -join ';')
            INCLUDE=($headers -join ';')
        }
    }
}
