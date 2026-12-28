//! Cross-platform Stepoff Companion Theme & 24-icon VectorCraft SVG pack for
//! TeamSpeak 3 (works on native Windows and inside Arma 3's Linux Proton prefix).
//!
//! Generates a borderless tonal Qt stylesheet (`Stepoff.qss`), matching chat
//! stylesheet (`Stepoff_chat.qss`), subtle InfoFrame watermark, and dynamically
//! tinted VectorCraft icon pack (`gfx/Stepoff/`) from Stepoff's active Look &
//! Feel palette.

use std::{
    fs,
    path::{Path, PathBuf},
};

use crate::look::{self, Colors, Look, Rgb};

pub const THEME_NAME: &str = "Stepoff";
const LEGACY_DARK_SKIN: &str = "Stepoff Dark.qss";
const WATERMARK_PNG: &[u8] = include_bytes!("../assets/ts3-theme/watermark.png");

const ICONS: [(&str, &str); 24] = [
    (
        "player_off.svg",
        include_str!("../assets/ts3-theme/icons/player_off.svg"),
    ),
    (
        "player_on.svg",
        include_str!("../assets/ts3-theme/icons/player_on.svg"),
    ),
    (
        "player_whisper.svg",
        include_str!("../assets/ts3-theme/icons/player_whisper.svg"),
    ),
    (
        "player_commander_off.svg",
        include_str!("../assets/ts3-theme/icons/player_commander_off.svg"),
    ),
    (
        "player_commander_on.svg",
        include_str!("../assets/ts3-theme/icons/player_commander_on.svg"),
    ),
    (
        "away.svg",
        include_str!("../assets/ts3-theme/icons/away.svg"),
    ),
    (
        "input_muted.svg",
        include_str!("../assets/ts3-theme/icons/input_muted.svg"),
    ),
    (
        "output_muted.svg",
        include_str!("../assets/ts3-theme/icons/output_muted.svg"),
    ),
    (
        "hardware_input_muted.svg",
        include_str!("../assets/ts3-theme/icons/hardware_input_muted.svg"),
    ),
    (
        "hardware_output_muted.svg",
        include_str!("../assets/ts3-theme/icons/hardware_output_muted.svg"),
    ),
    (
        "activate_microphone.svg",
        include_str!("../assets/ts3-theme/icons/activate_microphone.svg"),
    ),
    (
        "recording_start.svg",
        include_str!("../assets/ts3-theme/icons/recording_start.svg"),
    ),
    (
        "server_green.svg",
        include_str!("../assets/ts3-theme/icons/server_green.svg"),
    ),
    (
        "channel_default.svg",
        include_str!("../assets/ts3-theme/icons/channel_default.svg"),
    ),
    (
        "channel_green.svg",
        include_str!("../assets/ts3-theme/icons/channel_green.svg"),
    ),
    (
        "channel_green_subscribed.svg",
        include_str!("../assets/ts3-theme/icons/channel_green_subscribed.svg"),
    ),
    (
        "channel_yellow.svg",
        include_str!("../assets/ts3-theme/icons/channel_yellow.svg"),
    ),
    (
        "channel_yellow_subscribed.svg",
        include_str!("../assets/ts3-theme/icons/channel_yellow_subscribed.svg"),
    ),
    (
        "channel_red.svg",
        include_str!("../assets/ts3-theme/icons/channel_red.svg"),
    ),
    (
        "channel_red_subscribed.svg",
        include_str!("../assets/ts3-theme/icons/channel_red_subscribed.svg"),
    ),
    (
        "connect.svg",
        include_str!("../assets/ts3-theme/icons/connect.svg"),
    ),
    (
        "disconnect.svg",
        include_str!("../assets/ts3-theme/icons/disconnect.svg"),
    ),
    (
        "bookmark_manager.svg",
        include_str!("../assets/ts3-theme/icons/bookmark_manager.svg"),
    ),
    (
        "settings.svg",
        include_str!("../assets/ts3-theme/icons/settings.svg"),
    ),
];

const SETTINGS_INI: &str = "\
[info]
# Stepoff Companion Icon Pack for TeamSpeak 3 (32x32 scalable SVGs)

[options]
FALLBACK=true
PLACEHOLDER=0

