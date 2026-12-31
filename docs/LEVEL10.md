# Level 10 verification, Windows x64, 2026-12-30

The desktop checks used the toolchain of [Level 1](LEVEL1.md), and Inno Setup 6.7.3. Since 2026-12-31 releases are built with the fixed tools described in [Release a version](RELEASING.md). Format, clippy with warnings denied and the workspace tests pass with the locked dependencies. `cargo audit` reports no known vulnerability in either lockfile. No package from outside was added.

On 2026-12-31 the browser was named Knowhere. The checks below and the checksum are from after that, unless a line says otherwise. The desktop checks were not repeated with the fixed tools.

**0.1.0 was published on 2027-01-01 as a [pre-release for testing](https://github.com/workingpayload/Knowhere/releases/tag/v0.1.0), although its engine is out of support and has known critical holes.** The owner of the project decided this. [Level 9](LEVEL9.md) describes the risk. A full release still needs a new engine.

## State of the tasks

| Task | State |
| --- | --- |
| Installer and reproducible build workflow | Done. The build workflow runs on GitHub and gives the same installer as the development computer. |
| Signed updates | Done. Off until an address and a key are set. |
| Publish files, checksums, components, notices | Done. The build workflow published them for the tag `v0.1.0`. The installer was downloaded again without an account and had the checksum below. |
| Fast security updates of the engine | Check and steps exist. **No update was carried out with them,** and the engine is out of support today. |
| Linux and macOS | **Not tested and not supported.** No document says otherwise. |
| Publish documentation, privacy policy, release notes | Done, in the public repository and on the release page. |

| Acceptance criterion | State |
| --- | --- |
| Installation and upgrade on a clean machine | **Open.** On a fresh Windows at GitHub, installing, starting and removing passed. An upgrade was tested on the development computer only. |
| Signed update verification | Met |
| Security patch process operational | **Open** |
| Release limitations explicit | Met, in the [release notes](releases/0.1.0.md) |

## Reproduce

```powershell
powershell -ExecutionPolicy Bypass -File release.ps1
python packaging\engine.py
python tests\update.py
python tests\install.py target\bench\setups target\bench\install.key
```

[Release a version](RELEASING.md) shows how to build the two versions for `install.py`.

## Release build

- The development computer and [GitHub](https://github.com/workingpayload/Knowhere/actions/runs/53007807046) built commit `b2b8cce`. The installer, the list of components and the notices were identical, byte for byte. Two causes of differences were removed before: each computer had its own version of the compiler and the Windows SDK, and the installer stored file times in the local time zone.
- SHA-256 of the installer: `18e81ea937040dd9aa8d47a87087d198302540684febb04354a52678129902e3`, 148 MB. It is not signed, and signing changes it.
- The program needs no Visual C++ runtime.
- The list of components names 89 packages and CEF.

## Desktop checks

| Test | Result | What it covers |
| --- | --- | --- |
| `update.py` | 21 of 21 | Offers, refusals and the start of an installer, in a debug build with a stand-in for the installer |
| `install.py` | 22 of 22 | Release builds 0.1.0 and 0.2.0 with the real installer |
| `clean_machine.ps1` | 13 of 13 | Install, start, update, refuse the older version, remove. Run here in a test folder, so it proves the script and not a clean machine. At GitHub 7 of 7, without the update and the older version. That Windows already had the Visual C++ runtime. |
| `security.py` | 51 of 51 | As in Level 9 |
| `recovery.py` | 29 of 29 | As in Level 8 |
| `suspension.py` | 42 of 42 | As in Level 8 |

In `install.py`, the browser found version 0.2.0, downloaded it after a click, closed, was updated and came back after 27 seconds with the same profile and tabs. The older version was then refused. Removing the browser kept the data, and deleted it when told to. The profile of the user was unchanged.

The browser moves the data of the old name `PrivacyBrowser` to `Knowhere` at its first start. That passed 10 of 10 checks with real programs and test data, in a script that is not part of the repository. A unit test covers the move itself. The profile of the user has not been moved yet.

`update.py` and `suspension.py` failed at first in this round. Both were defects of the tests: one copied the note "already asked today" from its own preparation into the test profile, and one expected a tab to be loaded still after opening the others had taken longer than the time limit. The build from before the name failed the second one in the same way.

## How an update is checked

- The announcement is signed with Ed25519 and names version, size, checksum and an expiry date. The public key is part of the program.
- An announcement with a wrong signature, or older than one seen before, is refused and reported.
- An expired one is reported, unless it names a version newer than the installed one. That is offered without a remark, because a newer version is better than none.
- The checksum is tested after the download and again before the installer starts.
- The installer also refuses to replace a newer version.

## Defects found and fixed

| # | Defect | Since the fix |
| --- | --- | --- |
| 1 | After "Download" in the settings, the old question stayed, and its "Continue" restarted the browser | Old update notices are removed |
| 2 | The build stopped while a virus scanner held a new file | It tries again for a minute |
| 3 | The engine check found nothing to do for a branch without support, because the next one was still a beta | It fails if the branch has no support date |

## Limitations

- The fixed build tools get no updates by themselves. [Release a version](RELEASING.md) shows how to replace them.
- The daily engine check has not run on GitHub yet.
- The installer is not signed for Windows. The step for it exists but was never tried.
- The windows of the installer were not checked by eye. All tests ran it without questions.
- If the private key is lost or stolen, installed copies cannot be given a new one except by an update signed with the old key.
- An update downloads the whole installer, 148 MB.
- All windows of all profiles must be closed for an update.
- Someone who blocks the update server can keep a user on an old version. The browser reports an expired announcement, but shows a server that cannot be reached only in the settings.
- The browser cannot be the default browser.
- The dates in `packaging\engine.json` are kept by hand.
