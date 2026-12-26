# Stepoff

Arma 3 launcher and arma3sync client for Windows and Linux, in Rust and egui.
The backend comes from [Armasync](https://github.com/Pekururu/armasync); the
interface follows `armalaunch.figcraft`.

    cargo run --release
    cargo test

- `src/ui/kit.rs` holds the design tokens and components; each screen has its
  own file next to it. Everything else in `src/` is backend without UI code.
- Settings live in `%LOCALAPPDATA%\stepoff` or `~/.config/stepoff`. The
  first start copies Armasync's settings there and leaves the originals alone.
- Repository folders keep Armasync's `.armasync` state directory, so both apps
  share its lock and file cache and cannot sync the same folder at once.
- `STEPOFF_SHOTS=<folder> cargo test` also writes screenshots of the UI.

## Not built yet

Server ping and player counts, external apps, modset HTML import and export,
launcher profiles, choosing the Arma executable by hand, BattlEye launch, and
screens for the Linux voice and diagnostics modules.
