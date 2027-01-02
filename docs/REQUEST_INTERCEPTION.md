# CEF request interception

`crates/browser-app/src/shield.rs` connects CEF to the filter engine in `crates/browser-privacy`.

## Network requests

1. The tab's `RequestHandler` in `engine.rs` returns a handler for each request. Requests from shared and service workers have no tab and use the `RequestContextHandler` in `lib.rs`.
2. `on_before_resource_load` runs on the IO thread. It passes the URL, initiator, resource type and method to the engine and returns CONTINUE or CANCEL without waiting for the UI, disk or network. It runs again for each redirect target. Main-frame requests are never matched against the lists. `upgrade.rs` changes HTTP ones to HTTPS and cancels a redirect that leads back to HTTP.
3. The top-level site decides whether an allowed-site choice applies. A request from a frame belongs to the page that contains it.
4. Each request of a tab is posted to the UI for the inspector. Only cancelled ones are counted.
5. A cookie filter refuses cookies for requests to another site than the page's. Chromium's own cookie policy covers scripts, but does not apply to requests that pass through this handler.

WebSocket connections never reach `on_before_resource_load`.

## Page rules

Cosmetic rules and scriptlets use the DevTools channel that CEF provides inside the process. No debugging port is opened. Each tab registers two scripts before its first page loads:

- `shield.js` runs in an isolated world. It asks for the page's cosmetic rules through a binding that the page cannot see, and treats the reply as data.
- A loader with the five built-in scriptlets runs in the page's own world. Filter lists supply names and arguments as JSON, never code. The loader chooses rules by host when a document starts, because Chromium holds back new script registrations during a navigation. The rules for YouTube are part of the browser, because EasyList has no scriptlets. They need no downloaded list, and the same switches and exceptions apply to them.

Cross-site frames are attached as separate targets and get the same scripts. When rules or choices change, scripts are replaced in every tab.

## Filter lists

The list is fetched without cookies, cache or redirects, limited to 16 MB and 3 minutes. The worker thread checks that it is a filter list, that it compiles and that an update from the same address has at least half the previous number of rules. It then keeps the old list as a fallback and swaps in the new one.

## Integration points verified against CEF 15800

The client in `crates/browser-app/src/engine.rs` returns a `RequestHandler`. Its `on_before_browse` checks main-frame destinations on the UI thread. A navigation callback alone cannot cover scripts, images, XHR and other subresources.

| CEF header and callback | Rust binding | Behavior |
| --- | --- | --- |
| include/cef_request_handler.h, GetResourceRequestHandler | ImplRequestHandler::resource_request_handler | On the IO thread select a per-request handler. Read the URL, initiator, resource type, navigation and download flags. Do not mutate the request here. Leave disable_default_handling false for normal network loads. |
| include/cef_request_context_handler.h, GetResourceRequestHandler | ImplRequestContextHandler::resource_request_handler | Context fallback when the client returns no handler. Workers can have no associated browser or frame. Handle missing context explicitly. |
| include/cef_resource_request_handler.h, OnBeforeResourceLoad | ImplResourceRequestHandler::on_before_resource_load | Continue the default load with RV_CONTINUE or cancel with RV_CANCEL. An asynchronous decision must return RV_CONTINUE_ASYNC and resolve the callback exactly once. |
| Same header, OnResourceRedirect | ImplResourceRequestHandler::on_resource_redirect | Inspect the new URL separately. Original request and response are read-only. Check policy for the redirected destination on the subsequent load. |

Keep CEF objects on their designated threads. Use owned, minimal metadata for policy decisions. Never block the IO thread on the UI, disk or network. The initiator may be absent or opaque and may differ from the top-level site. Preserve the browser's certificate and sandbox checks. No raw URL logs by default. The UI must receive only confirmed decisions.

Verification used the installed SDK under `target/cef-sdk/158.0.7/cef_windows_x86_64/include` and the cef 158.1.1 Windows x64 generated bindings. After a CEF update, repeat the [Level 3](LEVEL3.md) and [Level 4](LEVEL4.md) checks against a controlled server, including requests that must never reach it.
