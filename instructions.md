# Requirements

- Rust (stable, 1.80 or newer)
- [SLP2SVG](../SLP2SVG) checked out next to this repository (the watcher uses it as a path dependency). Currently unreleased.

# Build

```bash
cargo build --release
```

# Configure

```bash
cp .env.example .env
# edit .env with your Slippi replay folder
```

# Run

```bash
./target/release/slp2svg-watcher
```

The watcher appears as a tray icon in Omarchy's system tray (it uses the standard
StatusNotifierItem protocol). Click it to open the menu: the **Enabled** checkbox
toggles the watcher on/off, and **Quit** stops it.

The `.env` next to `Cargo.toml` is loaded automatically when the watcher is
started from elsewhere. To start it automatically with Hyprland/Omarchy, add
it to `~/.config/hypr/autostart.lua`:

```lua
o.launch_on_start((os.getenv("HOME") or "") .. "/Projects/nachoverdon/target/release/slp2svg-watcher")
```

When a new completed `.slp` replay appears, the watcher renders it with SLP2SVG
to `last_match.svg` in the profile repository and commits/pushes only that SVG
file. `README.md` is not modified after setup.
