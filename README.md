# Stepoff

Arma 3 launcher and arma3sync client for Windows and Linux, in Rust and egui.
The backend comes from [Armasync](https://github.com/Pekururu/armasync); the
interface follows `stepoff.figcraft`.

    cargo run --release
    cargo test

- `src/ui/kit.rs` holds the design tokens and components; each screen has its
  own file next to it. Everything else in `src/` is backend without UI code.
- Settings live in `%LOCALAPPDATA%\stepoff` or `~/.config/stepoff`. Saved
  passwords are plain text there.
- **Tools > Look and Feel** changes the colours: `src/look.rs` has the palettes,
  `kit::colors()` the shades mixed from them.
- `src/arma3sync.rs` imports repositories, servers, addon groups and profiles
  from Arma3Sync, both the original and the
  [fork](https://github.com/vpzbrig21/Arma3Sync). It only reads Arma3Sync's files.
- Repository folders keep Armasync's `.armasync` state directory, so both apps
  share its lock and file cache and cannot sync the same folder at once.
- `STEPOFF_SHOTS=<folder> cargo test` also writes screenshots of the UI.

## Windows installer

Needs [Inno Setup 6](https://jrsoftware.org/isinfo.php):

    cargo build --release --locked
    ISCC packaging\windows.iss

This writes `dist\stepoff-windows-x86_64-setup.exe`. It installs for the
current user, without admin rights.

`src/ui/setup.rs` draws the installer and uninstaller windows, and Inno Setup
does the work behind them. If that window cannot open, Inno Setup's own wizard
appears. `/VERYSILENT` installs without any window. Before a release, raise the
version in `Cargo.toml` and put up to three lines in `packaging/whats-new.txt`;
as `Name: explanation`; the installer and the launcher show them after an update.

## Linux

Launching and voice setup come from
[Armasync-Linux](https://github.com/Pekururu/Armasync-Linux). Arma and TeamSpeak
start through `protontricks-launch` in Arma's own Proton prefix. **External
Apps** installs TeamSpeak into that prefix and starts it there; ACRE2 and TFAR
add their own plugin when Arma runs. It also has system checks and logs.

You need Steam with Arma 3 (run once), `protontricks` (not the Flatpak),
PipeWire with WirePlumber, and `tar` with `zstd` for restore points, which are
saved in `compatdata/.stepoff-backups`.

The Linux workflow tests this with stand-ins for Steam and Proton, and uploads
screenshots of every screen.

## Not built yet

Starting your own external apps, BattlEye on Linux, and a Linux package.
