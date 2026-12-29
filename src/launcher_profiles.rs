//! Named launch setups. The active profile's setup is whatever is currently
//! saved as launch selection and launcher settings; its entry here is only
//! refreshed when another profile takes over.

use serde::{Deserialize, Serialize};
use std::{collections::HashSet, path::PathBuf};

use crate::{launch_selection::LaunchSelection, launcher_options::LauncherSettings};

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LauncherProfile {
    pub id: String,
    pub name: String,
    /// Groups, DLC, load order, server and player profile.
    #[serde(default)]
    pub selection: LaunchSelection,
    /// Startup options only; see `LauncherSettings::with_startup_options`.
    #[serde(default)]
    pub options: LauncherSettings,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct LauncherProfiles {
    pub active: String,
    pub profiles: Vec<LauncherProfile>,
}

impl Default for LauncherProfiles {
    fn default() -> Self {
        Self {
            active: "default".into(),
            profiles: vec![LauncherProfile {
                id: "default".into(),
                name: "Default".into(),
                selection: LaunchSelection::default(),
                options: LauncherSettings::default(),
            }],
        }
    }
}

impl LauncherProfiles {
    pub fn get(&self, id: &str) -> Option<&LauncherProfile> {
        self.profiles.iter().find(|profile| profile.id == id)
    }

    pub fn active_name(&self) -> &str {
        self.get(&self.active)
            .map_or("Default", |profile| &profile.name)
    }

    /// Writes the live setup into the active profile.
    pub fn capture(&mut self, selection: &LaunchSelection, settings: &LauncherSettings) {
        for profile in &mut self.profiles {
            if profile.id == self.active {
                profile.selection = selection.clone();
                profile.options = LauncherSettings::default().with_startup_options(settings);
            }
        }
    }
}

pub fn load() -> Result<LauncherProfiles, String> {
    let profiles = crate::persistence::load(&config_path()?)?;
    check(&profiles)?;
    Ok(profiles)
}

pub fn save(profiles: &LauncherProfiles) -> Result<(), String> {
    check(profiles)?;
    let path = config_path()?;
    let _lock = crate::persistence::lock(&path)?;
    crate::persistence::save(&path, profiles)
}

pub fn check(profiles: &LauncherProfiles) -> Result<(), String> {
    let (mut ids, mut names) = (HashSet::new(), HashSet::new());
    for profile in &profiles.profiles {
        if profile.id.is_empty() || !ids.insert(profile.id.as_str()) {
            return Err("launcher profiles must have unique IDs".into());
        }
        let name = &profile.name;
        if name.is_empty()
            || name.trim() != name
            || name.chars().count() > 60
            || name.chars().any(char::is_control)
        {
            return Err("Use 1 to 60 characters".into());
        }
        if !names.insert(name.to_lowercase()) {
            return Err("Another profile has this name".into());
        }
    }
    if !ids.contains(profiles.active.as_str()) {
        return Err("the active launcher profile does not exist".into());
    }
    Ok(())
}

fn config_path() -> Result<PathBuf, String> {
    crate::persistence::config_path("launcher-profiles.toml")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::launcher_options::SavedServer;

    #[test]
    fn captures_the_setup_without_shared_settings() {
        let mut selection = LaunchSelection {
            player_profile: Some("Rifleman".into()),
            ..Default::default()
        };
        selection.set_active("g1", true);
        selection
            .disabled
            .insert("g1".into(), vec!["path:/@ace".into()]);
        let settings = LauncherSettings {
            windowed: true,
            extra_arguments: vec!["-debug".into()],
            game_directory: Some("/games/arma".into()),
            servers: vec![SavedServer {
                id: "s1".into(),
                name: "Main".into(),
                address: "192.0.2.1".into(),
                port: 2302,
                password: Some("secret".into()),
                teamspeak_url: None,
                ignored_mods: Vec::new(),
            }],
            ..Default::default()
        };
        let mut profiles = LauncherProfiles::default();
        profiles.capture(&selection, &settings);

        let text = toml::to_string_pretty(&profiles).unwrap();
        assert!(!text.contains("secret"));
        let read: LauncherProfiles = toml::from_str(&text).unwrap();
        let profile = read.get("default").unwrap();
        assert_eq!(profile.selection, selection);
        assert!(profile.options.windowed && profile.options.game_directory.is_none());

        // Applying it elsewhere keeps the servers and folder of the moment.
        let current = LauncherSettings {
            windowed: false,
            ..settings
        };
        let applied = current.with_startup_options(&profile.options);
        assert!(applied.windowed);
        assert_eq!(applied.extra_arguments, ["-debug"]);
        assert_eq!(applied.servers.len(), 1);
        assert_eq!(applied.game_directory.as_deref(), Some("/games/arma"));
    }

    #[test]
    fn rejects_duplicate_names_and_a_missing_active_profile() {
        let mut profiles = LauncherProfiles::default();
        assert!(check(&profiles).is_ok());
        let mut copy = profiles.profiles[0].clone();
        copy.id = "other".into();
        copy.name = "DEFAULT".into();
        profiles.profiles.push(copy);
        assert!(check(&profiles).is_err());
        profiles.profiles.pop();
        profiles.active = "gone".into();
        assert!(check(&profiles).is_err());
    }
}
