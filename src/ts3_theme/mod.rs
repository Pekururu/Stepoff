//! Cross-platform Stepoff Companion Stylepack & complete Flea-cut VectorCraft
//! SVG icon pack for TeamSpeak 3 (works on native Windows and inside Arma 3's
//! Linux Proton prefix).
//!
//! Generates:
//! - Unified Qt5 stylesheet (`styles/Stepoff.qss`) with `QPalette::*` and
//!   `CustomColor::*` overrides and dynamically tinted UI subcontrol SVGs
//!   (`styles/Stepoff/ui/*.svg`)
//! - Matching chat & InfoFrame stylesheet (`styles/Stepoff_chat.qss`)
//! - Dark-theme InfoFrame & tree tooltip templates (`styles/Stepoff/*.tpl`)
//! - Subtle InfoFrame watermark (`styles/Stepoff/watermark.png`)
//! - Complete 196-icon Flea Omarchy-cut SVG icon pack (`gfx/Stepoff/`)
//!   covering all 225 TeamSpeak 3 `settings.ini` icon slots with dynamic
//!   palette tinting.

mod icons;
mod qss;
mod templates;

use std::{
    fs,
    path::{Path, PathBuf},
    sync::LazyLock,
};

use regex::Regex;

use crate::look::{self, Colors, Look, Rgb};

pub const THEME_NAME: &str = "Stepoff";
pub const ICON_COUNT: usize = icons::ICON_COUNT;
const LEGACY_DARK_SKIN: &str = "Stepoff Dark.qss";
const WATERMARK_PNG: &[u8] = include_bytes!("../../assets/ts3-theme/watermark.png");

static HEX_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)#[0-9a-f]{6}").expect("valid hex regex"));

#[derive(Clone, Debug)]
pub struct ThemeStatus {
    pub teamspeak_found: bool,
    pub installed: bool,
    pub config_dir: Option<PathBuf>,
}

/// Inspects whether TeamSpeak 3 is available on this platform and whether the
/// Stepoff Companion Stylepack + Icon Pack is currently installed.
pub fn status() -> ThemeStatus {
    let config_dir = ts3_config_dir();
    let teamspeak_found = config_dir
        .as_ref()
        .is_some_and(|dir| is_teamspeak_ready(dir));
    let installed = config_dir.as_deref().is_some_and(is_installed_in);
    ThemeStatus {
        teamspeak_found,
        installed,
        config_dir,
    }
}

pub fn is_installed() -> bool {
    ts3_config_dir().as_deref().is_some_and(is_installed_in)
}

pub fn is_installed_in(ts3_dir: &Path) -> bool {
    ts3_dir
        .join("styles")
        .join(format!("{THEME_NAME}.qss"))
        .is_file()
        && ts3_dir
            .join("gfx")
            .join(THEME_NAME)
            .join("settings.ini")
            .is_file()
}

/// Installs or updates the Stepoff Companion Stylepack (`styles/Stepoff.qss`,
/// `styles/Stepoff_chat.qss`, `styles/Stepoff/ui/*.svg`, `styles/Stepoff/*.tpl`,
/// watermark) and complete Flea-cut icon pack (`gfx/Stepoff/`), tinted to match `look`.
pub fn install(look: &Look) -> Result<PathBuf, String> {
    let ts3_dir = ts3_config_dir()
        .filter(|dir| is_teamspeak_ready(dir))
        .ok_or_else(|| {
            if cfg!(windows) {
                "TeamSpeak 3 was not found in %APPDATA%\\TS3Client or Program Files.".to_owned()
            } else {
                "Install TeamSpeak 3 in Arma's Proton prefix first.".to_owned()
            }
        })?;
    install_into(&ts3_dir, &look.colors())?;
    Ok(ts3_dir)
}

/// Re-applies the Companion Stylepack if it is already installed, so changing
/// Stepoff's Look & Feel keeps TeamSpeak in sync automatically.
pub fn sync_if_installed(look: &Look) -> Result<bool, String> {
    let Some(ts3_dir) = ts3_config_dir() else {
        return Ok(false);
    };
    if !is_installed_in(&ts3_dir) {
        return Ok(false);
    }
    install_into(&ts3_dir, &look.colors())?;
    Ok(true)
}

/// Removes the Stepoff Companion Stylepack, icon pack, and any legacy `Stepoff Dark.qss`.
pub fn remove() -> Result<(), String> {
    let ts3_dir =
        ts3_config_dir().ok_or_else(|| "TeamSpeak 3 config folder not found".to_owned())?;
    remove_from(&ts3_dir)
}

