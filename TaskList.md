# TaskList: Entity Mouse Mapper

**See Also:** [[INDEX]]

Status: [x] done, [ ] pending. This is the only task record (never put tasks or changelogs in README.md). One release: tasks are grouped by functional area in build order, with no phases.

## How to work this list
- Read `docs/PRD.md`, `docs/architecture/README.md` and the one task you are given. Do exactly that task.
- Tick only when every "Done when" condition is met; built but unverified stays unticked.
- Respect "Depends on". After each task update `docs/` (including per-file architecture docs) and README (setup and usage only).
- Agent: a Rust specialist (backend-rust or closest); if none exists, ask before improvising.
- Temp files, logs and screenshots go to `F:\TrashCache` only. No spend, no secrets in git.
- Never stop, change or uninstall X-Mouse Button Control; ask the user to exit it for tests. Ask before runs that click or type on the real desktop.
- Docs are committed in the Entity root repo, code in the project repo. Creating the GitHub repo and publishing need the user's say.

## Spike
1. [ ] Raw Input spike (S1): throwaway program in `spikes/rawinput/`. **Done when:** all 8 rows in `docs/spikes.md` have a result with evidence, the verdict is written, and the architecture matches it. **Depends on:** none.
   2026-12-29: rows 5, 8 (injected) and 6 answered by `--selftest`; rows 1 to 4, 7, 9 to 11 need a physical mouse. No separate spike program.

## Foundation
2. [x] Planning documents. **Done when:** PRD, architecture, spikes, test plan, release doc, TaskList, README and INDEX exist.
3. [ ] Scaffold workspace (`core`, `engine`, `ui`), `LICENSE` (ask the user for licence and repo visibility first), release profile, lints, `.gitignore`, CI. **Done when:** `cargo build`, `cargo test` and clippy pass for x64, ARM64 cross-build succeeds, CI file present. **Depends on:** 1.
   2026-12-29: workspace, release profile, lints, CI file done; x64 build, tests and clippy pass. MIT `LICENSE` added and repo created private (user, 2026-12-30). Open: ARM64 cross-build fails here (no Visual C++ ARM64 libraries installed).
4. [ ] UI toolkit gate: small `gpui-kit` window checked for keyboard, screen reader, DPI and ARM64 build; fall back to `egui` if it fails. **Done when:** choice and evidence recorded in the architecture doc. **Depends on:** 3.
   2026-12-29: gpui-kit chosen; names and roles confirmed through UI Automation, evidence in the test plan. Open: Narrator/NVDA by ear, DPI, ARM64.

## Core
5. [x] Config model (with per-device settings), validation, atomic load/save, import/export. **Done when:** config tests in the test plan pass. **Depends on:** 3.
6. [x] Mapping state machine: latching, actions, chords, tap/hold, move-to-scroll, layers, scrolling options, release all. **Done when:** unit tests and the random-event property test pass. **Depends on:** 5.
7. [x] Profile matching and inheritance. **Done when:** matching tests pass. **Depends on:** 5.

## Engine
8. [ ] Hook thread and injector with ledger; device detection and hot-plug (PRD 3.1); mouse, keyboard, media, volume, browser actions. **Done when:** the extra buttons detected on the real mouse can be remapped on the real mouse and hook time is under 1 ms at the 99th percentile. **Depends on:** 6.
   2026-12-29: hook, injector, ledger, device list and all action types built; `--selftest` passes (p99 44 us). Open: real multi-button mouse (only a touchpad attached).
9. [ ] Safety: release triggers, hook-loss detection, Raw Input up check (per spike), elevated-target pass-through, panic hotkey, crash release. **Done when:** manual S-01 to S-06 pass. **Depends on:** 8.
   2026-12-29: release triggers, hook-loss ping, elevated pass-through, panic hotkey and crash release built; rule 6 waits for the spike. Open: manual S-01 to S-06.
10. [ ] Tracker: foreground and under-pointer profiles, full-screen pass-through, window and virtual-desktop actions, run/open actions. **Done when:** P-01 and P-02 pass and each action works. **Depends on:** 7, 8.
   2026-12-29: built. Open: P-01, P-02 and each window/run action on the real desktop.
11. [ ] Tray, pause, start at logon, single instance, log, pipe server. **Done when:** each works, the pipe refuses other users and D-01 passes. **Depends on:** 8.
   2026-12-29: tray, pause, log, single instance, start at sign-in built. The pipe was replaced by the watched file plus one window message (see architecture). Open: tray menu, start at sign-in and D-01 by hand.

## UI
12. [ ] Settings window in the Entity glass look (PRD 5.1): per-device pages, profiles, bindings, shortcut recorder and sequences, layers, gestures, options, import/export, button test, update check. **Done when:** every PRD feature except F16 can be set from it, and U-01 and U-02 pass. **Depends on:** 4, 10, 11.
   2026-12-29: built with every listed part; screenshots and save round trip done. Open: U-01, U-02 by hand, shortcut recorder and import/export dialogs not exercised.

## Elevation, packaging, release
13. [ ] Elevated mode: scheduled task, admin-only config and pipe, unelevated launch, elevated settings. **Done when:** E-01 to E-04 pass. **Depends on:** 10, 11, 12.
   2026-12-29: code built, never run (nothing may be installed on the development PC). Open: E-01 to E-04.
14. [ ] Icon from `Branding/logomaker`, Inno Setup per-machine installer, portable zip, packaging script, CI artifacts. **Done when:** install, upgrade, uninstall and portable run work on x64, and uninstall removes the task and logon entry. **Depends on:** 13.
   2026-12-29: Inno Setup script (never compiled, Inno Setup not installed), portable zip script and CI artifacts written. Open: icon from logomaker, install/upgrade/uninstall tests.
15. [ ] Release verification: test plan in full, performance in `docs/perf.md`, Windows 10 22H2 run, one day of the owner's use with their four mappings (PRD Q1). **Done when:** all release gates pass and the user confirms. **Depends on:** 14.
16. [ ] Publish: add to `ecosystem.json`, run `tools/gen-claude-md.js`, create the repo with the visibility and licence the user chose, push, GitHub release, apply to SignPath if it is public. **Done when:** the release downloads and matches its checksums, and, for a public repo, the SignPath application is sent. **Depends on:** 15 and the user's go-ahead.
17. [x] "Started mouse control, it does nothing" (user, 2026-12-29). **Done when:** a mapping saved by the user works on the Bluetooth side-button mouse, confirmed by the user. **Depends on:** none.
   2026-12-29: cause was an engine unpacked alone from the zip into a temp folder, reading a different settings file than the one saved. Fixed: warning box for an incomplete folder, settings open when nothing is mapped, saving starts the engine, the window flags an engine from another folder and can swap it, drag warning. User confirmed the side buttons work (2026-12-29).
18. [ ] "Changes in the UI do not apply without restarting the engine" (user, 2026-12-29). **Done when:** the user changes a button, saves, and it takes effect with no restart. **Depends on:** 17.
   2026-12-29: the saved file showed their mouse's own entry overriding the "All mice" edit; the window now says so and can drop it. Save asks the engine to reload and reports whether it did. Installer built with a "Start with Windows" option. Open: user confirmation.
