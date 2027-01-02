# Level 3 verification, Windows x64, 2026-12-27

Same toolchain and commands as [Level 1](LEVEL1.md). Format, clippy with warnings denied, workspace tests and build pass with the locked dependencies. Unit tests cover rule matching, scriptlet parsing, list installation and rollback, settings and the background worker. How the filter connects to CEF is described in [Request interception](REQUEST_INTERCEPTION.md).

## Desktop checks

These are observed checks of the real window with disposable profiles, separate from the Cargo suite. Temporary helpers drove the browser on a separate Win32 desktop. A loopback server served test pages and filter lists and logged every request that reached it. "Blocked" below means that the server never received the request.

| Check | Observed result |
| --- | --- |
| Resource types | Test ads were blocked as image, script, stylesheet, XHR and iframe, while similar resources without a matching rule loaded. |
| Redirects | A permitted URL that redirected to an ad was requested. The ad was not. |
| Subframes and workers | Ads were blocked in same-site and cross-site frames and in dedicated, shared and service workers. |
| Rule options | Exception rules, `$domain=` and a custom rule with `$important` behaved as written. |
| Cosmetic rules | Site-specific, generic, exception and has-text rules worked, also for elements added later, in both frame types and under a policy of `style-src 'none'`. |
| Scriptlets | `set-constant` ran before the page's first script in a page, a cross-site frame and a srcdoc frame. The two abort scriptlets raised an error in the page, and `no-setTimeout-if` cancelled only the matching timer. The page could not see the filter's message channel. |
| Custom rules | Rules edited in Notepad applied after "Reload custom rules". |
| Site and global switches | Both turned network, cosmetic and scriptlet rules off and on, and the page reloaded. A site choice survived a restart. A choice made in a private tab was not saved, did not affect regular tabs and ended with the last private tab. |
| Counters | The page count matched the test ads that never reached the server. It stayed at 0 on an allowed site. |
| Updates and rollback | A valid update was installed. An HTML page, a list with fewer than half the previous rules, a list over 16 MB and an unreachable server were refused with a message, and the old rules stayed active. A damaged list file fell back to the previous list and recovered at the next update. A failed first download was retried without user action. |
| Tabs | New, duplicated, reopened, popup and private tabs had their rules on the first page. Back and Forward, the back-forward cache and the leave prompt still worked. |
| Shutdown | Normal closes, including one during a download, exited 0 with no browser_app process left. |

Seven public sites were opened with a copy of EasyList (86,029 rules). All seven rendered without visible breakage on the pages viewed. Counts depend on the ads served that day.

| Site | Blocked requests |
| --- | --- |
| Speedtest | 20 |
| BBC News | 9 |
| Stack Overflow | 2 |
| The Guardian (cookie dialog only), Wikipedia, GitHub, DuckDuckGo | 0 |

With Speedtest allowed, the shield showed "Shield off", nothing was blocked and an ad placement returned.

Two defects were found and fixed. The first page of a restored tab could load before its rules were ready. After a failed first load in a duplicated tab, Back led to a blank page.

## Filter list download

The default list was downloaded from easylist.to once in two attempts with the default settings. The first attempt stalled past the limit, then 60 seconds, and a separate `curl` request to the same address also stalled for more than seven minutes. The limit is now 3 minutes, and a browser without a list tries again every 15 minutes. The retry was checked with shortened times. Until a download succeeds, only custom rules apply and the shield menu says so.

## Licenses

adblock-rust 0.14.0 and its cssparser and selectors dependencies use MPL-2.0. EasyList is offered under GPLv3 or CC BY-SA 3.0. The browser downloads it and does not bundle it. Review both before distribution.

## Limitations

- This does not block every ad. Results depend on the list, and ads served from the site's own address or drawn by its own scripts may remain.
- Top-level pages are never blocked. WebSocket connections are not filtered, as Level 4 testing showed.
- `$csp`, `$removeparam`, `$popup` and `$document` exceptions have no effect. A `$redirect` rule blocks the request without supplying a replacement.
- Cosmetic rules do not reach into shadow DOM. Only the procedural operators has-text (plain text), min-text-length and upward are supported.
- Only five scriptlets exist: `set-constant`, `abort-on-property-read`, `abort-on-property-write`, `no-setTimeout-if` and, since 0.3.0, `skip-player-ads`. They need a named site. The EasyList copy tested contained none, so they act only for the built-in YouTube rules, custom rules or another list.
- In scriptlet rules, `name.*` matches one or two suffix labels without consulting a public suffix list.
- `||host/path` does not match a URL with an explicit port. Use `||host^*/path`.
- A blocked image or frame can leave an empty box. A blocked preload can be counted twice.
- Requests from shared and service workers appear only in the total since the browser started.
- The filter uses Chromium's DevTools channel inside the browser process. No debugging port is opened, but a page may be able to detect the channel through known console tricks.
- EasyPrivacy, cookie controls and other tracker protection came with [Level 4](LEVEL4.md).
- Long sessions, high load and sign-in or payment flows were not tested.