pub fn install_into(ts3_dir: &Path, colors: &Colors) -> Result<(), String> {
    let styles_dir = ts3_dir.join("styles");
    let theme_assets_dir = styles_dir.join(THEME_NAME);
    let ui_assets_dir = theme_assets_dir.join("ui");
    let gfx_dir = ts3_dir.join("gfx").join(THEME_NAME);
    fs::create_dir_all(&ui_assets_dir).map_err(|error| error.to_string())?;
    fs::create_dir_all(&gfx_dir).map_err(|error| error.to_string())?;

    let palette = PaletteHex::from_colors(colors);
    let main_qss = qss::render_main_qss(&palette);
    let vista_qss = qss::render_vista_qss(&palette);
    let chat_qss = qss::render_chat_qss(&palette);

    crate::persistence::atomic_write(
        &styles_dir.join(format!("{THEME_NAME}.qss")),
        main_qss.as_bytes(),
    )
    .map_err(|error| error.to_string())?;
    crate::persistence::atomic_write(
        &styles_dir.join(format!("{THEME_NAME}_vista.qss")),
        vista_qss.as_bytes(),
    )
    .map_err(|error| error.to_string())?;
    crate::persistence::atomic_write(
        &styles_dir.join(format!("{THEME_NAME}_chat.qss")),
        chat_qss.as_bytes(),
    )
    .map_err(|error| error.to_string())?;
    crate::persistence::atomic_write(&theme_assets_dir.join("watermark.png"), WATERMARK_PNG)
        .map_err(|error| error.to_string())?;

    for (name, content) in templates::render_templates(&palette) {
        crate::persistence::atomic_write(&theme_assets_dir.join(name), content.as_bytes())
            .map_err(|error| error.to_string())?;
    }

    for (name, template) in icons::UI_SVGS {
        let svg = tint_svg(template, &palette);
        crate::persistence::atomic_write(&ui_assets_dir.join(name), svg.as_bytes())
            .map_err(|error| error.to_string())?;
    }

    crate::persistence::atomic_write(
        &gfx_dir.join("settings.ini"),
        icons::SETTINGS_INI.as_bytes(),
    )
    .map_err(|error| error.to_string())?;
    for (name, template) in icons::ICONS {
        let svg = tint_svg(template, &palette);
        crate::persistence::atomic_write(&gfx_dir.join(name), svg.as_bytes())
            .map_err(|error| error.to_string())?;
    }

    // Remove legacy single-file skin if present so TeamSpeak doesn't list duplicates.
    let legacy = styles_dir.join(LEGACY_DARK_SKIN);
    if legacy.is_file() {
        let _ = fs::remove_file(legacy);
    }

    Ok(())
}

pub fn remove_from(ts3_dir: &Path) -> Result<(), String> {
    let styles_dir = ts3_dir.join("styles");
    let gfx_dir = ts3_dir.join("gfx").join(THEME_NAME);
    let mut removed_any = false;

    for file in [
        styles_dir.join(format!("{THEME_NAME}.qss")),
        styles_dir.join(format!("{THEME_NAME}_vista.qss")),
        styles_dir.join(format!("{THEME_NAME}_chat.qss")),
        styles_dir.join(LEGACY_DARK_SKIN),
    ] {
        if file.is_file() {
            fs::remove_file(&file).map_err(|error| error.to_string())?;
            removed_any = true;
        }
    }
    for dir in [styles_dir.join(THEME_NAME), gfx_dir] {
        if dir.is_dir() {
            fs::remove_dir_all(&dir).map_err(|error| error.to_string())?;
            removed_any = true;
        }
    }

    if !removed_any {
        return Err("Stepoff Companion Theme is not installed".into());
    }
    Ok(())
}

/// Platform-appropriate TeamSpeak 3 user configuration directory (`TS3Client`).
pub fn ts3_config_dir() -> Option<PathBuf> {
    #[cfg(target_os = "linux")]
    {
        let prefix = crate::steam::discover_arma()?.prefix_directory;
        if !prefix.join("pfx/drive_c").is_dir() {
            return None;
        }
        Some(prefix.join("pfx/drive_c/users/steamuser/AppData/Roaming/TS3Client"))
    }
    #[cfg(windows)]
    {
        let appdata = std::env::var_os("APPDATA").map(PathBuf::from)?;
        Some(appdata.join("TS3Client"))
    }
    #[cfg(not(any(target_os = "linux", windows)))]
    {
        None
    }
}

