//! Importing from Arma3Sync: what was found, then what was added.
use std::path::Path;

use eframe::egui::{self, Align, Context, Rect, pos2, vec2};

use super::{
    App, FolderTarget,
    dialogs::{Answer, Dialog, buttons, title_row},
    kit::{self, Font, rect},
    launcher,
};
use crate::{
    addon_groups,
    arma3sync::{self, Report, Settings},
    launch_selection, launcher_options, launcher_profiles, repository_store,
};

pub(super) enum Import {
    /// Nothing found, or the folder picked by hand is not usable.
    Missing(String),
    Found(Box<Settings>),
    Done(Report),
}

impl App {
    /// Looks at `folder`, or for the settings used last.
    pub(super) fn open_import(&mut self, folder: Option<&Path>) {
        let found = folder
            .map(Path::to_owned)
            .or_else(|| self.arma3sync.clone())
            .or_else(arma3sync::find);
        let import = match found.as_deref().map(arma3sync::read) {
            None => Import::Missing("No Arma3Sync settings were found on this PC".into()),
            Some(Err(error)) => Import::Missing(error),
            Some(Ok(settings)) => Import::Found(Box::new(settings)),
        };
        self.dialog = Some(Dialog::Import(import));
    }

    pub(super) fn import_dialog(&mut self, ctx: &Context, import: Import) -> Option<Dialog> {
        let (title, lines) = match &import {
            Import::Missing(reason) => (
                "Import from Arma3Sync",
                vec![
                    (reason.clone(), kit::colors().secondary),
                    (
                        "Pick the folder Arma3Sync is in, or the one with its settings.".into(),
                        kit::colors().muted,
                    ),
                ],
            ),
            Import::Found(settings) => ("Import from Arma3Sync", contents(settings)),
            Import::Done(report) => outcome(report),
        };
        let mut answer = Answer::Open;
        let mut pick = false;
        let height = kit::dialog_height(134.0, 24.0 * lines.len() as f32, 460.0);
        let closed = kit::modal(ctx, "import", vec2(560.0, height), |ui, area| {
            let y = title_row(ui, area, title);
            let list = Rect::from_min_max(
                pos2(area.left(), y),
                pos2(area.right(), area.bottom() - 66.0),
            );
            kit::scroll(ui, list, "import-list", |ui| {
                for (line, color) in &lines {
                    let (row, response) = kit::row(ui, 24.0, egui::Sense::hover());
                    let place = row.shrink2(vec2(24.0, 0.0));
                    kit::text(ui, place, line, Font::Medium.id(12.0), *color, Align::Min);
                    response.widget_info(|| {
                        egui::WidgetInfo::labeled(egui::WidgetType::Label, true, line)
                    });
                    if line.len() > 70 {
                        response.on_hover_text(line);
                    }
                }
            });
            let y = area.bottom() - 50.0;
            if let Import::Done(_) = import {
                let close = kit::button("Close").primary();
                if close
                    .show(ui, rect(area.right() - 124.0, y, 100.0, 34.0))
                    .clicked()
                {
                    answer = Answer::Cancel;
                }
                return;
            }
            pick = kit::button("Pick a Folder")
                .show(ui, rect(area.left() + 24.0, y, 120.0, 34.0))
                .clicked();
            let ready = matches!(import, Import::Found(_));
            answer = buttons(ui, area, kit::button("Import").primary(), ready, None);
        });
        if pick {
            self.pick_folder(FolderTarget::Arma3Sync, "Select the Arma3Sync folder");
        }
        match (answer, import) {
            (Answer::Accept, Import::Found(settings)) => {
                if !self.may_save() {
                    return None;
                }
                let result = arma3sync::import(&settings);
                // Also after an error: part of it may have been saved.
                self.reload();
                match result {
                    Ok(report) => {
                        self.welcome = false;
                        Some(Dialog::Import(Import::Done(report)))
                    }
                    Err(error) => Some(Dialog::Import(Import::Missing(error))),
                }
            }
            (Answer::Cancel, _) => None,
            (_, import) => (!closed).then_some(Dialog::Import(import)),
        }
    }

    /// Takes over settings that were changed on disk.
    fn reload(&mut self) {
        let mut errors = Vec::new();
        self.groups = super::load(addon_groups::list(), &mut errors);
        self.selection = super::load(launch_selection::load(), &mut errors);
        self.profiles = super::load(launcher_profiles::load(), &mut errors);
        self.options.settings = super::load(launcher_options::load(), &mut errors);
        self.repositories.saved = super::load(repository_store::list(), &mut errors);
        self.extra_arguments = launcher::join_arguments(&self.options.settings.extra_arguments);
        self.modline = self.selection.modline(&self.groups);
        self.invalidate_command_preview();
        for group in &self.groups {
            if self.selection.is_active(group) {
                self.addons.open_groups.insert(group.id.clone());
            }
        }
        if !errors.is_empty() {
            self.config_error = Some(errors.join(" · "));
        }
        self.scan();
    }
}

type Lines = Vec<(String, egui::Color32)>;

fn contents(settings: &Settings) -> Lines {
    let names = |names: Vec<&str>| match names.len() {
        0 => "none".to_owned(),
        1..=4 => names.join(", "),
        count => format!("{} and {} more", names[..3].join(", "), count - 3),
    };
    let profiles = settings.profiles.iter().map(|item| &*item.name).collect();
    let repositories = settings.repositories.iter().map(|item| &*item.name);
    let servers = settings.servers.iter().map(|item| &*item.name).collect();
    vec![
        (settings.folder.display().to_string(), kit::colors().muted),
        (format!("Profiles: {}", names(profiles)), kit::colors().text),
        (
            format!("Repositories: {}", names(repositories.collect())),
            kit::colors().text,
        ),
        (format!("Servers: {}", names(servers)), kit::colors().text),
        (
            format!(
                "{} in {}",
                kit::count(settings.group_count(), "addon group"),
                kit::count(settings.folders().len(), "addon folder")
            ),
            kit::colors().text,
        ),
        (
            "Arma3Sync's files are not changed. What Stepoff already has stays.".into(),
            kit::colors().muted,
        ),
    ]
}

fn outcome(report: &Report) -> (&'static str, Lines) {
    let mut lines = report
        .added
        .iter()
        .map(|line| (format!("Added {line}"), kit::colors().text))
        .collect::<Vec<_>>();
    if report.kept_profile {
        lines.push((
            "Your profile is still in use. Switch in Launcher Profile below.".into(),
            kit::colors().accent,
        ));
    }
    lines.extend(
        report
            .notes
            .iter()
            .map(|note| (note.clone(), kit::colors().secondary)),
    );
    if report.added.is_empty() {
        let nothing = "Stepoff already has everything from Arma3Sync.";
        lines.insert(0, (nothing.into(), kit::colors().text));
        ("Nothing new to import", lines)
    } else {
        ("Imported from Arma3Sync", lines)
    }
}