[gfxfiles]
ACTIVATE_MICROPHONE              = activate_microphone.svg
AWAY                             = away.svg
BOOKMARK_MANAGER                 = bookmark_manager.svg
CHANNEL_DEFAULT                  = channel_default.svg
CHANNEL_GREEN                    = channel_green.svg
CHANNEL_GREEN_SUBSCRIBED         = channel_green_subscribed.svg
CHANNEL_RED                      = channel_red.svg
CHANNEL_RED_SUBSCRIBED           = channel_red_subscribed.svg
CHANNEL_YELLOW                   = channel_yellow.svg
CHANNEL_YELLOW_SUBSCRIBED        = channel_yellow_subscribed.svg
CONNECT                          = connect.svg
CONNECT_NEW_TAB                  = connect.svg
DISCONNECT                       = disconnect.svg
DISCONNECT_ALL                   = disconnect.svg
HARDWARE_INPUT_MUTED             = hardware_input_muted.svg
HARDWARE_OUTPUT_MUTED            = hardware_output_muted.svg
INPUT_MUTED                      = input_muted.svg
INPUT_MUTED_LOCAL                = input_muted.svg
MAKE_CURRENT_CHANNEL_DEFAULT     = channel_default.svg
OUTPUT_MUTED                     = output_muted.svg
PLAYER_COMMANDER_OFF             = player_commander_off.svg
PLAYER_COMMANDER_ON              = player_commander_on.svg
PLAYER_OFF                       = player_off.svg
PLAYER_ON                        = player_on.svg
PLAYER_WHISPER                   = player_whisper.svg
RECORDING_START                  = recording_start.svg
SERVER_GREEN                     = server_green.svg
SETTINGS                         = settings.svg
SUBSCRIBE_TO_CHANNEL             = channel_green_subscribed.svg
";

#[derive(Clone, Debug)]
pub struct ThemeStatus {
    pub teamspeak_found: bool,
    pub installed: bool,
    pub config_dir: Option<PathBuf>,
}

/// Inspects whether TeamSpeak 3 is available on this platform and whether the
/// Stepoff Companion Theme + Icon Pack is currently installed.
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

/// Installs or updates the Stepoff Companion Theme (`styles/Stepoff.qss`,
/// `styles/Stepoff_chat.qss`, watermark) and 24-icon pack (`gfx/Stepoff/`),
/// tinted to match `look`.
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

/// Re-applies the Companion Theme if it is already installed, so changing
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

/// Removes the Stepoff Companion Theme, icon pack, and any legacy `Stepoff Dark.qss`.
pub fn remove() -> Result<(), String> {
    let ts3_dir =
        ts3_config_dir().ok_or_else(|| "TeamSpeak 3 config folder not found".to_owned())?;
    remove_from(&ts3_dir)
}

