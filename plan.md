# Privacy-First Rust Browser — Development Plan

## 1. Vision
Build an open-source desktop browser with native ad blocking, local-first data storage, granular privacy controls, and a minimal modern interface. No mandatory accounts, application telemetry, sponsored content, or cryptocurrency features.

## 2. Technical direction
- Rust stable for application logic; Chromium Embedded Framework (CEF) for rendering and networking. This is not an entirely Rust browser engine.
- Windows 10/11 x64 first; Linux and macOS after the foundation stabilizes.
- Evaluate maintained CEF Rust bindings and native UI integration before committing to Slint or egui.
- Brave `adblock-rust`, EasyList and EasyPrivacy for filtering, subject to compatibility and licensing checks.
- SQLite for local browsing data; OS credential storage for secrets; Serde for configuration; tracing for redacted logs; Tokio where appropriate.
- Pin dependencies and CEF versions; verify binary provenance and redistribution obligations.

## 3. Architecture
```mermaid
flowchart TD
 UI[Browser UI] --> Core[Browser Core and State]
 Core --> Engine[CEF Adapter]
 Core --> Storage[Local Storage]
 Engine --> Privacy[Request and Privacy Policies]
 Engine --> Chromium[Chromium Processes]
 Privacy --> Filters[Adblock Rust and Filter Lists]
```
Keep engine callbacks, UI commands, state transitions and persistence separate. Respect CEF thread affinity and subprocess lifecycle. Keep privileged APIs inaccessible to arbitrary websites.

Proposed workspace (create crates only when needed):
```text
knowhere/
  Cargo.toml
  crates/
    browser-app/
    browser-core/
    browser-engine/
    browser-ui/
    browser-network/
    browser-privacy/
    browser-storage/
    browser-common/
  assets/
  scripts/
  tests/
  docs/
  plan.md
  README.md
  CHANGELOG.md
```

## 4. Implementation levels

### Level 1 — Browser foundation
**Goal:** A working standalone single-tab browser.
- [x] Validate CEF bindings, binaries, message loop, sandbox support and subprocess initialization with a minimal rendering proof of concept.
- [x] Establish the Cargo workspace and typed command/event architecture.
- [x] Implement window lifecycle, viewport resizing, keyboard and mouse input.
- [x] Implement URL/search parsing, back, forward, reload, stop and home navigation.
- [x] Synchronize page title, URL, loading and connection security state.
- [x] Build a minimal dark toolbar and offline new-tab page.
- [x] Persist window preferences, home page and configurable search engine (DuckDuckGo default).
- [x] Handle invalid URLs, network errors and graceful shutdown.
- [x] Document request interception hooks for future filtering.

**Acceptance:** Actual websites render with JavaScript and CSS; navigation works; configuration survives restart; no orphan subprocesses on normal shutdown. No fake privacy statistics. Do not bypass certificate checks or silently disable sandbox protections.

### Level 2 — Tabs and sessions
**Depends on:** Level 1.
- [x] Create, close, switch, reorder and duplicate tabs.
- [x] Implement per-tab navigation state, titles, favicons and loading indicators.
- [x] Handle popups and new-window requests safely.
- [x] Implement session persistence and crash recovery.
- [x] Introduce separate regular and ephemeral private request contexts.
- [x] Add keyboard shortcuts and recently closed tabs.

**Acceptance:** Multiple tabs navigate independently; sessions restore correctly; private sessions do not enter normal session history. Verify context isolation rather than assuming each tab has its own process.

### Level 3 — Native ad blocker
**Depends on:** Level 2.
- [x] Integrate adblock-rust with CEF request interception.
- [x] Supply request URL, initiator/site context and resource type to filtering decisions.
- [x] Support EasyList, custom rules, exceptions and per-site controls.
- [x] Implement cosmetic filtering and supported scriptlets with appropriate security boundaries.
- [x] Implement filter caching, bounded updates and last-known-good rollback.
- [x] Add real blocked-request counters and a shield panel.
- [x] Test allow/block rules, redirects, subframes and website breakage.

**Acceptance:** Controlled test ads are blocked before resource download where supported; allowlisted sites work; cosmetic rules are tested; counters reflect actual decisions. No claim of universal ad blocking.

