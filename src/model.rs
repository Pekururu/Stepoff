use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RepositoryInfo {
    pub name: String,
    pub protocol: String,
    pub host: String,
    pub port: Option<i32>,
    pub path: Option<String>,
    pub anonymous: bool,
    pub source_url: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RepositorySnapshot {
    pub repository: RepositoryInfo,
    pub manifest: ManifestSummary,
    pub published_modsets: Vec<PublishedModset>,
    pub published_servers: Vec<PublishedServer>,
    pub addons: Vec<AddonCatalogEntry>,
    /// Optional addons advertised by Swifty repositories (selectable individually).
    #[serde(default)]
    pub optional_addons: Vec<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ManifestSummary {
    pub directories: usize,
    pub files: usize,
    pub total_bytes: u64,
    pub compressed_files: usize,
    pub addon_roots: usize,
    pub unhashed_files: usize,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PublishedModset {
    pub name: String,
    pub description: String,
    pub addons: Vec<String>,
    pub userconfig_folders: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PublishedServer {
    pub name: String,
    pub address: String,
    pub port: u16,
    #[serde(skip)]
    pub password: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AddonCatalogEntry {
    pub id: String,
    pub name: String,
    pub remote_path: String,
    pub files: usize,
    pub total_bytes: u64,
    pub transfer_bytes: u64,
    pub duplicate_name: bool,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncPlan {
    pub requested_addons: Vec<String>,
    pub resolved_addons: Vec<String>,
    pub missing_addons: Vec<String>,
    pub ambiguous_addons: Vec<String>,
    pub total_files: usize,
    pub verified_files: usize,
    pub download_files: usize,
    pub replacement_files: usize,
    pub download_bytes: u64,
    pub final_bytes: u64,
    pub operations: Vec<SyncPlanItem>,
    /// Files in the synced addon folders that the repository does not have.
    pub extra_files: Vec<ExtraFile>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtraFile {
    pub relative_path: String,
    pub size: u64,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncPlanItem {
    pub action: SyncAction,
    pub addon: String,
    pub relative_path: String,
    pub transfer_bytes: u64,
    pub final_bytes: u64,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum SyncAction {
    Download,
    Replace,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncResult {
    pub installed_files: usize,
    /// Files the repository no longer has.
    pub deleted_files: usize,
    pub downloaded_bytes: u64,
    pub destination: String,
}

#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum SyncPhase {
    Preparing,
    Downloading,
    Installing,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncProgress {
    pub phase: SyncPhase,
    pub downloaded_bytes: u64,
    pub total_bytes: u64,
    pub completed_files: usize,
    pub total_files: usize,
    pub current_file: Option<String>,
}

/// Emitted while verifying local files against the repository manifest.
/// Hashing every file is slow enough that the UI must show movement.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CheckProgress {
    pub phase: CheckPhase,
    pub addon: Option<String>,
    pub checked_files: usize,
    pub total_files: usize,
    pub checked_bytes: u64,
    pub total_bytes: u64,
}

#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum CheckPhase {
    /// Fetching the repository's file list; no per-file counts yet.
    Metadata,
    Verifying,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum VoiceModKind {
    Tfar,
    Acre2,
    Tre,
}

impl VoiceModKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Tfar => "TFAR",
            Self::Acre2 => "ACRE2",
            Self::Tre => "TRE",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum VoicePluginState {
    NotInstalled,
    UpToDate,
    UpdateAvailable,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DetectedVoicePlugin {
    pub kind: VoiceModKind,
    pub mod_name: String,
    pub mod_path: String,
    pub source_file: String,
    pub plugin_dll: String,
    pub state: VoicePluginState,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VoiceStatus {
    pub prefix_initialized: bool,
    pub protontricks_available: bool,
    pub protontricks_launch_available: bool,
    pub protontricks_backend: Option<String>,
    pub pipewire_available: bool,
    pub audio_input: Option<String>,
    pub audio_output: Option<String>,
    pub teamspeak_executable: Option<String>,
    pub teamspeak_installed: bool,
    pub teamspeak_running: bool,
    pub gamepad_plugin_present: bool,
    pub dark_theme_installed: bool,
    pub voice_plugins: Vec<DetectedVoicePlugin>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RuntimeComponentResult {
    pub id: String,
    pub label: String,
    pub success: bool,
    pub detail: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RuntimeSetupResult {
    pub backup_archive: String,
    pub log_file: String,
    pub components: Vec<RuntimeComponentResult>,
    pub success: bool,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginInstallResult {
    pub destination: String,
    pub backup: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProcessLaunchResult {
    pub process_id: u32,
    pub log_file: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LauncherEnvironment {
    pub game_directory: Option<String>,
    pub executable: Option<String>,
    pub prefix_directory: Option<String>,
    pub selected_proton: Option<String>,
    pub profiles: Vec<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LauncherOptionsView {
    pub settings: crate::launcher_options::LauncherSettings,
    pub environment: LauncherEnvironment,
    pub arguments: Vec<String>,
    pub command_preview: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DiagnosticStatus {
    Pass,
    Warning,
    Fail,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiagnosticCheck {
    pub id: String,
    pub label: String,
    pub status: DiagnosticStatus,
    pub summary: String,
    pub detail: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiagnosticPath {
    pub id: String,
    pub label: String,
    pub path: String,
    pub available: bool,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiagnosticLog {
    pub name: String,
    pub path: String,
    pub modified: Option<u64>,
    pub size: u64,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PrefixBackup {
    pub name: String,
    pub path: String,
    pub size: u64,
    pub modified: Option<u64>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiagnosticReport {
    pub checks: Vec<DiagnosticCheck>,
    pub paths: Vec<DiagnosticPath>,
    pub logs: Vec<DiagnosticLog>,
    pub backups: Vec<PrefixBackup>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SupportBundle {
    pub archive: String,
    pub included_files: usize,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LaunchAddonKind {
    Mod,
    Dlc,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LaunchAddonInput {
    pub kind: LaunchAddonKind,
    pub value: String,
}