pub fn install_into(ts3_dir: &Path, colors: &Colors) -> Result<(), String> {
    let styles_dir = ts3_dir.join("styles");
    let theme_assets_dir = styles_dir.join(THEME_NAME);
    let gfx_dir = ts3_dir.join("gfx").join(THEME_NAME);
    fs::create_dir_all(&theme_assets_dir).map_err(|error| error.to_string())?;
    fs::create_dir_all(&gfx_dir).map_err(|error| error.to_string())?;

    let main_qss = render_main_qss(colors);
    let chat_qss = render_chat_qss(colors);
    crate::persistence::atomic_write(
        &styles_dir.join(format!("{THEME_NAME}.qss")),
        main_qss.as_bytes(),
    )
    .map_err(|error| error.to_string())?;
    crate::persistence::atomic_write(
        &styles_dir.join(format!("{THEME_NAME}_chat.qss")),
        chat_qss.as_bytes(),
    )
    .map_err(|error| error.to_string())?;
    crate::persistence::atomic_write(&theme_assets_dir.join("watermark.png"), WATERMARK_PNG)
        .map_err(|error| error.to_string())?;

    crate::persistence::atomic_write(&gfx_dir.join("settings.ini"), SETTINGS_INI.as_bytes())
        .map_err(|error| error.to_string())?;
    for (name, template) in ICONS {
        let svg = tint_svg(template, colors);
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

struct PaletteHex {
    canvas: String,
    chrome: String,
    surface: String,
    surface_alt: String,
    input: String,
    hover: String,
    muted: String,
    secondary: String,
    text: String,
    accent: String,
    accent_dim: String,
    on_accent: String,
}

impl PaletteHex {
    fn from_colors(base: &Colors) -> Self {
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
            muted: shade(0.565),
            secondary: shade(0.74),
            text: hex(base.text),
            accent: hex(base.accent),
            accent_dim: hex(look::mix(base.background, base.accent, 0.22)),
            on_accent: hex(on_accent),
        }
    }
}

fn hex([r, g, b]: Rgb) -> String {
    format!("#{r:02x}{g:02x}{b:02x}")
}

fn tint_svg(template: &str, colors: &Colors) -> String {
    let p = PaletteHex::from_colors(colors);
    // Replace Stepoff Amber base tokens with the user's active palette tokens.
    template
        .replace("#ffb547", &p.accent)
        .replace("#FFB547", &p.accent)
        .replace("#59411b", &p.accent_dim)
        .replace("#59411B", &p.accent_dim)
        .replace("#141718", &p.canvas)
        .replace("#212425", &p.surface)
        .replace("#2e3132", &p.input)
}

/// Borderless tonal Qt stylesheet matching Stepoff's UI language.
pub fn render_main_qss(colors: &Colors) -> String {
    let p = PaletteHex::from_colors(colors);
    format!(
        r#"/* Stepoff Companion Theme for TeamSpeak 3
 * Generated by Stepoff from your active Look & Feel palette.
 * Borderless tonal surfaces with 2px tactical corners and crisp accent bars.
 */

QWidget {{
    background-color: {canvas};
    color: {text};
    selection-background-color: {accent_dim};
    selection-color: {text};
}}

QMainWindow, QDialog, QWizard, QDockWidget {{
    background-color: {canvas};
}}

QMenuBar, QStatusBar {{
    background-color: {chrome};
    color: {secondary};
    border: none;
}}

QMenuBar::item {{
    background: transparent;
    padding: 5px 10px;
}}

QMenuBar::item:selected, QMenuBar::item:pressed {{
    background-color: {surface};
    color: {text};
}}

QMenu {{
    background-color: {surface};
    color: {text};
    border: none;
    padding: 4px;
}}

QMenu::item {{
    padding: 6px 20px 6px 12px;
    border-radius: 2px;
}}

QMenu::item:selected {{
    background-color: {input};
    color: {text};
}}

QMenu::separator {{
    height: 1px;
    background-color: {input};
    margin: 4px 8px;
}}

QToolBar {{
    background-color: {surface};
    border: none;
    spacing: 4px;
    padding: 4px 8px;
}}

QToolBar::separator {{
    width: 1px;
    background-color: {input};
    margin: 6px 4px;
}}

QToolTip {{
    color: {text};
    background-color: {input};
    border: none;
    padding: 4px 8px;
}}

QLineEdit, QTextEdit, QPlainTextEdit, QComboBox, QSpinBox, QDoubleSpinBox,
QDateEdit, QTimeEdit, QDateTimeEdit {{
    color: {text};
    background-color: {input};
    border: none;
    border-bottom: 2px solid transparent;
    border-radius: 2px;
    padding: 4px 8px;
}}

QLineEdit:focus, QTextEdit:focus, QPlainTextEdit:focus, QComboBox:focus,
QSpinBox:focus, QDoubleSpinBox:focus {{
    border-bottom: 2px solid {accent};
}}

QComboBox::drop-down {{
    border: none;
    width: 20px;
}}

QComboBox QAbstractItemView {{
    background-color: {surface};
    color: {text};
    border: none;
    selection-background-color: {accent_dim};
    selection-color: {text};
    outline: 0;
}}

QPushButton, QToolButton {{
    color: {text};
    background-color: {surface_alt};
    border: none;
    border-bottom: 2px solid transparent;
    border-radius: 2px;
    padding: 5px 10px;
}}

QPushButton:hover, QToolButton:hover {{
    background-color: {hover};
}}

QPushButton:pressed, QToolButton:pressed {{
    background-color: {chrome};
}}

QToolButton:checked {{
    background-color: {input};
    border-bottom: 2px solid {accent};
}}

QPushButton:default {{
    background-color: {accent};
    color: {on_accent};
    font-weight: 600;
}}

QPushButton:disabled, QToolButton:disabled {{
    color: {muted};
    background-color: {chrome};
}}

QTreeView, QListView, QTableView, QAbstractItemView {{
    color: {text};
    background-color: {surface};
    alternate-background-color: {surface_alt};
    border: none;
    border-radius: 2px;
    outline: 0;
    padding: 4px;
}}

QTreeView#ServerTreeView {{
    alternate-background-color: transparent;
    qproperty-rootIsDecorated: false;
}}

QTreeView::item, QListView::item, QTableView::item {{
    padding: 3px 6px;
    border-radius: 2px;
    border-left: 3px solid transparent;
}}

QTreeView::item:hover, QListView::item:hover, QTableView::item:hover {{
    background-color: {surface_alt};
}}

QTreeView::item:selected, QListView::item:selected, QTableView::item:selected {{
    background-color: {accent_dim};
    color: {text};
    border-left: 3px solid {accent};
}}

QHeaderView::section {{
    color: {muted};
    background-color: {chrome};
    border: none;
    padding: 5px 8px;
    font-weight: 600;
}}

QTextEdit#InfoFrame {{
    background-color: {surface};
    background-image: url('styles:{theme}/watermark.png');
    background-repeat: no-repeat;
    background-position: top right;
    background-attachment: fixed;
    border: none;
    border-radius: 2px;
    padding: 10px;
}}

