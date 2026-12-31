# Level 7 verification, Windows x64, 2026-12-28

Same toolchain and commands as [Level 1](LEVEL1.md). Format, clippy with warnings denied, workspace tests and build pass with the locked dependencies. Measured with CEF 158.0.7, Chromium 158.0.8127.108.

Nothing here makes you anonymous. Websites still see your IP address and can recognise a browser by many details that cannot be changed.

## Reproduce

```powershell
python tests\privacy_server.py out.jsonl
```

Open `http://127.0.0.1:18560/?label=first` and the same page on `http://localhost:18560/`, which counts as another site. The page measures the fingerprint in the page and in a worker, lists WebRTC addresses and has a button for each permission. Results are added to `out.jsonl`. `/?quiet` shows only the buttons and `/frame` puts the other site in a frame.

For camera, microphone and local network checks, start a debug build with `KNOWHERE_TEST_PERMISSIONS=1`. It replaces the camera and microphone with simulated ones and treats port 18562 as the internet. Release builds ignore it.

## Fingerprinting

Without limiting, the canvas, audio, WebGL and WebGPU values were the same after reloads and restarts, on both sites, and in page and worker.

| Candidate | Observed result | Decision |
| --- | --- | --- |
| `disable-reading-from-canvas` | Reading a 2D canvas failed in page and worker | Used by the switch |
| `disable-3d-apis` | WebGL and WebGL 2 unavailable. Needed because WebGL could still be read otherwise. | Used by the switch |
| `disable-features=WebGPU,WebGPUService` | No adapter | Used by the switch |
| `disable-blink-features=WebGPU` | No effect | Rejected |
| `NoisedCanvasReadback`, `fingerprinting_protection_enabled` | No effect in CEF | Rejected |
| `ReduceAcceptLanguage` | JavaScript and the request header disagreed, which is itself a mark | Rejected |
| `intl.accept_languages` | No effect | Rejected |
| `disable-gpu` | Only changed the graphics name to Microsoft Basic Render Driver | Rejected |
| Audio, processor count, memory, screen, time zone | No supported mitigation found | **Not protected** |
| Installed fonts through `queryLocalFonts` | Blocked by default. Fonts can still be detected by measuring text. | Permission default |
| Motion and light sensors | Were allowed without asking. Now blocked by default. | Permission default |

No values are randomized.

## Desktop checks

These are observed checks of the real window with a disposable profile, separate from the Cargo suite.

| Check | Observed result |
| --- | --- |
| Limiting | Off by default. The switch said "after a restart" and changed nothing before it. Afterwards it applied to both sites, workers and private tabs. Audio was unchanged. Wikipedia, rust-lang.org, OpenStreetMap, GitHub and BBC News loaded. |
| WebRTC, default | Only the address that websites see anyway. A call within the same page did not connect. |
| WebRTC, no limits | Local addresses were hidden behind random names until the site was allowed to use the camera. Then **all local and IPv6 addresses were visible**. The default did not show them even then. |
| WebRTC, no direct connections | No addresses, and no packets reached the STUN server, also with the camera and in private tabs. |
| DNS, only secure | With a server that does not answer, pages failed and said that unencrypted DNS was not used. Quad9 loaded a page. Mullvad could not be reached from the test network and failed the same way. |
| DNS, secure preferred | With the same dead server, pages loaded over unencrypted DNS **without a message**. The setting says so. |
| Permissions | Location, camera, microphone, notifications, clipboard and local network asked first. Allow, Block and Dismiss worked with mouse and keyboard, and answers were kept per site after a restart. MIDI and screen sharing were refused. |
| Permission defaults | "Block" and "Let sites ask" applied without a restart. A site that was already allowed stayed allowed. |
| Questions | Leaving the page withdrew the question. Clicks in the first moments after it appeared were ignored. A question from a frame named the frame. |
| Private tabs | Answers were separate, never saved and gone with the last private tab. |
| Site settings | "Forget" made a site ask again. "Reset all..." asked first and cleared every answer. |
| Profiles | Two ran at once with separate cookies, storage, history, settings and answers. Deleting everything in one left the other running with its data. Unsafe names ended with code 5 and a second start of a running profile with code 3. |
| Older settings | A file without the new fields loaded with the defaults. |

## Defects found and fixed

- Clipboard access failed after "Allow", because the page did not have the focus. The page now gets the focus before the answer.

## Limitations

**Fingerprinting**
- Limiting breaks pages that read canvases or use 3D graphics, such as image editors, some maps and games. It applies to all sites and needs a restart.
- A browser that refuses these is rarer, so the refusal can itself be used to recognise you.

**WebRTC**
- The default can break calls between devices on the same network. "No direct connections" breaks most calls.

**DNS**
- With the default, the server of Windows is used, and encrypted only if Chromium knows how. The browser does not show which was the case.
- The provider of a secure DNS server sees the names you look up, and websites are still visible to the network by address.
- Another server can only be set as `dns_server` in `settings.json`. Its own name is looked up without encryption.

**Permissions**
- An answer counts for the site in the address bar, also when a frame asked.
- Forgetting an answer reloads only the active page. Other tabs keep a camera or microphone they already use.
- Private tabs do not take over answers from regular tabs.
- Screen sharing, MIDI, idle detection and window placement are always refused.
- Closing a question without an answer lets the page ask again.

**Profiles**
- Profiles share the IP address, the fingerprint and the Downloads folder. Websites can still link them.
- They are not protected from each other or from other programs of the same Windows user.
- A profile can only be deleted by removing its folder while it is closed.

Real cameras, microphones and video call services were not tested. Once during an automated run the command palette and the privacy report did not show. The same steps worked in four later runs, and the cause was not found.