### Level 4 — Privacy shield
**Depends on:** Level 3.
- [x] Integrate EasyPrivacy and configurable tracker protection.
- [x] Implement third-party cookie policies and supported storage isolation.
- [x] Add HTTPS-first navigation with explicit, safe fallback behavior.
- [x] Implement private browsing lifecycle and data cleanup.
- [x] Add clear browsing data and per-site privacy settings.
- [x] Expose a tracker inspection panel with locally processed request metadata.

**Acceptance:** Controlled tracker and cookie tests pass; private data is not written to regular history; HTTPS errors remain enforced. Document storage and OS-level limitations.

### Level 5 — Browser essentials
**Depends on:** Level 4.
- [x] Implement SQLite migrations, history and bookmarks.
- [x] Add address-bar suggestions using local data.
- [x] Implement download manager with progress, cancellation and safe file handling.
- [x] Add find-in-page, zoom, printing and configurable search engines.
- [x] Implement bookmark import/export and browsing-data deletion.

**Acceptance:** Data persists and can be deleted; downloads handle failures; private browsing does not pollute regular history. No remote suggestions by default.

### Level 6 — Modern UI/UX
**Depends on:** Level 5.
- [x] Add horizontal and vertical tabs, pinned tabs and tab groups.
- [x] Add light/dark themes, command palette and split-screen browsing.
- [x] Improve keyboard navigation, accessibility and high-DPI rendering.
- [x] Add a privacy dashboard using measured local statistics.
- [x] Add settings search and clear per-site controls.

**Acceptance:** UI remains responsive and usable at different window sizes and display scales; keyboard-only workflows work; no invented metrics.

### Level 7 — Advanced privacy
**Depends on:** Level 6.
- [x] Evaluate supported fingerprinting mitigations for canvas, WebGL, audio and other surfaces.
- [x] Add supported WebRTC IP exposure controls.
- [x] Evaluate secure DNS configuration and clearly expose fallback behavior.
- [x] Add isolated profiles and configurable permission defaults.
- [x] Test fingerprint consistency and compatibility using controlled fixtures.

**Acceptance:** Each advertised protection has a reproducible test and documented limitations. Do not promise anonymity or implement arbitrary fingerprint randomization without evaluating its effects.

### Level 8 — Performance and reliability
**Depends on:** Level 7.
- [x] Establish startup, memory, CPU and navigation benchmarks.
- [x] Implement supported background tab suspension/discarding with safe exceptions.
- [x] Optimize filter matching, caching and UI updates.
- [x] Add local resource monitoring and renderer crash recovery.
- [x] Run long-session, multi-tab and shutdown stress tests.

**Acceptance:** Report measured before/after benchmarks on the same hardware; no regression in privacy or security; active media and unsaved work are protected from inappropriate suspension.

### Level 9 — Security hardening
**Depends on:** Level 8. Security requirements apply from Level 1, not just here.
- [x] Review Chromium sandbox configuration, process boundaries and IPC validation.
- [x] Audit privileged internal pages, URL schemes and permission prompts.
- [x] Review unsafe Rust, dependency vulnerabilities and credential storage.
- [x] Test certificate errors, malicious navigation and download handling.
- [x] Establish a threat model, vulnerability reporting process and security update policy.
- [ ] Conduct an independent security review before broad distribution.

**Acceptance:** No known unresolved critical release-blocking vulnerabilities; supported sandbox protections verified; residual risks documented. Do not claim a security audit occurred unless it actually did.

### Level 10 — Production release
**Depends on:** Level 9.
- [x] Create Windows installer and reproducible CI build workflow.
- [x] Implement signed updates with verification and rollback protection.
- [x] Publish release artifacts, checksums, dependency inventory and license notices.
- [ ] Establish rapid CEF/Chromium security update cadence.
- [ ] Validate Linux and macOS integration separately before advertising support.
- [x] Publish user documentation, privacy policy and release notes.

**Acceptance:** Clean-machine installation and upgrade tests pass; signed update verification works; security patch process is operational; release limitations are explicit.

