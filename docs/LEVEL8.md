# Level 8 verification, Windows x64, 2026-12-30

Same toolchain and commands as [Level 1](LEVEL1.md). Format, clippy with warnings denied, workspace tests and build pass with the locked dependencies. Measured with CEF 158.0.7, Chromium 158.0.8127.108, on an AMD Ryzen 7 PRO 6850U with 28 GB of memory, balanced power plan. All figures are from the development build that `run.ps1` makes.

## Reproduce

```powershell
pip install psutil
python tests\benchmark.py run NAME
python tests\benchmark.py compare BEFORE AFTER
python tests\suspension.py
python tests\recovery.py
python tests\stress.py --minutes 45 --seed 2
```

They use a disposable profile in `target\bench`, pages from this computer and UI Automation, so the mouse and the keyboard stay free. The benchmark keeps its window in front of all others for a few minutes, because Chromium draws nothing in a covered window. The other three need a debug build. `KNOWHERE_TEST_SLEEP=3,9` pauses after 3 seconds and unloads after 9. Release builds ignore it.

## Before and after

The version before Level 8 was built again from its source. Both versions then ran in turn, old, new, new, old, on the same computer, plugged in, with other programs using about 30% of the processor. Medians. Startup, navigation and requests were measured 6 times per version, tabs twice.

| Measurement | Before | After | Change |
| --- | --- | --- | --- |
| Start until the window shows | 1318 ms | 788 ms | -40% |
| Start until the first page is drawn | 1991 ms | 1549 ms | -22% |
| Processor time of the main process at startup | 3117 ms | 2688 ms | -14% |
| Open one page with 50 resources | 270 ms | 227 ms | -16% |
| Main process per such page | 231 ms | 191 ms | -17% |
| 1000 requests, one in five blocked | 1720 ms | 1339 ms | -22% |
| Main process per 1000 requests | 2289 ms | 1777 ms | -22% |
| Memory with 1, 10 and 30 tabs | 250, 841, 1788 MB | 255, 843, 1800 MB | none |
| Processor use with 30 tabs, of one core | 22.9% | 20.9% | within the noise |
| Closing with 1, 10 and 30 tabs | 376, 937, 2702 ms | 384, 1020, 2631 ms | none |

Four earlier rounds on battery, with other programs using about 75%, gave the same picture: window -30%, first page -18%, pages -19%, requests -20%, and no change in memory or closing.

- A first comparison had shown larger gains, such as 46% for the first page and a faster shutdown. The old version had run while an almost empty battery was charging. Those figures are not used.
- With 10 tabs, the new version seemed to use more: 6.5% instead of 4%. A record of every second showed one burst of work in the pages, about one second long and 30 to 40 seconds after the start, equally in both versions. It is partly inside the measured 10 seconds.
- The tabs of the benchmark belong to one site, so none of them is paused. What pausing saves is measured below.

| Change | Effect |
| --- | --- |
| Each request is parsed once for both filter lists instead of once per list, and buttons and tabs change only if their content did | About -18% processor time per request, before the next change |
| The filter crates and all dependencies are compiled with optimization in the development build | The rest of the gain for requests. Release builds had this already. |
| Both filter lists load side by side | Most of the gain at startup, with the change above |

Alone, in the development build, loading both compiled lists went from 225 to 38 ms and judging one request from 258 to 12 µs, mostly by the compiler setting. A release build needs 35 ms and 10 µs.

## Tabs in the background

Tabs of different sites, each with 20 MB of data and a script that keeps 5% of a core busy. Medians. Partly measured on battery, so the processor figures are rough.

| Setting | 10 tabs | 30 tabs |
| --- | --- | --- |
| Always keep running | 633 MB, 22% | 1462 MB, 48% |
| Pause, the default | 612 MB, 14% | 1434 MB, 17% |
| Pause, then unload | 263 MB, 10% | 267 MB, 12% |

Pausing saves processor time but hardly any memory.

## Desktop checks