QTextEdit#ChatTab {{
    background-color: {surface};
    border: none;
    border-radius: 2px;
    padding: 6px;
}}

QTextEdit#ChatLineEdit {{
    background-color: {input};
    border: none;
    border-bottom: 2px solid transparent;
    border-radius: 2px;
    padding: 5px 8px;
}}

QTextEdit#ChatLineEdit:focus {{
    border-bottom: 2px solid {accent};
}}

QTextEdit#ChatLineEdit[helpTextVisible="true"] {{
    color: {muted};
}}

QTabWidget::pane {{
    border: none;
    background-color: {canvas};
    padding-top: 4px;
}}

QTabBar::tab {{
    color: {muted};
    background-color: {chrome};
    border: none;
    border-bottom: 2px solid transparent;
    border-radius: 2px;
    padding: 6px 12px;
    margin-right: 4px;
}}

QTabBar::tab:selected {{
    color: {text};
    background-color: {surface};
    border-bottom: 2px solid {accent};
    font-weight: 600;
}}

QTabBar::tab:hover:!selected {{
    color: {secondary};
    background-color: {surface_alt};
}}

QGroupBox {{
    background-color: {surface};
    border: none;
    border-radius: 2px;
    margin-top: 18px;
    padding: 10px 8px 8px 8px;
}}

QGroupBox::title {{
    color: {accent};
    subcontrol-origin: margin;
    subcontrol-position: top left;
    left: 6px;
    top: 2px;
    font-weight: 600;
}}

QCheckBox, QRadioButton {{
    color: {text};
    spacing: 6px;
}}

QCheckBox::indicator, QRadioButton::indicator {{
    width: 14px;
    height: 14px;
    background-color: {input};
    border: none;
    border-radius: 2px;
}}

QRadioButton::indicator {{
    border-radius: 7px;
}}

QCheckBox::indicator:checked, QRadioButton::indicator:checked {{
    background-color: {accent};
}}

QProgressBar {{
    color: {text};
    background-color: {input};
    border: none;
    border-radius: 2px;
    text-align: center;
}}

QProgressBar::chunk {{
    background-color: {accent};
    border-radius: 2px;
}}

QSplitter::handle {{
    background-color: {canvas};
}}

QSplitter::handle:horizontal {{
    width: 6px;
}}

QSplitter::handle:vertical {{
    height: 6px;
}}

QScrollBar:vertical {{
    width: 8px;
    background: {canvas};
    margin: 0;
}}

QScrollBar:horizontal {{
    height: 8px;
    background: {canvas};
    margin: 0;
}}

QScrollBar::handle {{
    min-height: 24px;
    min-width: 24px;
    background: {input};
    border-radius: 2px;
}}

QScrollBar::handle:hover {{
    background: {hover};
}}

QScrollBar::add-line, QScrollBar::sub-line {{
    width: 0;
    height: 0;
}}

QScrollBar::add-page, QScrollBar::sub-page {{
    background: transparent;
}}

QLabel#OptionsHeadlineTitleLabel {{
    color: {text};
    font-size: 16px;
    font-weight: 600;
}}

QLabel#OptionsHeadlineDescriptionLabel {{
    color: {secondary};
}}

QWidget#HeadlineLabel {{
    background-color: {surface};
}}

