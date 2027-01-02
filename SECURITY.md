# Security

The published versions 0.1.0, 0.2.0 and 0.3.0 are for testing only. **No independent security review has taken place, and the bundled Chromium is out of support and has known critical holes.** Do not use it for everyday browsing or for sensitive accounts. The [Level 9 record](docs/LEVEL9.md) says what was checked and what was not.

## Report a vulnerability

**There is no reporting address yet.** One is required before the first full release and must be added here. Until then, do not publish details of a problem in a public place.

A useful report names the version, the steps, what an attacker gains, and a small page or file that shows it. Leave out personal data and real profiles.

Each report is handled in this order:

1. Confirm receipt, and reproduce the problem with a disposable profile.
2. Decide whether the cause is in Chromium, CEF, a dependency or this code. Forward the first three to their own projects.
3. Rate it with the table below.
4. Fix it together with a test that fails without the fix. Look for the same mistake elsewhere.
5. Publish the fix, then a description, and credit the reporter if wanted.

| Rating | Example |
| --- | --- |
| Critical | A page runs code outside its sandbox, or a file runs without the user choosing it |
| High | A page reads data of another site, shows a false address, or avoids a certificate error or permission question |
| Medium | Private browsing leaves data on disk, or a protection is off without the browser saying so |
| Low | Needs unusual steps or access to the computer, with little effect |

## Security updates

These times are goals, not promises. They count from the day a CEF build with the fix is available, because this project cannot patch Chromium itself.

| Fix | Goal |
| --- | --- |
| Critical, or known to be used in attacks | 7 days |
| All others | 30 days |

- Use only a CEF branch that still gets security fixes. Prefer the long-term branch, and move before its support ends.
- `packaging\engine.py` compares the engine with the CEF builds and the `cef` crate. A workflow runs it and `cargo audit` each morning. [Release a version](docs/RELEASING.md) has the steps.
- Offer a build with a known unfixed critical hole only as a pre-release for testing, and say so in its notes. This applies to 0.1.0, 0.2.0 and 0.3.0.
- After each change of CEF, run the checks in the [Level 9 record](docs/LEVEL9.md) again.
- Installed copies can update themselves, but no update address and key are set yet. Until then nobody who has a copy receives a fix.

## Threat model

### What is protected

- The computer: files and programs outside the browser.
- Accounts: cookies and site storage.
- Privacy: history, open tabs, bookmarks, downloads, and what private tabs did.
- The user's decisions: which site is shown, whether the connection is safe, and what was allowed.

### Boundaries

| Boundary | What crosses it | Protection |
| --- | --- | --- |
| Web page to browser | Addresses, titles, popups, permission requests, downloads, DevTools messages | Chromium's sandbox. Every address passes one check, texts are cleaned and shortened, popups need a click, and messages have fixed types and size limits. A site's icon tints the window, but never the colors that say something about security. Five commands can be started from a page, and only from the start page after a click or key. |
| Site to site | Requests, cookies, frames | Chromium's site isolation, blocking of third-party cookies |
| Network to browser | Pages, certificates, filter lists | HTTPS first. Invalid certificates cannot be accepted. Lists are fetched over HTTPS, checked, limited in size, and can be rolled back. |
| Regular to private tabs | Nothing should | A separate context in memory. Private tabs are left out of the session, history and saved answers. |
| Files to browser | Preferences, session, bookmarks to import, custom rules | Size limits and validation. A damaged file stops the start or is refused, and is left intact. |
| Browser to Windows | Downloads | Safe names, the Windows mark for files from the internet, a question before risky types. The browser never opens a download. |

### Attackers

| Attacker | Goal | Result |
| --- | --- | --- |
| Hostile website | Run code, read other sites, fake an address or question | Covered by the measures above. Depends on a current Chromium, which this build does not have. |
| Hostile or hacked network | Read or change traffic | Covered for HTTPS. HTTP pages can be read and changed, and are opened only after a question unless the site was excepted. |
| Tracker | Recognize the user | Reduced, not prevented. See [Level 7](docs/LEVEL7.md). |
| Hostile filter list | Run code in pages | Limited. Rules can hide or block, and scriptlets come from a fixed set of five. A list can still break pages. |
| Sender of a file | Get it executed | A question and the Windows mark. A user who saves and opens it anyway is not protected. |
| Someone with a copy of the disk | Read the profile | Cookies are encrypted for the Windows account. History, bookmarks, the session and site choices are not encrypted. |
| Dependency or build server | Slip in code | Versions are pinned in lockfiles. A second build elsewhere can be compared file by file. The key for updates is never on a build server. |
| Update server, or someone who controls it | Install a program, an old version, or nothing | Announcements are signed and name size and checksum. Older versions are refused, and an expired announcement is reported. Someone with the private key is not stopped. |

### Not covered

- Programs that run under the same Windows account, and administrators. They can read the profile and replace the browser.
- Unknown holes in Chromium, CEF or Windows.
- Hiding from websites, the employer, the network operator or the state. Private tabs do not do that.
- A user who allows a permission or opens a risky file after the question.
