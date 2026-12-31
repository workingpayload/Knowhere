# Level 1 Windows diagnostics and host verification

## Recovery in the network-enabled session

The earlier sandbox settings no longer applied. Cargo reached crates.io, the CEF distribution index returned HTTP 200, and Cargo fetched the dependencies for the isolated Rust probe. The user-run binding check reached C++ compilation and failed with native exit 101 and MSVC C1083, "Cannot open compiler generated file: '': Invalid argument". Two generated object paths measured 260 and 261 characters. With the shorter target path they were 201 and 202 characters and both compiled. This supports path length as the cause. No machine or security settings were changed.

The standalone [Rust CEF probe](../tools/cef-probe/src/lib.rs) uses the Windows bootstrap from the matching distribution. Its own Cargo.lock pins cef and cef-dll-sys 158.1.1+158.0.7. It does not add CEF to normal library builds. The SDK is downloaded by the binding's build script from https://cef-builds.spotifycdn.com/ and checked against the index SHA-1. The observed SHA-256 below records the archive for comparison. It is not an independent publisher signature.

- Windows x64 minimal CEF 158.0.7+g8900448+chromium-158.0.8127.108
- Archive length 181219954 bytes
- SHA-256 023833365C59078555FC083642083DFDD047213BC91F2FBF54074089BFC3E9AF
- Windows API 15800 and platform hash 30117326d4dc19db39e31a890ef52c85b8680e76
- CMake reported USE_SANDBOX:BOOL=ON. The bootstrap supplies sandbox data to both CEF process entry points. The DLL refuses a missing pointer or unexpected platform hash.

### Reproduce the Rust proof on this Windows host

Use a normal interactive PowerShell terminal with the x64 C++ tools installed. Keep the checkout path short. The launcher sets process-local target, SDK and fixture paths, then restores them. Run only one instance at a time. Expect a first build lasting several minutes.

```powershell
Set-Location 'C:\Users\me\Documents\browser'
$vswhere = "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe"
$vs = & $vswhere -latest -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
& "$vs\Common7\Tools\Launch-VsDevShell.ps1" -Arch amd64 -HostArch amd64 -SkipAutomaticLocation
Get-Command cl.exe,link.exe,cmake.exe,ninja.exe
cargo fetch --locked --manifest-path tools/cef-probe/Cargo.toml --target x86_64-pc-windows-msvc
if ($LASTEXITCODE) { throw 'Fetch failed' }
.\tools\cef-probe\run.ps1
```

The launcher builds the Rust DLL, pairs it with bootstrap.exe under the same basename and starts it. Look for the green rectangles on the local page. The title event after the JavaScript layout check schedules navigation to https://example.com/ on the CEF UI thread after eight seconds. Close the window normally after Example Domain appears. The launcher reports the exit code and checks for remaining probe processes. Each run uses a separate directory under target/cef-probe/runs with the fixture, profile and probe.log. Check cef.log there and in the executable directory if initialization fails. Avoid sharing profile contents or unredacted logs.

## Verified Windows run, 2026-12-27

The final run used the Rust probe directly. The separate C++ cefsimple comparison is unnecessary. The first Rust run succeeded but the bootstrap changed the working directory. Absolute log paths fixed log collection on the second run.

