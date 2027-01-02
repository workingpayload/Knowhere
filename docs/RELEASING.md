# Release a version

**Pushing a version tag publishes.** The build workflow then puts the installer on the [Releases page](https://github.com/workingpayload/Knowhere/releases) without asking again. Nothing else here publishes anything.

## Before the first full release

0.1.0, 0.2.0 and 0.3.0 went out without these, as pre-releases for testing.

1. **Replace the engine.** `python packaging\engine.py` must report nothing to do. It fails today, because CEF 158 gets no more fixes.
2. Let the build workflow run, and see that its `install` job passes.
3. Add a reporting address to [SECURITY.md](../SECURITY.md).
4. Get the independent review that the [plan](../plan.md) asks for.
5. Decide on the address for updates and make the key, as described below.
6. Have the name checked. Knowhere is also a place in Marvel comics and films. Trademark registers and the Microsoft Store were not searched.

Someone who installs a version without an address never gets an update, and must install the next one by hand. That is so for 0.1.0, 0.2.0 and 0.3.0.

## The update key

Make it once, on a computer that you trust and that is not a build server:

```powershell
cargo run --locked -p browser-update --example release_key -- new E:\knowhere.key
```

It prints the public key. Put that into `update_key` in `packaging\release.json`, and the folder that will hold the files into `update_url`. The address must start with `https://` and end with `/`.

- **Whoever has the file can install programs on the computer of every user.** Keep it offline, never in the repository or on a server.
- **If it is lost, no installed copy accepts an update again.** Keep a second copy in another place.
- It is not encrypted. Put it on an encrypted drive.
- There is no way to replace it in installed copies, except by an update that it signs itself.

## Each release

Needs Rust 1.96.1, Python, [Inno Setup](https://jrsoftware.org/isinfo.php) 6.7.3 and, for the checks, the Visual Studio C++ Build Tools.

`release.ps1` does not build with the installed Visual Studio, because every computer has another version of it and the result would differ. `packaging\tools.py` fetches one fixed compiler, Windows SDK, CMake and Ninja from their official addresses, checks them against `packaging\tools.json` and puts them into `target\tools`. That is about 370 MB to download once, and 1 GB on the disk. The licence terms of Microsoft apply to its tools.

1. Raise `version` in `crates\browser-app\Cargo.toml`, run `cargo check -p browser-app`, and write the notes in `docs\releases`.
2. Run the checks:

   ```powershell
   python packaging\engine.py
   cargo fmt --all -- --check
   cargo audit
   cargo audit --file tools\cef-probe\Cargo.lock
   .\run.ps1    # makes the build that the tests use
   python tests\security.py
   python tests\recovery.py
   python tests\suspension.py
   python tests\update.py
   ```

   The build workflow runs clippy and the unit tests.
3. Build:

   ```powershell
   powershell -ExecutionPolicy Bypass -File release.ps1
   ```

   `target\release-files` then holds the installer, the list of components, the licence notices and the checksums. Compare the checksums with those in the log of the build workflow. They must be the same, unless the files are signed.
4. Test the installer on a new Windows, for example in a virtual machine. Copy the installers and `tests\clean_machine.ps1` there:

   ```powershell
   powershell -ExecutionPolicy Bypass -File clean_machine.ps1 NEW_SETUP -Previous OLD_SETUP
   ```

5. Sign the announcement:

   ```powershell
   cargo run --locked -p browser-update --example release_key -- sign E:\knowhere.key 0.2.0 target\release-files\Knowhere-0.2.0-x64-setup.exe 30 update.txt
   ```

6. Tag the commit that was tested, with `v` and the version:

   ```powershell
   git tag v0.2.0
   git push origin v0.2.0
   ```

   The build workflow builds and tests it again, which takes about half an hour, and then publishes the installer, the list of components, the licence notices, the checksums and the notes from `docs\releases`. It publishes nothing if a check fails, the tag and the version differ, or the notes are missing. While `packaging\engine.py` finds something to do, the release is marked as a pre-release.
7. Compare the checksums on the Releases page with yours. If your files are signed for Windows, replace those of the release with them.
8. Upload the installer to the address for updates first, and `update.txt` last.
9. Sign a new `update.txt` for the same version before the 30 days are over. Otherwise browsers report that the server is out of date.

**A bad version cannot be taken back.** Installed copies refuse older versions. Publish a repaired one with a higher number.

## Sign for Windows

Without a certificate Windows warns about an unknown publisher. With one in the certificate store:

```powershell
powershell -ExecutionPolicy Bypass -File release.ps1 -SignWith THUMBPRINT
```

**This was never tried,** because there is no certificate. Test the result before publishing.

## Security updates of the engine

The goals for the time to a fix are in [SECURITY.md](../SECURITY.md).

1. `.github\workflows\engine.yml` checks each morning and fails if there is something to do.
2. Change the version of `cef` in `crates\browser-app\Cargo.toml` and in `tools\cef-probe\Cargo.toml`, and run `cargo update -p cef` in both workspaces.
3. Delete the old version in `target\cef-sdk`. Compare the API hash as described in the [diagnostics](ENVIRONMENT_DIAGNOSTICS.md).
4. Run all checks, then release.
5. When CEF starts a new long-term branch, add its last day to `packaging\engine.json`.

If there is no matching `cef` crate, stop offering the download and say why.

## Security updates of the build tools

Parts of the C++ runtime end up in the browser, so a fixed compiler also needs updates. Nothing checks for them. Look before each release:

1. The list that <https://aka.ms/vs/17/release/channel> points to names the packages `Microsoft.VC.14.44.17.14.*` with their addresses and checksums. The Windows SDK is on nuget.org as `Microsoft.Windows.SDK.CPP` and `Microsoft.Windows.SDK.CPP.x64`, CMake and Ninja are on pypi.org.
2. Change the entries in `packaging\tools.json`. The next build fetches the new files and starts from scratch. Older folders in `target\tools` can be deleted.

## Test install, update and removal

`tests\install.py` needs two versions that take updates from this computer.

1. Make a key: `cargo run --locked -p browser-update --example release_key -- new target\bench\install.key`
2. Save this as `target\bench\install.json`, with the key that was printed:

   ```json
   {
     "update_url": "http://127.0.0.1:18574/",
     "update_key": "PUBLIC KEY",
     "app_name": "Knowhere Test",
     "app_id": "5E1D1C5E-7E57-4B52-9C55-000000000001"
   }
   ```

3. Build 0.1.0, then 0.2.0 from a copy of the source with that version:

   ```powershell
   powershell -ExecutionPolicy Bypass -File release.ps1 -Settings target\bench\install.json -Output target\bench\setups
   ```

4. Run `python tests\install.py target\bench\setups target\bench\install.key`.

Never publish these versions.