fn is_teamspeak_ready(ts3_dir: &Path) -> bool {
    #[cfg(target_os = "linux")]
    {
        if ts3_dir.is_dir() {
            return true;
        }
        let Some(prefix) = crate::steam::discover_arma().map(|item| item.prefix_directory) else {
            return false;
        };
        [
            "pfx/drive_c/Program Files/TeamSpeak 3 Client/ts3client_win64.exe",
            "pfx/drive_c/Program Files (x86)/TeamSpeak 3 Client/ts3client_win64.exe",
        ]
        .into_iter()
        .any(|rel| prefix.join(rel).is_file())
    }
    #[cfg(windows)]
    {
        if ts3_dir.is_dir() {
            return true;
        }
        ["ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"]
            .into_iter()
            .filter_map(std::env::var_os)
            .map(PathBuf::from)
            .any(|root| {
                root.join("TeamSpeak 3 Client")
                    .join("ts3client_win64.exe")
                    .is_file()
                    || root
                        .join("TeamSpeak 3 Client")
                        .join("ts3client_win32.exe")
                        .is_file()
            })
    }
    #[cfg(not(any(target_os = "linux", windows)))]
    {
        let _ = ts3_dir;
        false
    }
}

pub(crate) struct PaletteHex {
    pub canvas: String,
    pub chrome: String,
    pub surface: String,
    pub surface_alt: String,
    pub input: String,
    pub hover: String,
    pub border_subtle: String,
    pub muted: String,
    pub secondary: String,
    pub text: String,
    pub accent: String,
    pub accent_hover: String,
    pub accent_dim: String,
    pub accent_sel: String,
    pub on_accent: String,
}

impl PaletteHex {
    pub fn from_colors(base: &Colors) -> Self {
        let shade = |part: f32| hex(look::mix(base.background, base.text, part));
        let on_accent = [base.background, base.text]
            .into_iter()
            .max_by(|left, right| {
                look::contrast(base.accent, *left).total_cmp(&look::contrast(base.accent, *right))
            })
            .unwrap_or(base.background);
        Self {
            canvas: hex(base.background),
            chrome: shade(0.03),
            surface: shade(0.06),
            surface_alt: shade(0.09),
            input: shade(0.125),
            hover: shade(0.18),
            border_subtle: shade(0.15),
            muted: shade(0.565),
            secondary: shade(0.74),
            text: hex(base.text),
            accent: hex(base.accent),
            accent_hover: hex(look::mix(base.accent, [255; 3], 0.2)),
            accent_dim: hex(look::mix(base.background, base.accent, 0.22)),
            accent_sel: hex(look::mix(base.background, base.accent, 0.30)),
            on_accent: hex(on_accent),
        }
    }
}

fn hex([r, g, b]: Rgb) -> String {
    format!("#{r:02x}{g:02x}{b:02x}")
}

/// Single-pass palette token replacement so substituted hex values never
/// collide with subsequent tokens (e.g. Steel accent `#66b2f2` vs info blue).
fn tint_svg(template: &str, p: &PaletteHex) -> String {
    HEX_RE
        .replace_all(template, |capture: &regex::Captures| {
            match capture[0].to_ascii_lowercase().as_str() {
                "#ffb547" => p.accent.clone(),
                "#59411b" => p.accent_dim.clone(),
                "#141718" => p.canvas.clone(),
                "#101213" => p.on_accent.clone(),
                "#212425" => p.surface.clone(),
                "#2e3132" => p.input.clone(),
                "#6d7172" => p.muted.clone(),
                "#b0b3b3" => p.secondary.clone(),
                "#e6e9e8" => p.text.clone(),
                other => other.to_owned(),
            }
        })
        .into_owned()
}

pub fn render_main_qss(colors: &Colors) -> String {
    qss::render_main_qss(&PaletteHex::from_colors(colors))
}

