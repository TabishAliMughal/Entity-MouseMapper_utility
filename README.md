# Entity Mouse Mapper

A free Windows utility that changes what the mouse buttons and wheel do, everywhere or per application. Windows 10 22H2 and 11, x64 and ARM64 (ARM64 not yet built or tested). The app detects your mice and lets you customise the controls each one offers.

**Status:** built and locally tested; not released. Not yet tried with a physical multi-button mouse, and the administrator mode and installer are untested. ARM64 needs the Visual C++ ARM64 build tools (or CI) and has not been built.

## Setup (development)
Needs Rust stable (MSVC) with the `x86_64-pc-windows-msvc` and `aarch64-pc-windows-msvc` targets, the Visual Studio C++ tools and, for installers, Inno Setup 6.
```
cargo run -p emm-engine -- --run-for 30    # debug builds always exit by themselves (default 10 s)
cargo run -p emm-engine -- --selftest      # end-to-end check that leaves the desktop alone
cargo run -p emm-ui
cargo test
cargo clippy --all-targets -- -D warnings
tools/package.sh x64                       # or arm64; output in dist/
```

## Usage
- Install with the setup exe, or extract the whole portable zip to a folder (do not run it from inside the zip) and start `emm-ui.exe`. Pick a button, choose an action and Save; saving starts the engine, which sits in the tray (possibly under the hidden-icons arrow). Settings open by themselves when the engine starts with nothing mapped.
- Nothing changes until you assign an action to a button.
- A button's action is chosen from the list, recorded, or typed: `keys:Ctrl+C`, `hold:Ctrl`, `toggle:Shift`, `repeat:100:Space`, `seq:+Ctrl C -Ctrl`, `run:notepad.exe`, `layer:2`, `volume-up`, `task-view` and so on.
- Panic hotkey: Ctrl+Alt+Shift+Pause releases everything and pauses.
- To use mappings inside administrator windows, turn on that option in settings (installed version only).
- Exit other mouse remappers first; two at once conflict.

## Good to know
- Actions are sent as injected input. Some games ignore it, and some anti-cheat systems may penalise it. Custom actions pause in full-screen apps by default; a profile can override.
- Builds are not signed yet, so Windows SmartScreen warns. Check the SHA-256 sum published with each release.
- The app does not record what you type and makes no network connection unless you check for updates.

## Licence
[MIT](LICENSE), Copyright (c) 2026 Entity Corporation.

## Docs
[PRD](docs/PRD.md) · [Architecture](docs/architecture/README.md) · [Test plan](docs/test-plan.md) · [Releasing](docs/release.md) · [Spikes](docs/spikes.md)
