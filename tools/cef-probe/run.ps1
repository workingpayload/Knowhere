# Run from Windows PowerShell in a normal interactive desktop session.
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path "$PSScriptRoot\..\..").Path
$target = Join-Path $root 'target\cef-probe'
$bin = Join-Path $target 'debug'
$run = Join-Path $target ("runs\" + [guid]::NewGuid())
$old = @{}
foreach ($key in 'CEF_PATH','CARGO_TARGET_DIR','PROBE_FIXTURE','PROBE_PROFILE','PROBE_RUN') {
    $old[$key] = [Environment]::GetEnvironmentVariable($key)
}
try {
    $env:CEF_PATH = Join-Path $root 'target\cef-sdk'
    $env:CARGO_TARGET_DIR = $target
    cargo build --locked --manifest-path "$PSScriptRoot\Cargo.toml"
    if ($LASTEXITCODE) { throw "Cargo exit $LASTEXITCODE" }
    foreach ($file in 'bootstrap.exe','libcef.dll','cef_probe.dll','icudtl.dat','resources.pak','locales\en-US.pak') {
        if (!(Test-Path "$bin\$file" -PathType Leaf)) { throw "Missing $file" }
    }
    New-Item -Type Directory -Path $run | Out-Null
    Copy-Item "$root\tests\fixtures\render.html" "$run\render.html"
    $env:PROBE_RUN = $run
    $env:PROBE_FIXTURE = ([uri]"$run\render.html").AbsoluteUri
    $env:PROBE_PROFILE = Join-Path $run 'profile'
    $exe = Join-Path $bin 'cef_probe.exe'
    Copy-Item "$bin\bootstrap.exe" $exe -Force
    Write-Host "Probe directory $run"
    $browser = Start-Process -FilePath $exe -WorkingDirectory $run -PassThru
    Write-Host "Browser PID $($browser.Id)"
    $browser.WaitForExit()
    Get-Content "$run\probe.log" -ErrorAction SilentlyContinue
    Write-Host "Exit $($browser.ExitCode)"
    if ($browser.ExitCode -ne 0) { throw "Probe failed. Inspect $run" }
    Start-Sleep -Seconds 3
    if (Get-Process -Name cef_probe -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $exe }) {
        throw 'Probe process still running'
    }
} finally {
    foreach ($key in $old.Keys) { [Environment]::SetEnvironmentVariable($key, $old[$key], 'Process') }
}