## 5. Coding-agent execution contract
For every level:
1. Read this plan, existing code and architecture decisions.
2. Inspect the environment and verify relevant dependency APIs against documentation.
3. Propose a scoped implementation plan and identify blockers.
4. Implement only the requested level; preserve previous functionality.
5. Write actual executable code, not pseudocode or mock core functionality.
6. Run formatting, linting, builds, unit tests and applicable integration/smoke tests.
7. Record exact commands, actual results, skipped tests and known limitations.
8. Update documentation, changelog and this plan's checkboxes only for verified work.
9. Stop at the current level's acceptance gate. Do not start the next level without approval.

Suggested commands (adapt to verified CEF setup):
```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo build --workspace
cargo test --workspace
```

## 6. Non-negotiable requirements
- No Electron or silent replacement of CEF with a system WebView.
- No application telemetry or mandatory accounts.
- Never disable certificate validation or silently weaken sandboxing.
- Never log sensitive browsing data by default.
- No fake protection statistics, build results or security claims.
- Minimize unsafe Rust and document safety invariants.
- Keep browser security patches current throughout development.
- Do not expose privileged application APIs to untrusted web content.
- Treat filter lists and remote updates as untrusted input.

## 7. Initial risks and decisions
| Risk | Mitigation |
|---|---|
| Rust/CEF integration incompatibility | Validate minimal proof of concept before UI work |
| Chromium security patch lag | Pin versions and establish a rapid update process from the start |
| Native UI embedding complexity | Choose UI toolkit after verifying actual CEF integration |
| Ad blocking breaks websites | Exceptions, per-site controls and regression tests |
| Fingerprinting changes increase uniqueness | Test consistency; avoid unsupported anonymity claims |
| Cross-platform divergence | Windows first, platform-specific acceptance tests later |
| Redistribution obligations | Review CEF, dependencies and filter-list licenses |

## 8. Indicative schedule
For a solo developer using coding agents, a basic prototype may take 1–2 weeks, an ad-blocking prototype 3–6 weeks, and a privacy-focused MVP 2–3 months. A polished browser may take 4–8 months or longer. These are planning estimates, not commitments; CEF integration and security maintenance may substantially increase effort.

## 9. Current status
- **Level 1 — Browser foundation** verified on Windows x64. All nine tasks checked. See [application checks](docs/LEVEL1.md) and [CEF diagnostics](docs/ENVIRONMENT_DIAGNOSTICS.md).
- **Level 2 — Tabs and sessions** verified on Windows x64. All six tasks checked. See [checks and limitations](docs/LEVEL2.md).
- **Level 3 — Native ad blocker** verified on Windows x64. All seven tasks checked. See [checks and limitations](docs/LEVEL3.md).
- **Level 4 — Privacy shield** verified on Windows x64. All six tasks checked. See [checks and limitations](docs/LEVEL4.md).
- **Level 5 — Browser essentials** verified on Windows x64. All five tasks checked. See [checks and limitations](docs/LEVEL5.md).
- **Level 6 — Modern UI/UX** verified on Windows x64. All five tasks checked. See [checks and limitations](docs/LEVEL6.md).
- **Level 7 — Advanced privacy** verified on Windows x64. All five tasks checked. See [checks and limitations](docs/LEVEL7.md).
- **Level 8 — Performance and reliability** verified on Windows x64. All five tasks checked. See [benchmarks, checks and limitations](docs/LEVEL8.md).
- **Level 9 — Security hardening** partly accepted on Windows x64. Five of six tasks checked. Two things are open: the bundled CEF 158 is out of support, so the criterion about critical vulnerabilities is not met until the move to CEF 160, and no independent review has taken place. A reporting address is also missing. See [checks and limitations](docs/LEVEL9.md) and [security policy](SECURITY.md).
- **Level 10 — Production release** partly accepted on Windows x64. Four of six tasks checked. Open are the fast engine updates, and Linux and macOS. GitHub and the development computer build the same installer. An upgrade on a clean machine was not tested. 0.1.0 is published as a pre-release for testing only, because the engine is out of support. See [checks and limitations](docs/LEVEL10.md) and [the steps of a release](docs/RELEASING.md).
- Stopped at the Level 10 acceptance gate.
