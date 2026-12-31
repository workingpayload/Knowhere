# Level 2 verification, Windows x64, 2026-12-27

Same toolchain and commands as [Level 1](LEVEL1.md). Format, clippy with warnings denied, workspace tests and build pass. Unit tests cover the tab model and session file.

## Desktop checks

These are observed smoke tests of the real window with a disposable profile, separate from the Cargo suite. Temporary PowerShell helpers posted Win32 mouse and keyboard messages. A loopback server logged each request and its Cookie header, and page titles reported localStorage and window.opener. Most checks ran on a separate Win32 desktop, because Chromium hides pages and ignores their input while another window covers the browser.

| Check | Observed result |
| --- | --- |
| Independent tabs | Back, Forward and Reload in one tab left the address and history of the other unchanged. |
| Tab operations | Create, switch, move, duplicate, close and reopen worked by shortcut. Selecting, closing, the new tab button and the tab menu worked by mouse. Shortcuts also worked with a page focused. |
| Favicons | Icons appeared per tab and returned after Back. |
| Popups | A click opened one tab in the same window with a null opener, for window.open and target=_blank. A popup without a click made no request. A file: popup opened nothing. |
| Private isolation | A private tab saw no regular cookie or localStorage, and the reverse. Two private tabs and a private popup shared data. A new private tab saw nothing after the last one closed. |
| Private data on disk | Private addresses were absent from session.json and from every file in the profile, after a normal exit and after a forced kill. A regular address was found in five files by the same search. |
| Restart | Tabs, order and active tab returned. Regular cookies and localStorage persisted. |
| Crash recovery | After killing the main process with 64 tabs open, all returned in order with "(Session recovered)" in the title. Six processes ran, since tabs load when selected. |
| Leave prompt | Declining kept the tab or window, and saving continued. Accepting during a window close exited 0 with every tab saved. |
| Limits and errors | The 65th tab was refused. A malformed session file caused exit code 5 and was unchanged. A second launch exited 3, opened no window and left the session unchanged. |
| Processes and shutdown | Closing three tabs reduced the process count from 11 to 8. Normal closes exited 0 with no browser_app process left. |
| Level 1 | Home, Invalid URL and Secure on https://example.com/ still work. |

Two defects were found and fixed. Favicons disappeared after Back, because pages restored from the back-forward cache do not announce them again. Declining to leave a page while closing the window stopped session saving, because CEF does not report the declined prompt.

## Limitations

- Tabs do not each have their own process. Chromium may share a renderer between tabs of the same site.
- Tabs move by shortcut or menu. There is no drag reordering.
- Restore brings back addresses only, without back and forward history, scroll position or form input.
- Popups lose window.opener and any POST body, so some sign-in and payment flows will fail.
- At the 64-tab limit a new private tab is refused and the current tab stays selected. Check the title for "(Private)" before entering an address.
- If a page declines to close while the window closes, tabs that already closed move to recently closed.
- Private browsing was checked through cookies, localStorage and profile files. Memory, the page file, DNS and other operating system traces were not examined.
- Renderer crashes, long sessions and high load were not tested.