- Cargo fetch completed for the isolated manifest with target x86_64-pc-windows-msvc. The initial build used `cargo build -j 4 --locked --manifest-path tools/cef-probe/Cargo.toml` with the launcher paths. The final run used the launcher above. `dumpbin /headers` reported 8664 machine (x64) for cef_probe.exe, cef_probe.dll and libcef.dll. Runtime files included chrome_elf.dll, icudtl.dat, resources.pak, V8 snapshot and locales.
- The bootstrap launched the browser and its children from target/cef-probe/debug/cef_probe.exe. The DLL calls execute_process before initializing the browser, uses the blocking CEF message loop, quits on before-close and calls shutdown on the main thread.
- The second browser PID was 56536. Get-CimInstance Win32_Process established parent PID and executable path. OpenProcessToken with TOKEN_QUERY, IsTokenRestricted and GetTokenInformation(TokenIntegrityLevel) showed restricted renderer tokens at S-1-16-0 for PIDs 21448, 51304, 2172 and 40956. GPU PID 38760 was restricted at S-1-16-4096. The browser and one utility had medium integrity, another utility was restricted. This verifies observed renderer restrictions only, not every service or mitigation.
- PrintWindow captures showed two green rectangles and the JavaScript success text, followed by the Example Domain content. The title callback and main-frame HTTP 200 matched https://example.com/. No certificate exceptions were added. No negative certificate test was performed.
- Process.CloseMainWindow requested normal window closure. Both runs exited 0. The launcher checked for surviving probe instances after three seconds. A separate Get-Process cef_probe check found zero. Logs are under target/cef-probe/runs/cb30b2ea-1cb6-4c37-892e-37f99839e7b2 on this machine.

Actual final probe output:

```text
Initialized with bootstrap sandbox
Local CSS layout and JavaScript passed
Example Domain title
HTTPS 200
Example Domain title
Before close
Shutdown complete
Exit 0
```

Selected cef.log messages (registry identifier omitted):

```text
external_registry_loader_win.cc:147] Missing value path for key Software\Google\Chrome\Extensions\[redacted].
direct_composition_support.cc:615] AMD VideoProcessorGetOutputExtension failed: The parameter is incorrect. (0x80070057)
sqlite_persistent_store_backend_base.cc:182] Failed to post task from FlushAndNotifyInBackground@net\extras\sqlite\sqlite_persistent_store_backend_base.cc:232 to client_task_runner_.
```

The SQLite warning occurred twice at exit. Persistence durability, GPU video playback and extension behavior remain unverified. No mitigation was disabled. The probe does not implement the browser UI or preferences. Review the CEF patch level before further use or distribution.

`cargo fmt --manifest-path tools/cef-probe/Cargo.toml -- --check`, `cargo clippy --locked --manifest-path tools/cef-probe/Cargo.toml --no-deps -- -D warnings` (launcher target and SDK paths) and `cargo test --workspace --locked --quiet` passed. Six core and three storage tests are distinct. One storage test repeats in a child process.

## Historical findings from the restricted session, 2026-12-27

This section records the earlier failures before network and desktop access became available.

| Area | Evidence and attribution |
| --- | --- |
| OS and Rust | Windows 11 Enterprise x64, build 26300. `rustup show` reported only stable-x86_64-pc-windows-msvc, active and default, with the matching target. Cargo resolves to C:\Users\me\.cargo\bin\cargo.exe. |
| Windows SDK | KitsRoot10 is C:\Program Files (x86)\Windows Kits\10\. Version 10.0.26100.0 has um\Windows.h, x64 kernel32.lib, ucrt.lib and rc.exe. |
| Visual Studio | Build Tools 2022 and 2026 have x64 cl.exe and link.exe in MSVC 14.44.35207 and 14.51.36231. Bundled CMake versions are 3.31.6-msvc6 and 4.3.1-msvc1. Missing from the ordinary shell PATH. The developer shell resolved all three without a global PATH edit. |
| Cargo config | CARGO_HOME unset at all scopes, default C:\Users\me\.cargo. Neither .cargo/config nor .cargo/config.toml exists in the project, Documents, C:\Users\me, C:\Users or C:\. No command alias or explicit offline flag on the two fetch tests. |
| Network | Agent sandbox has restricted networking and no permission escalation. CODEX_SANDBOX_NETWORK_DISABLED=1. Process-only CARGO_NET_OFFLINE=true directly accounts for Cargo's behavior. HTTP_PROXY, HTTPS_PROXY and ALL_PROXY are process-only loopback proxies. WinHTTP direct, Windows user proxy off, no automatic configuration URL. No evidence of a project setting or corporate network ban. Host connectivity remains unknown. |
| Dependency availability | No local cef crate, development headers, libcef.lib or cef_sandbox.lib located. LocalAppData\CEF contained User Data only. Serde 1.0.229 is cached but marked yanked. 1.0.230 appears in index metadata but its archive is absent. No fallback to yanked packages. |
| Execution | Native x64 and Rust child processes run. Playwright Chromium x64 launched but encountered Windows access denials in IPC and profile permissions. Sandbox restrictions are a possible contributor. These logs cannot attribute the denial to a particular host control, corporate policy or Defender. |

