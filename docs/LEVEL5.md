# Level 5 verification, Windows x64, 2026-12-28

Same toolchain and commands as [Level 1](LEVEL1.md). Format, clippy with warnings denied, workspace tests and build pass with the locked dependencies.

## Desktop checks

These are observed checks of the real window with a disposable profile and a loopback server, separate from the Cargo suite.

| Check | Observed result |
| --- | --- |
| History | Visits, page titles and addresses set by scripts were saved and still there after a restart. Search, open, new tab and deleting one page worked. "Save history" off stopped the recording. |
| Private tabs | A marked address opened in a private tab was in no readable file of the profile after exit. History and saved zoom did not change. |
| Suggestions | They came from history and bookmarks only. The server saw no request while typing. |
| Bookmarks | Add, remove, search and open worked, also after a restart. Import kept folders, skipped duplicates and a `javascript:` link, and the exported file could be imported again. |
| Downloads | Progress, cancel, retry, a broken connection, unsafe and reserved names, name conflicts and the question for programs behaved as intended. The list was still there after a restart. |
| Find, zoom, print | Match count, next, previous and "Not found" were right. Zoom worked by shortcut. The print preview opened and could be cancelled. |
| Search engines | An added engine was used for searches, also after a restart. An HTTP address was refused. |
| Deleting history | Last hour, whole history and download list deleted what they name. Older pages survived the first. |
| Everything, then close | The browser closed with code 0 in about a second. Bookmarks, preferences and filter lists were left. |
| Earlier levels | Tabs, duplicate, reopen, restore and the shield menu still worked. |

## Defects found and fixed

- Chromium kept its own list of downloads and visited hosts. The browser now deletes these files when it closes, and turns off Chromium's early connections to predicted sites.
- Started behind another window, the browser showed a blank page and ignored the keyboard. Chromium's check for covered windows is now off, so a covered window uses more power.
- Printing blocked the tab and kept the browser from ending. It now uses Chromium's print preview.
- "Everything, then close" ended with code 6 after 10 seconds once Chromium had downloaded its password word list, which stays open until the process ends. That public list is now left for the next start to delete. The fix was checked by holding that file open during a deletion.

## Limitations

**History and deletion**

- Deleting history leaves cookies, site storage, cached files, open tabs and closed tabs. Each has its own choice in the menu.
- Deleting the last hour or one page keeps the saved zoom of the site. Chromium's lists of visited hosts are on disk while the browser runs, and after a crash until the next start.
- A site still open while you delete the history can be noted again by Chromium in its media usage settings under `CEF`. "Everything, then close" removes that.
- The databases are not encrypted. Deleted entries are overwritten in the database, but copies may remain on the disk or in backups.
- Failed web addresses that return an error page are kept in the history.

**Downloads**

- A download ends when its tab closes. The browser asks first.
- Downloads cannot continue after a restart, and at most 20 can be unfinished at once.
- A download continues where it stopped only if the server supports this. Otherwise it starts again or fails.
- Files are not scanned by this browser. The question for programs goes by the file extension.
- The question for files sent without encryption was not tested with a public site.

**Other**

- Private tabs show suggestions from regular history. Nothing from private tabs is added.
- Printing on paper was not tested. Windows keeps its own print records.
- Chromium downloads its own components from Google while the browser runs. This was so in earlier levels and was not documented. Turning it off would also stop its certificate revocation and safety lists, so it is left on.

Large histories, very large files and long sessions were not tested.
