//! Sharing addon groups as Arma 3 Launcher presets.

use std::path::{Path, PathBuf};

use super::{App, dialogs::Dialog, kit, new_id};
use crate::{
    addon_groups::AddonGroup,
    dlc::DlcStatus,
    preset::{self, Preset, PresetDlc, PresetMod},
};

const MAX_BYTES: u64 = 8 * 1024 * 1024;

pub(super) enum Event {
    Opened(Result<Preset, String>),
    Saved(Result<PathBuf, String>),
}

/// Preset entries that are not on this computer, with where to get them.
pub(super) struct Missing {
    pub group: String,
    pub items: Vec<(String, Option<String>)>,
}

fn read(path: &Path) -> Result<Preset, String> {
    let size = std::fs::metadata(path).map_err(|error| error.to_string())?;
    if size.len() > MAX_BYTES {
        return Err("This file is too large to be a preset.".into());
    }
    let bytes = std::fs::read(path).map_err(|error| error.to_string())?;
    let mut preset = preset::parse(&String::from_utf8_lossy(&bytes))?;
    if preset.name.is_empty() {
        preset.name = path
            .file_stem()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
    }
    Ok(preset)
}

impl App {
    pub(super) fn open_preset(&self) {
        let worker = self.worker.clone();
        std::thread::spawn(move || {
            let picked = rfd::FileDialog::new()
                .set_title("Import an Arma 3 Launcher preset")
                .add_filter("Arma 3 preset", &["html", "htm"])
                .pick_file();
            if let Some(path) = picked {
                worker.send(super::Event::Preset(Event::Opened(read(&path))));
            }
        });
    }

    pub(super) fn drop_preset(&mut self, path: &Path) {
        self.preset_event(Event::Opened(read(path)));
    }

    /// Everything that would load now, as a preset.
    fn current_preset(&self) -> Preset {
        let mut active = self
            .groups
            .iter()
            .filter(|group| self.selection.is_active(group));
        let name = match (active.next(), active.next()) {
            (Some(group), None) => group.name.clone(),
            _ => "Stepoff".into(),
        };
        let mut preset = Preset {
            name,
            ..Default::default()
        };
        for id in &self.modline {
            if let Some(handle) = id.strip_prefix("dlc:") {
                if let Some(dlc) = self.dlc.dlcs.iter().find(|dlc| dlc.handle == handle) {
                    preset.dlcs.push(PresetDlc {
                        name: dlc.name.clone(),
                        app_id: dlc.app_id,
                    });
                }
            } else if let Some(addon) = self.addon(id) {
                preset
                    .mods
                    .push(PresetMod::from_addon(addon, &self.catalog));
            }
        }
        preset
    }

    pub(super) fn save_preset(&self) {
        let preset = self.current_preset();
        let worker = self.worker.clone();
        std::thread::spawn(move || {
            let file = preset
                .name
                .replace(['/', '\\', ':', '*', '?', '"', '<', '>', '|'], "_");
            let picked = rfd::FileDialog::new()
                .set_title("Export as an Arma 3 Launcher preset")
                .add_filter("Arma 3 preset", &["html"])
                .set_file_name(format!("{file}.html"))
                .save_file();
            if let Some(path) = picked {
                let result = std::fs::write(&path, preset::render(&preset))
                    .map(|()| path)
                    .map_err(|error| error.to_string());
                worker.send(super::Event::Preset(Event::Saved(result)));
            }
        });
    }

    pub(super) fn preset_event(&mut self, event: Event) {
        match event {
            Event::Saved(result) => {
                self.report(result.map(|path| format!("Exported {}", path.display())));
            }
            Event::Opened(Err(error)) => self.report(Err(error)),
            Event::Opened(Ok(preset)) => self.import_preset(preset),
        }
    }

    fn import_preset(&mut self, preset: Preset) {
        let total = preset.mods.len() + preset.dlcs.len();
        let mut ids: Vec<String> = Vec::new();
        let mut missing = Vec::new();
        for item in &preset.mods {
            match item.find(&self.catalog) {
                Some(addon) if ids.contains(&addon.id) => {}
                Some(addon) => ids.push(addon.id.clone()),
                None => missing.push((item.name.clone(), item.link())),
            }
        }
        for item in &preset.dlcs {
            let installed = self.dlc.dlcs.iter().find(|dlc| {
                dlc.app_id == item.app_id && matches!(dlc.status, DlcStatus::Installed)
            });
            match installed {
                Some(dlc) => ids.push(format!("dlc:{}", dlc.handle)),
                None => missing.push((
                    item.name.clone(),
                    Some(format!(
                        "https://store.steampowered.com/app/{}",
                        item.app_id
                    )),
                )),
            }
        }
        if ids.is_empty() {
            self.report(Err(format!(
                "None of the {} in this preset are on this computer",
                kit::count(total, "addon")
            )));
        } else {
            let name = self.free_group_name(&preset.name, "Imported preset");
            let id = new_id("group");
            let mut groups = self.groups.clone();
            groups.push(AddonGroup {
                id: id.clone(),
                name: name.clone(),
                addon_ids: ids,
                source: None,
            });
            self.save_groups(groups);
            if !self.groups.iter().any(|group| group.id == id) {
                return;
            }
            self.addons.open_groups.insert(id);
            self.report(Ok(format!(
                "Imported {name}: {} of {}",
                total - missing.len(),
                kit::count(total, "addon")
            )));
        }
        if !missing.is_empty() {
            self.dialog = Some(Dialog::Missing(Missing {
                group: preset.name,
                items: missing,
            }));
        }
    }

    /// A group name nobody uses yet, within the length groups allow.
    pub(super) fn free_group_name(&self, wanted: &str, fallback: &str) -> String {
        let clean = wanted
            .chars()
            .filter(|character| !character.is_control())
            .take(90)
            .collect::<String>();
        let base = match clean.trim() {
            "" => fallback,
            name => name,
        };
        let mut name = base.to_owned();
        let mut suffix = 2;
        while self
            .groups
            .iter()
            .any(|group| group.name.eq_ignore_ascii_case(&name))
        {
            name = format!("{base} {suffix}");
            suffix += 1;
        }
        name
    }
}