### Recorded command output

Selected lines from `rustc -Vv`, `cargo -Vv`, scoped environment queries and `netsh winhttp show proxy`.

```text
rustc 1.96.1 (31fca3adb 2026-06-26)
host: x86_64-pc-windows-msvc
cargo 1.96.1 (356927216 2026-06-26)
os: Windows 10.0.26300 (Windows 11 Enterprise) [64-bit]
CARGO_NET_OFFLINE Process true
CARGO_NET_OFFLINE User <unset>
CARGO_NET_OFFLINE Machine <unset>
HTTP_PROXY Process http://127.0.0.1:9
HTTPS_PROXY Process http://127.0.0.1:9
ALL_PROXY Process http://127.0.0.1:9
CODEX_SANDBOX_NETWORK_DISABLED=1
    Direct access (no proxy server).
```

In the latest x64 developer shell, a temporary Windows.h program called GetCurrentProcessId and printed pointer width. Commands and output follow.

```text
cl.exe /nologo /W4 /WX /Fotarget/native-probe.obj /Fetarget/native-probe.exe target/native-probe.c
native-probe.c
.\target\native-probe.exe
MSVC x64 probe: 64 bits, pid 6968
```

`cargo fetch --locked` returned 0 with no output. The workspace lockfile contains neither CEF nor Serde. A separate disposable manifest under target declared only `cef = "*"` for resolution, with no build. The command `cargo fetch --manifest-path target/cef-fetch-probe/Cargo.toml` exited 101.

```text
error: no matching package named `cef` found
location searched: crates.io index
required by package `cef-fetch-probe v0.0.0 (C:\Users\me\Documents\browser\target\cef-fetch-probe)`
note: offline mode (via `--offline`) can sometimes cause surprising resolution failures
help: if this error is too confusing you may wish to retry without `--offline`
```

Earlier `cargo search cef --limit 2` and HTTPS checks reported the following. No attempt was made to override agent policy.

```text
error: attempting to make an HTTP request, but --offline was specified
curl: (7) Failed to connect to index.crates.io:443 over proxy 127.0.0.1 after 2 ms: Could not connect to server
curl: (7) Failed to connect to cef-builds.spotifycdn.com:443 over proxy 127.0.0.1 after 2 ms: Could not connect to server
```

Earlier standalone Chromium logs in target/fixture-retry.log and target/shell-errors.log, with wrapped lines joined. Exit codes were -36863 and -2147483645 respectively. Win32 5 is ERROR_ACCESS_DENIED. A subsequent Crashpad attachment lookup also reported 0x2 (file missing).

```text
CreateFile: Access is denied. (0x5)
[28184:41224:1227/192643.590:FATAL:mojo\public\cpp\platform\platform_channel.cc:112] Check failed: . : Access is denied. (0x5)
[1227/190958.213:FATAL:mojo\public\cpp\platform\platform_channel.cc:112] Check failed: . : Access is denied. (0x5)
[1227/190958.241:ERROR:content\browser\network_sandbox.cc:438] Failed to grant sandbox access to cache directory C:\Users\me\Documents\browser\target\fixture-profile\Default\Cache\Cache_Data: Access is denied. (0x5)
```

`cargo test --workspace --locked --quiet` returned 0. The nested writer process reruns one storage test. Nine distinct tests passed.

```text
test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 3 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.21s
```
