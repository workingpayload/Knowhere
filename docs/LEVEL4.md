# Level 4 verification, Windows x64, 2026-12-28

Same toolchain and commands as [Level 1](LEVEL1.md). Format, clippy with warnings denied, workspace tests and build pass with the locked dependencies.

## Desktop checks

These are observed checks of the real window with disposable profiles, separate from the Cargo suite. A loopback server served pages on several `*.localhost` sites, which count as different sites, and logged every request with its cookies. "Blocked" means that the server never received the request or the cookie. Public test sites were used for certificates and redirects.

| Check | Observed result |
| --- | --- |
| Trackers | Script, image, beacon and fetch requests to a listed tracker were blocked. Switching the feature off for one site or for all sites let them through, and other sites kept their protection. |
| Third-party cookies | Blocked in images, frames, fetch, redirects, WebSocket handshakes and `document.cookie`, in regular and private tabs and after a restart. First-party cookies kept working. An exception applied only to the chosen site. |
| Storage in frames | An embedded site kept separate local storage for each top-level site and could not see the storage from direct visits. |
| HTTPS first | HTTP addresses were loaded over HTTPS where available. Missing or broken TLS, an invalid certificate, a server silent for 10 seconds and a redirect back to HTTP each stopped with an explanation and "Continue without encryption". An address typed with `https://` never got that offer. |
| HTTP consent | It applied to one host, was not saved, did not carry over between regular and private tabs, and ended with the browser or the last private tab. |
| Certificate errors | Self-signed, expired, wrong-host and untrusted-root certificates were refused. The warning offered no way to go on, and Chromium's hidden bypass phrase no longer works. |
| Private data | While the browser was open, after it was killed and after a normal exit, no private address or page word was found in the profile. While it was open, 28 locked files could not be read. The two later scans read every file. Site choices made in private tabs were not saved. |
| Deleting data | One site: its cookies and local storage were gone, another site's were kept. All cookies: gone on two sites. Cached files: a page came from the cache before and from the server after. Closed tabs: gone from the session file. |
| Everything, then close | The browser closed with code 0 in about 2 seconds. Only preferences, shield files and an empty Chromium log were left. A wipe interrupted earlier was completed at the next start. |
| Inspector | Rows matched the requests of the test pages, including the reason for each block. |
| Earlier levels | Tabs, restore, leave prompt, page rules, content security policy and workers still behaved as before. |

With the real lists, The Guardian, GitHub and YouTube opened without visible breakage on the first page. The Guardian page showed 13 requests blocked by the tracker list. Counts depend on the day and include Chromium's repeated attempts.

## Defects found and fixed

- **Certificate bypass, present since Level 1.** Typing Chromium's bypass phrase on a certificate warning loaded the page. The browser now clears certificate exceptions before every top-level load.
- CEF silently refused preferences when no error buffer was passed, so the first cookie policy had no effect. A refused setting now appears in the shield menu.
- Chromium's own HTTPS upgrade ran before this browser's on the default port. HTTP-only sites ended on a blank page without an offer. It is now off.
- Chromium's silent retries of failed pages removed the offer and the error state. They are now off, so a failed page needs a manual reload.
- "Everything, then close" failed because Chromium holds its empty log file open.

## Limitations

**Trackers and cookies**

- WebSocket connections to listed trackers are neither blocked nor shown. CEF does not report them. Their third-party cookies are blocked.
- Lists do not cover every tracker. First-party tracking, fingerprinting and link decoration are not addressed.
- Partitioned (CHIPS) cookies are blocked too. Some embedded sign-ins, payments and players need an exception for the site.
- Partitioned storage still lets an embedded service recognise you within one top-level site.
- Private tabs follow the site choices saved from regular tabs.

**HTTPS**

- Only top-level pages are upgraded, and only GET requests. Form submissions to HTTP addresses are sent as they are.
- `localhost` addresses are not upgraded. A site that answers over HTTPS with an HTTP error page counts as reachable.
- Consent covers all ports of a host.
- There is no way to open a site with an invalid certificate over HTTPS. The offer to use HTTP instead appears only if you did not type `https://`.
- The certificate warning is Chromium's page. Its "Learn more" link opens a Google help page.

**Data on this computer**

- Regular browsing leaves traces that this browser does not show: Chromium keeps visited addresses in its own history, cache and usage database under `CEF`. "Cookies of all sites" and "Data of this site" do not remove them. "Everything, then close" does. Changed in [Level 5](LEVEL5.md).
- While the browser runs, storage other than cookies can only be deleted one site at a time.
- Site choices and custom rules are settings and survive every deletion. They can show which sites you visited. Since Level 5, "Everything, then close" deletes site choices.
- Deleted files are not overwritten and may be recoverable from the disk or from backups.
- Private browsing does not cover Windows: the DNS cache, page file, hibernation file, crash dumps, fonts, printing and downloaded files can keep traces. Networks and websites still see the traffic.
- Files were searched for plain text. Compressed or encrypted copies would not have been found.

Long sessions, high load and sign-in or payment flows were not tested.