These are observed checks of the real window, separate from the Cargo suite. `suspension.py` made 42 checks and `recovery.py` 29. All were right.

| Check | Observed result |
| --- | --- |
| Pausing | Scripts of a page in the background stopped and went on when it was selected, with nothing lost. |
| Exceptions | Pages with sound, a simulated camera, a running download, entered text, also in a frame of another site, a pin, or the site of the page in front kept running. Open questions and allowed notifications are covered by a unit test of the decision only. |
| Unloading | Only pages without any reason to stay. A page that asks before it closes, a form result and a page with a history were paused instead. The page loaded again when selected. |
| Blocking afterwards | Ads were blocked and hidden after waking, after loading again and after a crash. |
| Private tabs | Were paused too. |
| Setting | "Always keep running" woke paused tabs at once and was saved. |
| Resource list | Showed memory and processor use of each tab and process, the reason why a tab stays, and unloaded one or all others. |
| Crash of a page | Only its tab was affected. The bar offered to reload it and that worked. |
| Crash of the graphics, network or storage process | The browser went on and pages loaded. |
| Page that hangs | The bar appeared after about 16 seconds and went away when the page answered again. Stop and reload worked. alert() and printing gave no false notice. |
| Closing | A page that asks before it closes still did so when the window was closed. |

## Stress test

`stress.py --minutes 45 --seed 2` began with 64 tabs and chose tabs, followed links, reloaded, closed and reopened at random, with pausing after 3 and unloading after 9 seconds. All 14 checks were right.

| Check | Observed result |
| --- | --- |
| Long use | The page in front worked after each of 4121 actions. |
| Memory of the main process | 111 MB at the start, 182 MB after 20 minutes, and between 191 and 194 MB during the last 14 minutes. |
| Handles and threads | No growth: about 2900 and 50. |
| Closing | Code 0 after 3 seconds, no process left, all 38 open tabs saved. |
| Killing all processes 0, 0.3, 1, 3 and 6 seconds after the window showed | No tab was lost, and the next start loaded them. |

Two runs of 15 minutes before it ended the same way, except that the memory check failed: it was still rising when they ended. Memory follows the number of pages that are loaded, which grows as more tabs get a history. A run is therefore only useful if it is long enough. Runs of several hours were not made.

## Defects found and fixed

- **Pages could load without cosmetic rules and scriptlets.** A new tab stays blank until its rules are registered, but gave up waiting after 2 seconds. While the browser started, the page process needed about that long. Blocking of requests was not affected. The limit is now 20 seconds, and the check that nearly always failed passed 8 of 8 times. It is not known whether earlier levels were affected in practice.
- Hanging pages were never reported, because Chromium stays silent while a DevTools channel is open, and the shield always has one. The browser now asks the page in front itself.

## Limitations

**Tabs in the background**
- Work that a page does without sound, such as an upload, a muted video or a chat, stops while it is paused. Keep it in front, pin its tab or choose "Always keep running".
- Input is noticed when you type or change something. A page that changes its own content, and does not ask before it closes, may lose that when it is unloaded.
- Unloading loses the scroll position and data that the page keeps only for its tab.
- Most tabs get a history quickly. They are paused but not unloaded by themselves, so "unload after an hour" frees less memory than the table shows. "Unload" in the list works for them, and forgets where Back and Forward lead.
- The camera was simulated. A real one was not tested.

**Measuring**
- Memory of a process that several tabs share is shown at each of them.
- While a page hangs, the figures of all processes can be late.

**Recovery**
- Only pages in front are checked for hanging.
- Reloading a page that crashed or was stopped loses what was entered.
- If page rules cannot be registered within 20 seconds, the page loads without them. Blocking of requests still works.

**Memory of the main process**
- It grew once by about 23 MB in three of five long runs, also without any action on the pages. The cause was not found.
- Screen readers and other programs that read the window make the browser keep about 80 KB for each complete reading. It is freed when the program disconnects.
