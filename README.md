<p align="center">
  <img src="assets/logo/stepoff-256.png" alt="Stepoff logo" width="160">
</p>

<h1 align="center">Stepoff</h1>

<p align="center">Arma 3 launcher, Arma3Sync and Swifty client.</p>

<p align="center">
  <a href="https://github.com/Pekururu/Stepoff/releases/latest"><strong>Download</strong></a>
  &nbsp;·&nbsp;
  <a href="https://github.com/Pekururu/Stepoff/issues">Issues and suggestions</a>
</p>

<p align="center">
  <img src=".github/assets/ai-assisted-badge.svg" alt="AI-assisted dev. Cope accordingly." height="20">
</p>

Download your unit's mods, choose what to load and join the server or open a local Eden Editor mission from one window. Stepoff works with existing Arma3Sync and Swifty repositories, so your unit does not have to change anything.

<p align="center">
  <img src=".github/assets/stepoff.png" alt="The Addons tab: mods in their folders on the left, addon groups on the right">
</p>

## Installation

### Windows

Download `stepoff-windows-x86_64-setup.exe` from the [latest release](https://github.com/Pekururu/Stepoff/releases/latest) and run it. It installs for your own account and needs no admin rights. The installer is not signed, so Windows may show a SmartScreen warning: choose **More info > Run anyway**.

Stepoff asks GitHub for a newer version when it starts. If there is one, press **Update** at the bottom of the window. You can turn this off under **Launcher Options**.

### Linux

Supports Arch / CachyOS, Ubuntu 22.04+, Debian 12+, Fedora, and Flatpak Steam / Steam Deck. You need Arma 3 on Steam (launched once through Proton) and `protontricks` (native package or Flatpak, see below).

- **Quick install / update (one line, no `sudo` needed):**
  ```bash
  curl -fsSL https://raw.githubusercontent.com/Pekururu/Stepoff/main/install.sh | bash
  ```
  Downloads the latest release, verifies its SHA-256 checksum, and installs Stepoff to `~/.local/bin` with a desktop entry. Re-run the same command to update.
- **Manual tarball:** Download `stepoff-linux-x86_64.tar.gz` from the [latest release](https://github.com/Pekururu/Stepoff/releases/latest), unpack it, and run `./install.sh`.
- **Portable AppImage:** Download `stepoff-linux-x86_64.AppImage`, run `chmod +x stepoff-linux-x86_64.AppImage`, and launch it directly.

**Installing protontricks**

- **Arch / CachyOS:** `sudo pacman -S protontricks`
- **Fedora:** `sudo dnf install protontricks`
- **Steam Deck:** install **Protontricks** from Discover in desktop mode.
- **Ubuntu / Debian:** use Flatpak, because the distro packages are often outdated or missing:
  ```bash
  sudo apt install flatpak
  sudo flatpak remote-add --if-not-exists flathub https://dl.flathub.org/repo/flathub.flatpakrepo
  flatpak install flathub com.github.Matoking.protontricks
  ```

Stepoff finds the Flatpak version by itself; you don't need to set up shell aliases. If Arma 3 is in a Steam library on another drive, give Flatpak protontricks access to it:

```bash
flatpak override --user --filesystem=/path/to/SteamLibrary com.github.Matoking.protontricks
```

Stepoff checks GitHub for newer releases on startup. For `install.sh` and AppImage installs, press **Update** at the bottom of the window to download, verify SHA-256, and update in-app (no `sudo` required); read-only system installs open the release page instead. You can turn update checks off under **Settings**.

## Getting started

- **Coming from Arma3Sync?** Choose **Import** on the first start, or **Tools > Import from Arma3Sync** later. This copies your repositories, servers, addon groups and profiles, and leaves Arma3Sync as it was. The original and the [fork](https://github.com/vpzbrig21/Arma3Sync) both work.
- **New to your unit?** Choose **Add a repository** and paste the address your unit gave you.
- **Only Workshop mods?** Choose **Use Steam Workshop mods**. A new installation finds your subscribed mods by itself; you can remove them from the list under **Addon Options**.

Then tick an addon group, pick a server at the bottom and press **Start Game**.

## Features

- **Repositories** support **Arma3Sync** (HTTPS, HTTP, and FTP with `.zsync` partial downloads and `userconfig/` syncing) and **Swifty** (HTTP/HTTPS with PBO HTTP Range delta patching and per-mod optional toggles). Includes pre-sync change diffs, download speed & connection limits, pause/resume, leftover file cleanup, and desktop notifications on completion.
- **Addons** shows your mods in their folders and your DLC, with duplicate and dependency warnings. Drag a mod, a DLC or a whole folder onto a group, and tick the groups you want to load.
- **Modsets, Presets & Collections** turns published modsets into addon groups, imports/exports official Arma 3 Launcher HTML presets, and imports **Steam Workshop Collections** directly by URL or ID.
- **Addon Options** sets which folders are searched and the order in which mods load. Drag to reorder.
- **Online & Server Mod Check** shows ping, players (`A2S_PLAYER`), mission, and map before you join; compares your active mods and DLCs (including extra/unlisted client mods) against `A2S_RULES`; offers one-click **Match Mods**, **Direct Connect**, and optional **TeamSpeak 3 auto-connect** (`ts3server://`) per server.
- **Launch Target** lets you join a favorite server or launch straight into a local **Eden Editor** mission (`missions` / `mpmissions`), with optional automatic dev flags (`-showScriptErrors`, `-filePatching`) and quick mission folder access.
- **External Apps & RPT Viewer** manages TeamSpeak 3 alongside Arma 3 (including Overwolf-free prefix installation on Linux and TFAR / ACRE2 / TRE plugin guards on Windows & Linux), user-defined **Custom External Apps** with auto-launch, and a built-in cross-platform **Arma 3 RPT Log Viewer & Cleaner**.
- **Launcher Options & Profiles** covers startup parameters, parameter history & pinned snippets, live command preview, profile switching, one-click **desktop shortcuts**, and CLI flags (`--profile`, `--launch`, `--sync-all`, `--import`, `--version`).
- **Sharing & Backups** exports/imports shareable `.stepoff` unit onboarding bundles and full Stepoff config backups (with passwords omitted).
- **Settings** unifies app behavior, OS keyring password storage, Look & Feel (palettes, font family & text scaling, TeamSpeak 3 companion theme), and display language packs.

## Controls

| Action | Result |
|---|---|
| Ctrl+K | Search addons, groups and servers. |
| F5 | Scan your mod folders again. |
| Drag a mod or folder onto a group | Add it to that group. |
| Drag a mod or folder between the mods of an open group | Put it in that place. |
| Drag a mod within its group or to another one | Move it there. |
| Drag a group up or down (or right-click → Move up/down) | Change the order of your groups. |
| Shift+Click / Ctrl+Click rows in Addon Groups | Select multiple addons or groups for bulk removal or dragging (separate from active checkboxes). |
| Delete / Esc in Addon Groups | Remove selected addons or groups / clear selection. |
| Right-click a mod, folder or group | See everything you can do with it. |
| Drop a preset HTML file on the window | Import it as an addon group. |

## Colors

**Tools > Look and Feel** has the same palettes as [Betterest Inventory](https://github.com/Pekururu/Betterest_Inventory): Amber (default), Olive, Steel, Violet and Mono. You can also make your own from a background, accent and text color, and optionally install the matching **Stepoff TeamSpeak 3 companion theme & icon pack** for both Windows and Linux.

## Good to know

- **"The file list is out of date"** means the repository's server no longer matches its own list. Its admin has to rebuild it in Arma3Sync.
- Settings are stored in `%LOCALAPPDATA%\stepoff` on Windows and `~/.config/stepoff` on Linux. When an OS keyring (Windows Credential Manager or Linux Secret Service) is available, server and repository passwords are stored there instead of plaintext config files; otherwise they fall back to local config, so avoid sharing that folder.

## Feedback

Found a problem, missing a feature or have a suggestion? [Open an issue](https://github.com/Pekururu/Stepoff/issues). Everything is kept there, so have a quick look whether someone else already mentioned it.

## License

[GNU Affero General Public License v3.0](LICENSE). Stepoff is not affiliated with Bohemia Interactive or Arma3Sync.
