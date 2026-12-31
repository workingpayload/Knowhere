# Level 9 verification, Windows x64, 2026-12-30

Same toolchain and commands as [Level 1](LEVEL1.md). Format, clippy with warnings denied, workspace tests and build pass with the locked dependencies. Measured with CEF 158.0.7, Chromium 158.0.8127.108.

**This was not an independent security review.** The review of the source was made with an AI assistant that also wrote most of the code. No outside person looked at it, and no penetration test or fuzzing took place.

## Release blocker: the engine is out of support

CEF 158 gets no more security fixes. The bundled build of 3 December is the last one.

| Chrome release | Fixes since then |
| --- | --- |
| 159.0.8154.107, 15 December | 236, of which 22 critical and 196 high |
| 159.0.8154.112, 17 December | 16, of which 1 critical (CVE-2026-155242) |

Which of them affect Chromium 158 is not established one by one. It must be assumed that many do. **The acceptance criterion "no known unresolved critical vulnerabilities" is therefore not met.**

On 30 December, CEF supported these branches:

| CEF | State | Supported until |
| --- | --- | --- |
| 160 | Beta, the next long-term branch. Chrome 160 is due on 5 January 2027. | 1 September 2027 |
| 156 | Extended | 4 January 2027 |
| 150 | Long-term | 13 April 2027 |

The plan is to move to CEF 160 when it is stable and a matching `cef` crate exists, and to run all checks again.

## Reproduce

```powershell
pip install psutil cryptography
cargo install cargo-audit
cargo audit
cargo audit --file tools\cef-probe\Cargo.lock
python tests\security.py
python tests\recovery.py
python tests\suspension.py
```

The tests use a disposable profile in `target\bench` and pages from this computer. The mouse and the keyboard stay free. `security.py --only` runs one group: processes, downloads, addresses, certificates, texts, menu or credentials.

## Sandbox and processes

Read from the running processes:

| Process | Integrity level | Remarks |
| --- | --- | --- |
| Browser | Medium | The user's normal rights |
| Pages | Untrusted | The lowest level. No access to the Windows graphics interface, no child processes, no foreign DLLs. |
| Storage | Untrusted | |
| Graphics, unpacking, data decoding | Low | |
| Network | Medium | Chromium runs it so here. See the limitations. |
| Processor measurement | Medium | A small Chromium helper that sees no page content |

- No process ran with the sandbox switched off, no debugging port was open and nothing listened on the network.
- `browser_app.exe` and `libcef.dll` use address randomization, data execution prevention and control flow guard. Besides Windows, only DLLs from the program folder were loaded.
- **A new page process starts at low and then drops to untrusted.** In 6 of about 65 runs one was still at low when looked at. In one of these the drop was observed. In the others it had not happened within 20 seconds, and the cause was not found. Another page process was untrusted each time. The test now ends such a process and fails if the page stops with it. The case has not come up again since, so it is not proven that these processes held no page.

## Desktop checks

These are observed checks of the real window, separate from the Cargo suite. `security.py` made 51 checks, `recovery.py` 29 and `suspension.py` 42. All were right.

| Check | Observed result |
| --- | --- |
| Certificates | Self-signed, expired and for another name: the page did not load, was not shown as secure, and no request was sent. |
| Hostile addresses | `file:`, `chrome:`, `devtools:`, `view-source:`, `data:` and `calculator:`, each in the same tab, in a new window and in a frame: nothing opened and no program started. Redirects to such addresses were not tested. |
| Popups | None without a click. |
| Downloads | Marked as coming from the internet. Risky types were asked about. A long name did not hide the ending. A click within half a second of the question was ignored. |
| Titles | Characters that reverse the reading direction were removed from tab and window. |
| Page menu | Offers nothing that writes the page to a file. |
| Forms | Neither the password nor the other entries were stored. Cookies were stored encrypted. |

By reading the source: all navigation passes one address check, page messages have fixed types, permission questions name the site that asked and disappear when the page changes, database queries use bound values, and deleting a profile follows no links. The few uses of `unsafe`, all in browser-app, were judged correct.

`cargo audit` reported no known vulnerability in either lockfile. It does not cover CEF and Chromium.

## Defects found and fixed

| # | Defect | Since the fix |
| --- | --- | --- |
| 1 | A long download name could be cut so that a program no longer looked like one | The name is checked after it is cut |
| 2 | A page could get a click meant for itself onto a question that had just appeared | Answers count only after half a second |
| 3 | Many risky file types were saved without a question | They are asked about |
| 4 | "View source" wrote the page to a temporary file, also for private tabs | Removed from the menu |
| 5 | A long address could push the real site name out of view | The start of the address stays visible, and long names show their end |
| 6 | Titles could contain characters that reverse text | They are removed |
| 7 | If the Windows mark could not be written, nobody was told | The notice says so |
| 8 | A hostile bookmark file could use a lot of memory | Limits on import |
| 9 | Messages from a page process had no size limit | They have one |
| 10 | Late requests of a closed private tab counted as regular | They stay private |
| 11 | **Chromium stored form entries of regular tabs in clear text**, such as names and search words | Switched off. Entries from earlier versions are deleted at the next start. |
| 12 | The notice about a finished download could replace an open question in another tab and cancel that download | The question stays |

Number 10 was checked by reading only.

## Limitations

**Sandbox**
- The network process has the user's normal rights. A hole in it would be worse than one in a page process.

**Data on disk**
- History, bookmarks, the session and site choices are not encrypted.
- Programs of the same Windows account can read the profile. Other accounts can too if the folder above it gives them access. The browser does not change those rights.
- While a download question is open, a partial file is already in the download folder, also for private tabs.
- The Windows mark is written shortly after a download completes, not before.
- After a crash, up to 30 seconds of new cookies are lost.

**Supply chain**
- Filter lists are protected by HTTPS only. They carry no signature.
- The CEF package is checked against the SHA-1 of the official index. Its SHA-256 is in the [diagnostics](ENVIRONMENT_DIAGNOSTICS.md).
- Nothing is signed, and there are no automatic updates.
- `run.ps1` makes a development build, which obeys test settings from the environment. Release builds ignore them. Distribute only release builds.

**Process**
- There is no address for reporting vulnerabilities yet. See [SECURITY.md](../SECURITY.md).
