<#
Builds the installer, checksums, licence notices and the list of components.

    powershell -ExecutionPolicy Bypass -File release.ps1 [-Settings FILE] [-Output FOLDER] [-SignWith THUMBPRINT]

Publishes nothing. docs\RELEASING.md explains the steps around it.
#>
param(
    [string]$Settings = "$PSScriptRoot\packaging\release.json",
    [string]$Output = "$PSScriptRoot\target\release-files",
    # The certificate with this thumbprint signs the programs and the installer.
    [string]$SignWith = ''
)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version 2
Push-Location $PSScriptRoot
# These would change what the compiler does.
$unwanted = 'CL', '_CL_', 'LINK', '_LINK_', 'LIBPATH', 'CC', 'CXX', 'CFLAGS', 'CXXFLAGS', 'RUSTFLAGS', 'CARGO_ENCODED_RUSTFLAGS'
$names = @('CEF_PATH', 'CARGO_TARGET_DIR', 'KNOWHERE_UPDATE_URL', 'KNOWHERE_UPDATE_KEY', 'PATH', 'INCLUDE', 'LIB',
    'VCINSTALLDIR', 'VSCMD_ARG_TGT_ARCH') + $unwanted
$old = @{}
foreach ($name in $names) { $old[$name] = [Environment]::GetEnvironmentVariable($name) }
function Assert-Success($what) { if ($LASTEXITCODE) { throw "$what failed ($LASTEXITCODE)" } }
try {
    $iscc = "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe", "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe" |
        Where-Object { Test-Path $_ } | Select-Object -First 1
    if (!$iscc) { throw 'Install Inno Setup 6.' }

    $choice = Get-Content $Settings -Raw | ConvertFrom-Json
    if ([bool]$choice.update_url -ne [bool]$choice.update_key) { throw 'Updates need an address and a key.' }
    $version = (Select-String crates\browser-app\Cargo.toml -Pattern '^version = "(\d+\.\d+\.\d+)"$').Matches[0].Groups[1].Value

    $tools = python packaging\tools.py
    Assert-Success 'Fetching the build tools'
    # Nothing else that is installed may get into the build.
    $env:PATH = "$tools\msvc\bin\Hostx64\x64", "$tools\sdk\bin", "$tools\cmake\bin",
        (Split-Path (Get-Command cargo).Source), (Split-Path (Get-Command python).Source),
        "$env:SystemRoot\System32", $env:SystemRoot -join ';'
    $env:INCLUDE = "$tools\msvc\include", "$tools\sdk\include\ucrt", "$tools\sdk\include\um",
        "$tools\sdk\include\shared", "$tools\sdk\include\winrt", "$tools\sdk\include\cppwinrt" -join ';'
    $env:LIB = "$tools\msvc\lib\x64", "$tools\sdk\lib\ucrt", "$tools\sdk\lib\um" -join ';'
    # With these two, Cargo takes the compiler from the path and does not look for Visual Studio.
    $env:VCINSTALLDIR = "$tools\msvc\"
    $env:VSCMD_ARG_TGT_ARCH = 'x64'
    foreach ($name in $unwanted) { [Environment]::SetEnvironmentVariable($name, $null) }

    # Short, because the C++ tools fail with long paths.
    $env:CARGO_TARGET_DIR = "$PSScriptRoot\target\r"
    # Cargo would keep what other tools have built.
    $mark = "$env:CARGO_TARGET_DIR\tools.txt"
    if (!(Test-Path $mark) -or (Get-Content $mark) -ne $tools) {
        if (Test-Path $env:CARGO_TARGET_DIR) { Remove-Item $env:CARGO_TARGET_DIR -Recurse -Force }
        New-Item -ItemType Directory $env:CARGO_TARGET_DIR | Out-Null
        Set-Content $mark $tools
    }
    $env:CEF_PATH = "$PSScriptRoot\target\cef-sdk"
    # Without a value the compiler does not see them at all.
    $env:KNOWHERE_UPDATE_URL = $choice.update_url
    $env:KNOWHERE_UPDATE_KEY = $choice.update_key
    # The result must not depend on the folder or the time of the build.
    $cargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { "$env:USERPROFILE\.cargo" }
    $flags = "--remap-path-prefix=$PSScriptRoot=browser", "--remap-path-prefix=$cargoHome=cargo",
        '-Clink-arg=/Brepro', '-Clink-arg=/PDBALTPATH:%_PDB%'
    $list = ($flags | ForEach-Object { "'$_'" }) -join ','
    cargo build --release --locked -p browser-app --config "target.x86_64-pc-windows-msvc.rustflags=[$list]"
    Assert-Success 'Build'
    $built = "$env:CARGO_TARGET_DIR\release"

    $work = "$PSScriptRoot\target\stage"
    if (Test-Path $work) { Remove-Item $work -Recurse -Force }
    $stage = "$work\files"
    New-Item -ItemType Directory "$stage\locales", $Output -Force | Out-Null
    # Everything by name, so nothing gets into a release by accident.
    foreach ($name in 'libcef.dll', 'chrome_elf.dll', 'd3dcompiler_47.dll', 'dxcompiler.dll', 'vk_swiftshader.dll',
        'vk_swiftshader_icd.json', 'vulkan-1.dll', 'icudtl.dat', 'v8_context_snapshot.bin', 'resources.pak',
        'chrome_100_percent.pak', 'chrome_200_percent.pak') {
        Copy-Item "$built\$name" $stage
    }
    Copy-Item "$built\locales\*.pak" "$stage\locales"
    Copy-Item "$built\browser_app.dll" "$stage\Knowhere.dll"
    Copy-Item "$built\bootstrap.exe" "$stage\Knowhere.exe"
    Copy-Item "$built\CREDITS.html" "$stage\CHROMIUM-CREDITS.html"
    Copy-Item LICENSE "$stage\LICENSE.txt"

    # A new Windows has no Visual C++ runtime.
    $needs = dumpbin /nologo /dependents "$stage\Knowhere.dll" | Out-String
    if ($needs -match 'VCRUNTIME|MSVCP|api-ms-win-crt') { throw 'The program needs a runtime that Windows may not have.' }

    $numbers = $version.Replace('.', ',')
    @"
1 ICON "app.ico"
1 VERSIONINFO
FILEVERSION $numbers,0
PRODUCTVERSION $numbers,0
FILETYPE 1
{
 BLOCK "StringFileInfo" { BLOCK "040904B0" {
  VALUE "FileDescription", "$($choice.app_name)"
  VALUE "FileVersion", "$version"
  VALUE "ProductName", "$($choice.app_name)"
  VALUE "ProductVersion", "$version"
  VALUE "OriginalFilename", "Knowhere.exe"
 } }
 BLOCK "VarFileInfo" { VALUE "Translation", 0x409, 1200 }
}
"@ | Set-Content "$work\app.rc" -Encoding ASCII
    rc.exe /nologo /i packaging /fo "$work\app.res" "$work\app.rc"
    Assert-Success 'Resource compiler'
    python packaging\brand.py "$stage\Knowhere.exe" "$work\app.res"
    Assert-Success 'Naming the program'

    $cef = Get-ChildItem $env:CEF_PATH -Recurse -Depth 2 -Filter archive.json
    if (@($cef).Count -ne 1) { throw 'Expected exactly one CEF version. Delete old ones in target\cef-sdk.' }
    $base = "Knowhere-$version-x64"
    python packaging\inventory.py $stage $cef.DirectoryName "$Output\$base-components.cdx.json"
    Assert-Success 'Inventory'

    $tool = @()
    if ($SignWith) {
        $signtool = (Get-Command signtool.exe).Source
        $how = 'sign', '/sha1', $SignWith, '/fd', 'SHA256', '/tr', 'http://timestamp.digicert.com', '/td', 'SHA256'
        # The bootstrap requires the same signer for both.
        & $signtool @how "$stage\Knowhere.exe" "$stage\Knowhere.dll"
        Assert-Success 'Signing'
        $tool = '/DSign', "/Srelease=`$q$signtool`$q $($how -join ' ') `$f"
    }
    # The installer keeps the times of the files.
    $time = [DateTime]::new(2026, 1, 1, 0, 0, 0, [DateTimeKind]::Utc)
    foreach ($file in Get-ChildItem $stage -Recurse -File) {
        # A virus scanner can hold a new file for a while.
        for ($try = 1; ; $try++) {
            try { $file.LastWriteTimeUtc = $time; break } catch { if ($try -ge 60) { throw }; Start-Sleep 1 }
        }
    }
    & $iscc /Qp "/DVersion=$version" "/DStage=$stage" "/DOutput=$Output" "/DAppTitle=$($choice.app_name)" `
        "/DAppGuid=$($choice.app_id)" @tool packaging\setup.iss
    Assert-Success 'Installer'

    Copy-Item "$stage\THIRD-PARTY-NOTICES.txt" "$Output\$base-notices.txt"
    $lines = Get-ChildItem $Output -Filter "$base-*" | Sort-Object Name | ForEach-Object {
        "$((Get-FileHash $_.FullName -Algorithm SHA256).Hash.ToLower())  $($_.Name)"
    }
    [IO.File]::WriteAllText("$Output\SHA256SUMS.txt", ($lines -join "`n") + "`n")
    $lines
    if (!$choice.update_url) { Write-Warning 'No update address is set, so this version will not look for updates.' }
    if (!$SignWith) { Write-Warning 'Not signed. Windows will warn about an unknown publisher.' }
} finally {
    foreach ($name in $names) { [Environment]::SetEnvironmentVariable($name, $old[$name]) }
    Pop-Location
}