QLabel#bookmarksBanner, QLabel#identitiesBanner, QLabel#accountLoginBanner, QLabel#accountCreateBanner {{
    background-color: {surface};
    color: {text};
    padding-left: 8px;
    font-weight: 600;
    qproperty-minimumSize: 0px 32px;
}}

QStatusBar QLabel {{
    padding: 0 4px;
    border: none;
    color: {secondary};
}}
"#,
        canvas = p.canvas,
        chrome = p.chrome,
        surface = p.surface,
        surface_alt = p.surface_alt,
        input = p.input,
        hover = p.hover,
        muted = p.muted,
        secondary = p.secondary,
        text = p.text,
        accent = p.accent,
        accent_dim = p.accent_dim,
        on_accent = p.on_accent,
        theme = THEME_NAME,
    )
}

/// Matching TeamSpeak 3 chat log & InfoFrame stylesheet (`Stepoff_chat.qss`).
pub fn render_chat_qss(colors: &Colors) -> String {
    let p = PaletteHex::from_colors(colors);
    format!(
        r#"/* Stepoff Companion Chat & InfoFrame StyleSheet */

.TextMessage_UserLink,
.TextMessage_OfflineLink,
.TextMessage_ChannelLink,
.TextMessage_ServerLink {{
    color: {accent};
    text-decoration: none;
}}

.TextMessage_Welcome,
.TextMessage_HostMessage,
.TextMessage_Poke,
.TextMessage_Connected {{
    color: #4fe8b6;
}}

.TextMessage_ClientDropped,
.TextMessage_ClientKicked,
.TextMessage_ClientBanned,
.TextMessage_ServerError {{
    color: #d66b65;
}}

.TextMessage_HostName,
.TextMessage_Normal,
.TextMessage_ClientConnected,
.TextMessage_ClientJoined,
.TextMessage_Disconnected,
.TextMessage_ClientDisconnected,
.TextMessage_ClientSwitched,
.TextMessage_ClientLeft,
.TextMessage_ChannelCreated,
.TextMessage_ChannelDeleted,
.TextMessage_ChannelEdited,
.TextMessage_ChannelMoved,
.TextMessage_ServerEdited,
.TextMessage_GroupAssigned,
.TextMessage_GroupRevoked,
.TextMessage_TalkPowerAssigned,
.TextMessage_TalkPowerRevoked,
.TextMessage_TalkPowerRequested {{
    color: #66b2f2;
}}

.TextMessage_Time,
.TextMessage_BeginHistory,
.TextMessage_EndHistory {{
    color: {muted};
}}

.InfoFrame_Title .TextMessage_UserLink,
.InfoFrame_Title .TextMessage_ChannelLink,
.InfoFrame_Title .TextMessage_ServerLink {{
    color: {accent};
}}

.InfoFrame_Title .InfoFrame_CustomNick {{
    color: {text};
}}

.Highlight,
.InfoFrame_Table td.Highlight {{
    color: {accent};
}}

.Important,
.InfoFrame_Table td.Important {{
    color: #d66b65;
}}

.Active,
.InfoFrame_Table td.Active {{
    color: #4fe8b6;
}}

.Inactive,
.InfoFrame_Table td.Inactive {{
    color: {muted};
}}
"#,
        accent = p.accent,
        muted = p.muted,
        text = p.text,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::look::Palette;

    #[test]
    fn installs_updates_and_removes_theme_and_icon_pack() {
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
        assert!(ts3_dir.join("styles/Stepoff_chat.qss").is_file());
        assert!(ts3_dir.join("styles/Stepoff/watermark.png").is_file());
        assert!(ts3_dir.join("gfx/Stepoff/settings.ini").is_file());

        let qss = fs::read_to_string(ts3_dir.join("styles/Stepoff.qss")).unwrap();
        assert!(qss.contains("#141718"));
        assert!(qss.contains("#ffb547"));
        assert!(qss.contains("border: none;"));

        let player_on = fs::read_to_string(ts3_dir.join("gfx/Stepoff/player_on.svg")).unwrap();
        assert!(player_on.contains("#ffb547"));

        // Switching to Steel re-tints both QSS and SVG icons.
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

        remove_from(&ts3_dir).unwrap();
        assert!(!is_installed_in(&ts3_dir));
        assert!(!ts3_dir.join("styles/Stepoff").exists());
        assert!(!ts3_dir.join("gfx/Stepoff").exists());
    }
}
