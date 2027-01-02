# Knowhere

A single-window Windows x64 browser built with Rust, CEF Views and Chromium. It has horizontal and vertical tabs, tab groups, split screen, private tabs, session restore, light and dark themes with a glass look that follows the color of the site, a command palette, history, bookmarks, downloads, an offline start page, an address and search bar, navigation controls, connection status, local preferences, separate profiles, permission questions, and a shield that blocks ads, known trackers and third-party cookies and prefers encrypted connections.

## Install, update and remove

**[Download the test version](https://github.com/workingpayload/Knowhere/releases).** It is not for everyday browsing: the bundled Chromium is out of support and has known critical holes. [Release a version](docs/RELEASING.md) describes how to build the installer yourself.

The installer works for the current Windows user and needs no administrator. It is not signed, so Windows warns about an unknown publisher. It refuses to replace a newer version, and asks you to close the browser if it is open.

A copy that was built with an update address asks once a day whether there is a new version. It downloads and installs nothing before you agree, and it accepts only files signed with the key of the project. "Look for a new version of the browser every day" in Settings turns this off. The version is shown there too. **The current settings have no address, so nothing is updated.**

Remove the browser in the Windows settings under "Apps". You are asked whether to delete your data as well.

Windows cannot use it as the default browser, because it does not accept addresses from other programs. See the [privacy policy](PRIVACY.md) and the [release notes](docs/releases/0.3.0.md).

## Run from the source

Use Windows PowerShell from the checkout. Install stable Rust for x86_64-pc-windows-msvc and Visual Studio C++ Build Tools with the Windows SDK, CMake and Ninja. Keep the checkout path short. Cargo needs network access on the first build.

```powershell
.\run.ps1
```

The launcher selects the x64 developer shell when needed, builds the locked workspace application and runs the CEF bootstrap paired with browser_app.dll. The first build downloads CEF and compiles its C++ wrapper. Keep the executable, DLLs, locales and resources together. Close the window normally to save settings. A second launch raises the running window and exits with code 3.

Use Ctrl+L to focus the address bar. Press Enter to navigate or Escape to restore the current address. The refresh button changes to Stop during a load. The connection label uses Chromium’s navigation entry and certificate status. It describes the connection and makes no claim about a site's trustworthiness. For a long site name it shows the end, which is the part that tells who owns it.

## Tabs and sessions

| Action | Shortcut |
| --- | --- |
| New tab, new private tab | Ctrl+T, Ctrl+Shift+N |
| Close tab, reopen closed tab | Ctrl+W or Ctrl+F4, Ctrl+Shift+T |
| Duplicate tab | Ctrl+Shift+K |
| Next or previous tab | Ctrl+Tab, Ctrl+Shift+Tab |
| Select tab 1 to 8, or the last tab | Ctrl+1 to Ctrl+8, Ctrl+9 |
| Move tab left or right | Ctrl+Shift+Page Up, Ctrl+Shift+Page Down |
| Back, forward, home, reload | Alt+Left, Alt+Right, Alt+Home, F5 or Ctrl+R |

The tab menu offers the same tab actions. It also pins tabs, puts them in named, colored groups that can be collapsed, and shows two tabs side by side. In a narrow window the two pages are stacked. A window holds up to 64 tabs. When they do not fit, the strip shows the tabs around the active one. Closing the last tab closes the window.

Regular tabs are saved to `%LOCALAPPDATA%\Knowhere\session.json` as they change and return at the next start, including after a crash. Each page loads when its tab is first selected. The file holds the addresses of open tabs, their pins and groups, and up to 20 recently closed tabs. A split screen is not saved. An unreadable file stops startup with code 5 and is left intact. Rename it to start fresh.

**Regular tabs keep cookies, site storage and cache on disk between runs.** Private tabs use a separate context in memory. They share it with each other, are never saved or reopened, and lose their data when the last private tab closes. Private tabs do not hide traffic from websites, the network or the operating system.

A page can open a new tab only in response to a click or key press. It opens in the opener's regular or private context, without access to the opener page. Some sign-in and payment popups that depend on that access will not work.

Passwords and form entries are not saved.

## Everyday features

| Action | Shortcut |
| --- | --- |
| Bookmark this page, show bookmarks | Ctrl+D, Ctrl+Shift+O |
| Show history, show downloads | Ctrl+H, Ctrl+J |
| Find in page, next or previous match | Ctrl+F, F3, Shift+F3 |
| Larger, smaller, normal size | Ctrl+Plus, Ctrl+Minus, Ctrl+0 |
| Print | Ctrl+P |

The menu button at the right end of the toolbar offers the same actions, bookmark import and export, search engines and the "Save history" switch.

- **History** covers regular tabs and is kept for 90 days. "Save history" turns it and the download list off.
- **Bookmarks** use the HTML format that other browsers read and write. A bookmark made in a private tab is saved.
- **Suggestions** in the address bar come only from your history and bookmarks, also in private tabs. Nothing you type is sent anywhere before you press Enter.
- **Downloads** go to the Windows Downloads folder under a safe, unused name. The browser never opens them. It asks before saving programs, scripts, installers, disk images and similar risky types, and files sent without encryption. Three run at the same time and the others wait, which the settings can change. You can pause and resume them, also after the connection broke, until the browser or their tab closes. A private download is not listed after the private tabs close, but its file stays.
- **Search engines** need an HTTPS address that ends with a parameter for the words, such as `https://example.org/find?q=%s`.
- **Zoom** is remembered per site for regular tabs.

See the [limitations](docs/LEVEL5.md).

## Appearance and keyboard

Open "Settings" from the menu or the palette to choose the light or dark theme, or the one Windows uses, and to show the tabs at the side. Its search field finds settings by name.

| Action | Keys |
| --- | --- |
| Command palette | Ctrl+Shift+P |
| Next or previous part of the window | F6, Shift+F6 |
| Move among tabs or in a list | Arrow keys, Home, End |
| Close the focused tab | Delete |
| Back to the page | Escape |

The palette finds commands and open tabs. Type a few letters and press Enter. Commands without a shortcut, such as pinning a tab, can be run from there.

See the [limitations](docs/LEVEL6.md).

## Memory and processor use

A tab that was in the background for 5 minutes is paused. It stays in memory but does nothing until you select it. "Tabs in the background" in Settings offers:

| Choice | Effect |
| --- | --- |
| Always keep running | Nothing is paused |
| Pause after 5 minutes | The default. Nothing on the page is lost. |
| Pause, then unload after an hour | Also frees the memory. The page is loaded again when you select the tab. |

Tabs that play sound, use the camera or microphone, download a file, wait for an answer or contain something you entered keep running. So do pinned tabs, sites that may send notifications, and other tabs of the site you are looking at. A page that asks before it closes, the result of a form and a tab with a history can be paused but are not unloaded by themselves. Background work of other pages, such as an upload or a muted video, stops while they are paused.

"Memory and processor use" in the menu shows what each tab uses and why it keeps running. "Unload" frees the memory of one tab, "Unload the other tabs" of all that can be loaded again. The figures come from Chromium and stay on this computer.

If a page stops working, the bar above it says so and offers to reload it. If the page in front does not answer for about 15 seconds, you can stop it or wait.

See the [measurements and limitations](docs/LEVEL8.md).

## Shield

The Shield button shows how many requests were blocked on the current page. Its menu lists the blocked hosts and has four switches, each for the current site or for all sites:

| Switch | Effect |
| --- | --- |
| Block ads | Uses EasyList, built-in rules for YouTube and your custom rules |
| Block trackers | Uses EasyPrivacy |
| Block third-party cookies | Other sites embedded in a page get no cookies |
| Use encrypted connections first | Loads HTTP addresses over HTTPS. If that fails, asks before loading the page without encryption. |

Changing a switch reloads the page. Turn one off for a site if something there stops working, such as an embedded sign-in. A site choice made in a private tab is not saved. An amber "Shield !" means that a protection could not be applied. The menu says which one.

"Site settings" lists the sites where a protection is off or a permission was answered, and undoes either. "Reset all..." does so for every site after asking.

"Privacy report" shows counts of requests that this browser measured since it started, and how many entries your history, downloads and bookmarks hold. The request counts stay in memory, and private tabs have their own. They count requests, not trackers or people, and leave out blocked cookies.

"Inspect requests" lists the latest requests of the page and why they were blocked. The list stays in memory. "Filter lists" updates the lists and opens your custom rules.

Pages with an invalid certificate cannot be opened over HTTPS.

**The browser contacts easylist.to to download both filter lists.** It does so when no usable list exists or a list is more than four days old, and when you choose "Update filter lists now". The request carries no cookies. Until the first download succeeds, only custom rules apply and trackers are not blocked. A failed or suspicious update leaves the working list in place.

Custom rules use Adblock Plus syntax, one per line. Choose "Edit custom rules", save the file, then choose "Reload custom rules". For example:

```text
||ads.example.com^
@@||ads.example.com/needed.js
example.com##.banner
```

The shield keeps its files in `%LOCALAPPDATA%\Knowhere\Filters`:

| File | Content |
| --- | --- |
| `custom.txt` | Your rules |
| `settings.json` | Switches, site choices, permission answers, `list_url`, `tracker_url` and `dns_server`. Edit it only while the browser is closed. Addresses must use HTTPS, or HTTP on this computer. |
| `list.txt`, `trackers.txt` and their `.previous.txt` copies | Current lists and the ones before them |
| `engine.dat`, `trackers.dat` | Compiled rules, rebuilt when needed |

Site choices are stored in `settings.json` and show that you visited those sites. On YouTube, a video may start up to about 30 seconds late in place of an ad, and a change by YouTube can bring ads back. Some ads and trackers will remain. See the limitations of the [ad blocker](docs/LEVEL3.md) and the [privacy shield](docs/LEVEL4.md).

## Advanced privacy

These choices are in "Settings". **None of them makes you anonymous.**

| Setting | Default | Other choices |
| --- | --- | --- |
| WebRTC, used for calls | Websites learn only the address they see anyway | No direct connections, which breaks most calls, or no limits |
| DNS, which looks up site names | The server of Windows, encrypted only if Chromium knows how | A secure server, either with a silent fallback to unencrypted DNS or without any fallback |
| Block reading canvases and 3D graphics | Off | On after a restart. Makes some fingerprinting harder and breaks some pages. |
| Location, camera, microphone and other permissions | Sites have to ask. The list of installed fonts and motion sensors are blocked. | Block or let sites ask, for each permission |

Quad9, Cloudflare and Mullvad are offered as secure DNS servers. The one you choose sees the names of the sites you visit.

When a site asks for a permission, choose Allow or Block. The answer is saved for that site, except in private tabs. Dismiss saves nothing. Use "Site settings" to forget an answer.

"Profiles" in the menu adds and opens profiles, each with its own window, cookies, history, bookmarks and settings. To start one directly, build once and run:

```powershell
.\target\cef-probe\debug\browser_app.exe --profile=Work
```

Profiles are kept in `%LOCALAPPDATA%\Knowhere\Profiles`. They share the IP address and the Downloads folder, so websites may still link them.

Before it was named Knowhere, the browser kept everything in `%LOCALAPPDATA%\PrivacyBrowser`. The first start moves that folder, with all profiles, to the new place. Close every window of the old version first, otherwise the start stops with code 5 and nothing is moved. If a `Knowhere` folder already exists, the old one is left alone.

See the [measurements and limitations](docs/LEVEL7.md).

## Delete browsing data

Choose "Delete browsing data" in the Shield menu:

| Choice | Deletes |
| --- | --- |
| Data of this site | Cookies and storage of the current site |
| Cookies of all sites | All cookies. You will be signed out. |
| Cached files | The cache |
| Closed tabs | The list of recently closed tabs |
| History of the last hour | Pages last visited in the past hour |
| Whole history | All visited pages and the saved zoom of each site |
| Download list | The list. The files stay. |
| Everything, then close | All of the above, open tabs, site choices, permission answers and everything else that Chromium stored in this profile. Settings, bookmarks, downloaded files and filter lists stay. |

Deleting history does not delete cookies, cached files, open tabs or closed tabs. These also show which sites you visited. Chromium's own lists of visited sites, downloads and form entries are deleted when the browser closes, or at the next start after a crash.

## Preferences

After the first normal exit, edit `%LOCALAPPDATA%\Knowhere\preferences.json` while the browser is closed. For example:

```json
{
  "width": 1120,
  "height": 760,
  "maximized": false,
  "home": null,
  "search_url": "https://duckduckgo.com/",
  "search_parameter": "q",
  "engines": [],
  "save_history": true,
  "theme": "system",
  "vertical_tabs": false,
  "sleep": "pause",
  "check_updates": true
}
```

Use UTF-8 without a BOM. Width and height are device-independent units. The minimum is 640 by 400. Use null for the offline page or an absolute HTTP(S) URL for home. Theme is "system", "light" or "dark". Sleep is "off", "pause" or "unload". Search uses one encoded query parameter on an HTTPS endpoint without embedded credentials, query or fragment. Invalid settings stop startup with code 5 and leave the file intact. Correct the file or back it up and rename it to restore defaults. Code 6 indicates a save failure. Code 7 means that a new version could not be started, and the installed one is unchanged.

The CEF root directory is under the same local profile. History and the download list are in `history.sqlite`, bookmarks in `bookmarks.sqlite`. Neither is encrypted. No application telemetry is enabled. Chromium downloads its own components, such as certificate revocation and safety lists, from Google while the browser runs. CEF and Windows may retain local data. There was no independent security audit. **Its Chromium version no longer gets security fixes.** See [Security](SECURITY.md).

## Verification and maintenance

- [Security policy and threat model](SECURITY.md)
- [Release a version](docs/RELEASING.md)
- [Level 10 checks and limitations](docs/LEVEL10.md)
- [Level 9 security checks and limitations](docs/LEVEL9.md)
- [Level 8 benchmarks, checks and limitations](docs/LEVEL8.md)
- [Level 7 checks and limitations](docs/LEVEL7.md)
- [Level 6 checks and limitations](docs/LEVEL6.md)
- [Level 5 checks and limitations](docs/LEVEL5.md)
- [Level 4 checks and limitations](docs/LEVEL4.md)
- [Level 3 checks and limitations](docs/LEVEL3.md)
- [Level 2 checks and limitations](docs/LEVEL2.md)
- [Level 1 checks and limitations](docs/LEVEL1.md)
- [CEF environment, version pins, diagnostic probe and earlier blockers](docs/ENVIRONMENT_DIAGNOSTICS.md)
- [Request interception points](docs/REQUEST_INTERCEPTION.md)
- [Plan](plan.md) and [code map](codemap.md)

`python packaging\engine.py` tells whether the engine still gets security fixes and which builds exist. Offer a build with an outstanding critical security fix only as a pre-release for testing.

## Licence

[Mozilla Public License 2.0](LICENSE). The installer also contains the work of others under their own licences, listed in `THIRD-PARTY-NOTICES.txt` and `CHROMIUM-CREDITS.html` in the program folder.
