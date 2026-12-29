use std::sync::LazyLock;

pub mod addon_groups;
pub mod arma3sync;
pub mod bundles;
mod check_cache;
pub mod cli;
pub mod custom_apps;
#[cfg(target_os = "linux")]
pub mod diagnostics;
pub mod display_mode;
pub mod dlc;
pub mod game_launch;
pub mod i18n;
pub mod launch_selection;
pub mod launcher_options;
pub mod launcher_profiles;
pub mod look;
pub mod missions;
pub mod model;
pub mod notifications;
pub mod persistence;
pub mod preset;
#[cfg(target_os = "linux")]
mod process;
#[cfg(target_os = "linux")]
pub mod protontricks;
pub mod repository;
pub mod repository_store;
pub mod rpt;
pub mod secrets;
pub mod server_query;
pub mod single_instance;
pub mod sources;
pub mod steam;
pub mod ts3_theme;
pub mod ui;
pub mod updates;
#[cfg(target_os = "linux")]
pub mod voice;
pub mod voice_plugins;
pub mod window_state;
pub mod workshop_collection;

/// Shared lightweight Tokio runtime reused by repository and setup tasks so
/// each operation does not spawn and tear down a full OS thread pool.
pub(crate) fn runtime() -> &'static tokio::runtime::Runtime {
    static RUNTIME: LazyLock<tokio::runtime::Runtime> = LazyLock::new(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("failed to initialize shared tokio runtime")
    });
    &RUNTIME
}