pub fn render_chat_qss(colors: &Colors) -> String {
    qss::render_chat_qss(&PaletteHex::from_colors(colors))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::look::Palette;

    #[test]
    fn installs_updates_and_removes_stylepack_and_full_icon_pack() {
        let temp = tempfile::tempdir().unwrap();
        let ts3_dir = temp.path().join("TS3Client");
        fs::create_dir_all(ts3_dir.join("styles")).unwrap();
        // Legacy skin should be cleaned up automatically on install.
        fs::write(ts3_dir.join("styles").join(LEGACY_DARK_SKIN), "old").unwrap();

        let amber = Look::default();
        install_into(&ts3_dir, &amber.colors()).unwrap();
        assert!(is_installed_in(&ts3_dir));
        assert!(!ts3_dir.join("styles").join(LEGACY_DARK_SKIN).exists());
        assert!(ts3_dir.join("styles/Stepoff.qss").is_file());
        assert!(ts3_dir.join("styles/Stepoff_vista.qss").is_file());
        assert!(ts3_dir.join("styles/Stepoff_chat.qss").is_file());
        assert!(ts3_dir.join("styles/Stepoff/watermark.png").is_file());
        assert!(ts3_dir.join("styles/Stepoff/serverinfo.tpl").is_file());
        assert!(ts3_dir.join("styles/Stepoff/channelinfo.tpl").is_file());
        assert!(ts3_dir.join("styles/Stepoff/clientinfo.tpl").is_file());
        assert!(
            ts3_dir
                .join("styles/Stepoff/tree_tooltip_channel.tpl")
                .is_file()
        );
        assert!(
            ts3_dir
                .join("styles/Stepoff/tree_tooltip_client.tpl")
                .is_file()
        );
        assert!(ts3_dir.join("styles/Stepoff/ui/check.svg").is_file());
        assert!(ts3_dir.join("styles/Stepoff/ui/chevron_down.svg").is_file());
        assert!(ts3_dir.join("styles/Stepoff/ui/branch_open.svg").is_file());
        assert!(ts3_dir.join("gfx/Stepoff/settings.ini").is_file());
        assert_eq!(ICON_COUNT, 196);

        // Verify every icon referenced in settings.ini exists on disk.
        let ini = fs::read_to_string(ts3_dir.join("gfx/Stepoff/settings.ini")).unwrap();
        let mut mapped = 0;
        for line in ini.lines() {
            if let Some((key, file)) = line.split_once('=') {
                let key = key.trim();
                let file = file.trim();
                if key.starts_with('#') || key == "FALLBACK" || key == "PLACEHOLDER" {
                    continue;
                }
                assert!(
                    ts3_dir.join("gfx/Stepoff").join(file).is_file(),
                    "settings.ini references missing icon {file} for key {key}"
                );
                mapped += 1;
            }
        }
        assert!(
            mapped >= 220,
            "expected full TS3 icon coverage, got {mapped}"
        );

        let qss = fs::read_to_string(ts3_dir.join("styles/Stepoff.qss")).unwrap();
        assert!(qss.contains("QPalette::Window"));
        assert!(qss.contains("CustomColor::ClientFriend"));
        assert!(qss.contains("QSlider::handle:horizontal"));
        assert!(qss.contains("QCheckBox::indicator:checked"));
        assert!(qss.contains("styles:Stepoff/ui/check.svg"));
        assert!(qss.contains("styles:Stepoff/ui/chevron_down.svg"));
        assert!(qss.contains("QStatusBar::item"));
        assert!(qss.contains("QTableCornerButton::section"));
        assert!(qss.contains("qproperty-drawBase: 0;"));
        assert!(qss.contains("show-decoration-selected: 1;"));

        let player_on = fs::read_to_string(ts3_dir.join("gfx/Stepoff/player_on.svg")).unwrap();
        assert!(player_on.contains("#ffb547"));

        // Switching to Steel re-tints QSS, templates, UI subcontrols, and icons.
        let steel = Look {
            palette: Palette::Steel,
            ..Default::default()
        };
        install_into(&ts3_dir, &steel.colors()).unwrap();
        let steel_qss = fs::read_to_string(ts3_dir.join("styles/Stepoff.qss")).unwrap();
        assert!(steel_qss.contains("#66b2f2"));
        let steel_icon = fs::read_to_string(ts3_dir.join("gfx/Stepoff/player_on.svg")).unwrap();
        assert!(steel_icon.contains("#66b2f2"));
        assert!(!steel_icon.contains("#ffb547"));
        let steel_tooltip =
            fs::read_to_string(ts3_dir.join("styles/Stepoff/tree_tooltip_channel.tpl")).unwrap();
        assert!(steel_tooltip.contains("#66b2f2"));
        assert!(!steel_tooltip.contains("color: blue"));

        remove_from(&ts3_dir).unwrap();
        assert!(!is_installed_in(&ts3_dir));
        assert!(!ts3_dir.join("styles/Stepoff").exists());
        assert!(!ts3_dir.join("gfx/Stepoff").exists());
    }
}
