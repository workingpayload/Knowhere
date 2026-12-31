<#
Installs a release on a computer that never had the browser, starts it, updates
it and removes it.

    powershell -ExecutionPolicy Bypass -File clean_machine.ps1 SETUP [-Previous OLDER_SETUP]

Needs nothing else, so this file and the installers can be copied to a new
virtual machine. It refuses to run where the browser is installed or has data.
#>
param([Parameter(Mandatory)][string]$Setup, [string]$Previous = '')
$ErrorActionPreference = 'Stop'
$app = "$env:LOCALAPPDATA\Programs\Knowhere"
$data = "$env:LOCALAPPDATA\Knowhere"
# The first start would take over a profile from before the browser got its name,
# and the last step would delete it.
$before = "$env:LOCALAPPDATA\PrivacyBrowser"
if ((Test-Path $app) -or (Test-Path $data) -or (Test-Path $before)) { throw 'The browser is or was installed here.' }
$wrong = 0
function Check($what, $right) {
    if ($right) { "ok    $what" } else { "WRONG $what"; $script:wrong++ }
}
function Run($program, $more) {
    $process = Start-Process $program (@('/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART') + $more) -PassThru -Wait
    $process.ExitCode
}
function Use-Browser($what) {
    $process = Start-Process "$app\Knowhere.exe" -PassThru
    $null = $process.Handle
    $end = (Get-Date).AddSeconds(90)
    while (!$process.HasExited -and !$process.MainWindowHandle -and (Get-Date) -lt $end) {
        Start-Sleep 1
        $process.Refresh()
    }
    Check "$what shows a window" ([bool]$process.MainWindowHandle)
    Start-Sleep 10
    $children = @(Get-CimInstance Win32_Process -Filter "ParentProcessId=$($process.Id)")
    Check "$what has a page process" ([bool]($children | Where-Object CommandLine -Match 'type=renderer'))
    Check "$what keeps the sandbox" (!($children | Where-Object CommandLine -Match '--no-sandbox'))
    $null = $process.CloseMainWindow()
    $ended = $process.WaitForExit(60000)
    Check "$what closes normally" ($ended -and $process.ExitCode -eq 0)
    if (!$ended) { Stop-Process -Id $process.Id -Force }
}
"Windows $([Environment]::OSVersion.Version), Visual C++ runtime present: $(Test-Path "$env:windir\System32\vcruntime140.dll")"
if ($Previous) {
    Check 'older version installed' ((Run $Previous @()) -eq 0)
    Use-Browser 'older version'
}
Check 'installed' ((Run $Setup @()) -eq 0)
Use-Browser 'browser'
if ($Previous) { Check 'older version refused' ((Run $Previous @()) -ne 0) }
Check 'removed' ((Run "$app\unins000.exe" @('/DELETEDATA=1')) -eq 0)
for ($i = 0; $i -lt 20 -and ((Test-Path $app) -or (Test-Path $data)); $i++) { Start-Sleep 1 }
Check 'nothing is left' (!(Test-Path $app) -and !(Test-Path $data))
exit [int]($wrong -gt 0)
