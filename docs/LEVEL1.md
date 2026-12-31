# Level 1 verification, Windows x64, 2026-12-27

Rust 1.96.1, Visual Studio 2026 x64 developer shell, Windows SDK 10.0.26100.0, cef 158.1.1+158.0.7. See [environment diagnostics](ENVIRONMENT_DIAGNOSTICS.md) for the earlier isolated rendering proof, observed warnings and SDK provenance.

## Commands and results

From the workspace in the x64 developer shell:

```powershell
$env:CEF_PATH = Join-Path $PWD 'target\cef-sdk'
$env:CARGO_TARGET_DIR = Join-Path $PWD 'target\cef-probe'
cargo fmt --all -- --check
cargo test --workspace --locked
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo build --workspace --locked
.\run.ps1
```

All commands exited 0. Six core tests and four storage tests passed, including a new typed configuration round trip and rejection of unsafe or malformed settings. The writer subprocess repeats one test. The final launcher reported “Browser closed normally.” The build directory is shared with the diagnostic workspace to reuse the CEF runtime. Close both executables before rebuilding.

During development, a build outside the developer shell could not find CMake. Another build could not replace loaded runtime files. Using the developer shell with runtime processes closed resolved both. An early launch raised 0x80000003 in libcef.dll during initialization. Moving start-page encoding to the CEF context callback and using a dedicated root cache path resolved startup. The individual cause was not isolated. Early macro and lint errors were corrected before the final checks.

## Desktop checks

These are observed smoke tests, separate from the Cargo suite. Temporary PowerShell helpers used Win32 PostMessage for mouse and keyboard events, MoveWindow, PrintWindow, process token inspection and CloseMainWindow. The loopback fixtures and helpers were local test artifacts under ignored target/. Reproduce the following with the actual window and a disposable profile.

| Check | Observed result |
| --- | --- |
| Offline start | Bundled dark start page displayed with native toolbar. No privileged bridge or remote assets in the start document. |
| Keyboard, mouse and viewport | A loopback HTML fixture on port 18736 reported 1106 × 683, then 852 × 483 after resizing. Its input and button changed the native title to “Typed rust” and “Clicked”. |
| Reload and Stop | Reload made another GET and restored “Local fixture”. Clicking a link that delayed its response for 25 seconds showed Loading and the stop control. Stop returned to the original page before the response. |
| History and Home | Back and Forward alternated between the local and external pages. Home returned to the offline page by default and the configured loopback home after restart. |
| State and validation | HTTP showed Not secure. The final launcher showed Editing for typed input and Secure with https://example.com/ and Example Domain after navigation. A JavaScript scheme with whitespace was rejected with Invalid URL. |
| Network and certificate errors | Closed loopback port 18737 showed Chromium ERR_CONNECTION_REFUSED. A one-day self-signed loopback certificate on port 18738 produced ERR_CERT_AUTHORITY_INVALID and Load failed (-202). No exception was granted. Level 4 testing later found that typing a hidden Chromium phrase bypassed this warning. That is [fixed](LEVEL4.md). |
| Restart and search | A normal close saved 866 × 560 window units. Relaunch restored the 852 × 483 content area. With home set to the loopback fixture, search_url set to https://example.com/ and search_parameter set to term, typing “rust browser” navigated to https://example.com/?term=rust+browser. DuckDuckGo default encoding is covered by unit tests. |
| Sandbox and shutdown | Two sampled renderer tokens were restricted at untrusted integrity S-1-16-0. Normal window closure left zero browser_app processes. The final launcher exited 0. |

The loopback and restart checks used the development build before the final editing indicator change. The final launcher was rechecked for the start page, editing, external HTTPS, Home and shutdown. No tests of other operating systems, exhaustive mixed-content transitions, extended sessions, crash recovery, or installer behavior were performed. The sandbox observations are not a security audit. User-facing preferences currently require editing JSON between runs.

[Interception documentation](REQUEST_INTERCEPTION.md) was checked against CEF 15800 headers and generated Rust method names. No filtering is implemented.
