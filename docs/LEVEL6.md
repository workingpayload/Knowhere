# Level 6 verification, Windows x64, 2026-12-28

Same toolchain and commands as [Level 1](LEVEL1.md). Format, clippy with warnings denied, workspace tests and build pass with the locked dependencies.

## Desktop checks

These are observed checks of the real window with a disposable profile and a loopback server, separate from the Cargo suite.

| Check | Observed result |
| --- | --- |
| Tabs | The strip and the side column showed the same tabs. With 18 tabs, a pinned tab, a collapsed group, the theme and the tab layout came back after a restart. |
| Split screen | Two pages were side by side in a wide window and stacked in a narrow one. |
| Themes | Light and dark applied to the window, the start page and pages that support it. Hidden tabs took the change when shown. |
| Palette | It found commands and open tabs, and ran them with Enter. |
| Keyboard | F6 went through tabs, address, notice, find bar, pages and list, and round again. Arrow keys, Home and End moved in the tab column and lists. Delete closed a tab and the focus went to the next one. Escape returned to the page. |
| Accessibility tree | Windows UI Automation showed names for the controls checked and only the pages in view. |
| Window sizes | Usable at 1500x900, 1300x1000 and the minimum of 640x400. |
| Display scales | Usable at 1, 1.25, 1.5, 2 and 3. Pages reported the same scale. |
| Privacy report | Regular tabs counted 1 ad and 4 tracker requests, private tabs 1 and 2, each on its own. "Reset counts" in a private tab cleared only the private counts. |
| Site settings | A choice stayed after a restart. "Reset all..." asked first, and the page was protected again afterwards. A private choice was gone after the private tabs closed. |
| Settings search | It narrowed the list to matching settings. |
| Earlier levels | Find, bookmarks, history and the request inspector still worked. The browser closed with code 0 each time. |

Scales were forced with `KNOWHERE_TEST_SCALE`, which only debug builds read.

## Defects found and fixed

- Pages of hidden tabs were exposed to screen readers. Hidden pages now leave the view tree and keep their state.
- Scrolling lists took the arrow keys before the buttons in them, so the focus did not move.
- Lists and the tab column kept their old size after the window was resized, with leftover scrollbars.

## Limitations

- Scrollbars of the browser's own lists follow the light or dark setting of Windows, not the theme chosen here. CEF offers no way to change this.
- Tabs cannot be dragged and have no right-click menu. Use the tab menu, the palette or the shortcuts.
- A split screen is not restored after a restart.
- A restored tab shows its site instead of its title until it is first selected, and the palette finds it only by that.
- The privacy report counts requests since the browser started, for at most 500 sites. Chromium may ask again for something that was blocked, so the same page can give different counts. Blocked cookies are not counted.

A screen reader, Windows high contrast and moving the window between displays of different scale were not tested. Responsiveness was judged by use with up to 18 tabs and not measured.
