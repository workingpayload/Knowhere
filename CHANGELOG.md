# Changelog

## 0.3.0, pre-release, 2027-01-02

- Downloads can be paused and resumed, one by one or all together. If the connection breaks, the part that arrived is kept and the download can go on from there, as long as the server allows it.
- Three downloads run at the same time and the others wait. Settings offer one, three, five or all, and "Start now" starts a waiting one at once.
- The download list shows a progress bar and the time left, and can show one type of file.
- Video ads on YouTube are removed from the first page and jumped over in later videos. Before, the first videos after a start usually had ads. YouTube can still hold back a video for up to about 30 seconds in place of an ad.
- The mark of the selected tab slides to the next one and stretches on its way, in the strip and in the column. It follows at once if you switch again, and stays still when animations are off in Windows.
- Fixed texts that lost their color after switching tabs. "Not secure" could appear in the green of a secure connection, and the titles of other tabs in the color of the selected one.
- Several `set-constant` rules for the same object now all apply. Before, only the last one did.

## 0.2.0, pre-release, 2027-01-01

- Gave the window a new look: glass bars, tabs, lists and menus above a soft light. The light takes the color of the current site's icon and has its own color for private tabs. Colors that say something about security never follow the site. Plain colors replace the glass when transparency is off in Windows or a high contrast theme is on.
- Redesigned the start page. It continues the light of the toolbar and has buttons for bookmarks, history, search, downloads and a private tab. In private tabs it says what they do and do not hide. It still works offline and runs no scripts.
- Gave the browser a new icon, and its window now shows it instead of the one of Chromium.
- New tabs no longer flash white before the start page appears.
- Menus stay inside the window, and a second click on their button closes them.

## 0.1.0, pre-release, 2027-01-01

- Established the Level 1 Rust workspace and single-page command/event model. Added tested address parsing, configurable in-memory search and home targets, navigation controls and page state transitions.
- Added a local JavaScript and CSS layout fixture for the pending CEF proof. Only script syntax has passed verification.
- Added bounded preference file I/O and verified replacement across a writer process exit. Fixed search fallback for malformed addresses containing spaces and verified custom home commands.
- Verified the isolated Windows Rust CEF rendering probe with sandboxed renderers, local CSS and JavaScript, HTTPS and normal shutdown.
- Added the single-window CEF Views browser, dark native toolbar, offline start page, navigation and connection indicators, validated JSON preferences and Windows launcher. Verified Level 1 on Windows x64.
- Added tabs with independent navigation, favicons, loading state, shortcuts and recently closed tabs. Added session restore with crash recovery, memory-only private tabs and gesture-only popups that open as tabs without opener access. Regular cookies and site storage now persist on disk between runs. Verified Level 2 on Windows x64.
- Added an ad blocker based on adblock-rust and EasyList, with network, cosmetic and scriptlet rules, custom rules, per-site and global switches, a shield menu with real counts, and list updates that keep the last working list. The browser now contacts easylist.to. Verified Level 3 on Windows x64.
- Added tracker blocking with EasyPrivacy, third-party cookie blocking, HTTPS-first navigation that asks before using HTTP, a request inspector, per-site switches and deletion of browsing data. Verified Level 4 on Windows x64.
- Added history, bookmarks with import and export, local address suggestions, downloads, find in page, zoom, printing, search engine choice and deletion of history and the download list. Verified Level 5 on Windows x64.
- Chromium's own lists of visited sites and downloads are now deleted when the browser closes. "Everything, then close" now also deletes site choices.
- Fixed a blank page and ignored keyboard when the browser started behind another window.
- Fixed "Everything, then close" ending with code 6 once Chromium had downloaded its password word list.
- Security: closed a certificate warning bypass that existed since Level 1. Typing Chromium's hidden phrase on the warning loaded the page.
- Failed pages are no longer retried automatically.
- Added vertical tabs, pinned tabs, tab groups, split screen, light and dark themes, a command palette, searchable settings, a list of site settings and a privacy report with locally measured counts. The whole window can be used with the keyboard. Verified Level 6 on Windows x64.
- Fixed pages of hidden tabs being exposed to screen readers.
- Added permission questions with defaults and answers per site, WebRTC and secure DNS choices, a switch that blocks reading canvases and 3D graphics, and separate profiles. Verified Level 7 on Windows x64.
- WebRTC now shows websites only the address they see anyway, and motion sensors and the list of installed fonts are blocked. All three can be changed in Settings.
- Added pausing of tabs in the background, optional unloading after an hour, a list of memory and processor use, and notices for pages that crash or hang. Tabs in use are left alone. Verified Level 8 on Windows x64.
- The window now shows about 40% sooner, the first page about 20% sooner, and requests take about 20% less processor time.
- Fixed pages that could load without cosmetic rules and scriptlets while the browser started. Blocking of requests was not affected.
- Security: Chromium stored form entries of regular tabs in clear text. This is off now, and entries from earlier versions are deleted at the next start.
- Security: more risky file types are asked about before saving, long names can no longer hide a program, and answers count only half a second after a question appears.
- Security: long addresses and titles can no longer hide or reverse the site name. "View source" was removed, because it wrote pages to a temporary file.
- Fixed the notice about a finished download cancelling another download that was waiting for an answer.
- Added a threat model, a security update policy and security tests. Level 9 is not fully accepted: the bundled Chromium 158 is out of support, and no independent review has taken place.
- Added an installer for the current Windows user, with a licence, notices, a list of components and checksums. Builds on different computers give the same installer, byte for byte.
- Added signed updates that ask before downloading and installing, and refuse older versions. They are off until an address and a key are set.
- Added a daily check of the engine for missing security fixes, build workflows, a privacy policy and release notes. The build workflow runs on GitHub, and publishes the installer of a tagged version. The daily check has not run there yet.
- The project is now under the Mozilla Public License 2.0. This version is for testing only: Chromium 158 is out of support.
- The browser is now called Knowhere. The first start moves existing profiles from the old folder, `PrivacyBrowser`, to `Knowhere`.
