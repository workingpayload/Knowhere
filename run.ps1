$ErrorActionPreference='Stop'
Push-Location $PSScriptRoot
$oldSdk=$env:CEF_PATH
$oldTarget=$env:CARGO_TARGET_DIR
try {
    if (!(Get-Command cl.exe -ErrorAction SilentlyContinue)) {
        $finder="${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe"
        $vs=& $finder -latest -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
        if (!$vs) {throw 'Install the Visual Studio x64 C++ Build Tools.'}
        & "$vs\Common7\Tools\Launch-VsDevShell.ps1" -Arch amd64 -HostArch amd64 -SkipAutomaticLocation
    }
    $env:CEF_PATH=Join-Path $PSScriptRoot 'target\cef-sdk'
    $env:CARGO_TARGET_DIR=Join-Path $PSScriptRoot 'target\cef-probe'
    cargo build --locked -p browser-app
    if ($LASTEXITCODE) {throw "Cargo build failed ($LASTEXITCODE)"}
    $bin=Join-Path $env:CARGO_TARGET_DIR 'debug'
    foreach ($name in 'bootstrap.exe','browser_app.dll','libcef.dll','icudtl.dat','resources.pak','locales\en-US.pak') {
        if (!(Test-Path "$bin\$name" -PathType Leaf)) {throw "Missing $name"}
    }
    $exe=Join-Path $bin 'browser_app.exe'
    Copy-Item "$bin\bootstrap.exe" $exe -Force
    $app=Start-Process -FilePath $exe -WorkingDirectory $bin -PassThru
    $app.WaitForExit()
    switch ($app.ExitCode) {
        0 {Write-Host 'Browser closed normally.'}
        2 {throw 'CEF sandbox data or API compatibility check failed.'}
        3 {throw 'The browser is already running, or CEF initialization failed.'}
        4 {throw 'The browser window could not be created.'}
        5 {throw 'Could not read the profile. Close all other windows of the browser, then check preferences.json, session.json, Filters\settings.json and their permissions.'}
        6 {throw 'Window settings, the session or shield settings could not be saved.'}
        7 {throw 'The installer of the new version could not be started.'}
        default {throw "Unexpected browser exit $($app.ExitCode)"}
    }
} finally {
    $env:CEF_PATH=$oldSdk
    $env:CARGO_TARGET_DIR=$oldTarget
    Pop-Location
}
