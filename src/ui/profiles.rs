//! Launcher profiles: switching, and the dialogs that manage them.

use eframe::egui::{Align, Context, Key, Rect, Sense, pos2, vec2};

use super::{
    App,
    dialogs::{Answer, Confirm, Dialog, buttons, field, title_row},
    kit::{self, Font, rect},
    launcher, new_id,
};
use crate::{
    launch_selection,
    launcher_options::{self, LauncherSettings},
    launcher_profiles::{self, LauncherProfile, LauncherProfiles},
};

const DEFAULT_PLAYER: &str = "Default (Arma's last used)";

pub(super) struct ProfileForm {
    /// Existing profile to edit; `None` creates one from the current setup.
    id: Option<String>,
    name: String,
    player: Option<String>,
    focused: bool,
}

impl App {
    /// All profiles, with the active one brought up to date.
    pub(super) fn current_profiles(&self) -> LauncherProfiles {
        let mut profiles = self.profiles.clone();
        profiles.capture(&self.selection, &self.options.settings);
        profiles
    }

    pub(super) fn switch_profile(&mut self, id: &str) {
        if id != self.profiles.active {
            self.apply_profiles(self.current_profiles(), id);
        }
    }

    /// Saves `profiles` and makes `id` the live setup.
    fn apply_profiles(&mut self, mut profiles: LauncherProfiles, id: &str) {
        let Some(target) = profiles.get(id).cloned() else {
            return;
        };
        if !self.may_save() {
            return;
        }
        let settings = self.options.settings.with_startup_options(&target.options);
        // The new profile becomes active last: until then the file still
        // matches the live setup it describes.
        let result = launcher_profiles::save(&profiles)
            .and_then(|()| launcher_options::store(&settings))
            .and_then(|()| launch_selection::save(target.selection))
            .and_then(|selection| {
                profiles.active = id.to_owned();
                launcher_profiles::save(&profiles).map(|()| selection)
            });
        match result {
            Ok(selection) => {
                self.extra_arguments = launcher::join_arguments(&settings.extra_arguments);
                self.options.settings = settings;
                self.modline = selection.modline(&self.groups);
                self.selection = selection;
                self.profiles = profiles;
                self.invalidate_command_preview();
                self.refresh_missions();
                self.report(Ok(format!("Using profile {}", target.name)));
            }
            Err(error) => {
                let _ = launcher_options::store(&self.options.settings);
                let _ = launch_selection::save(self.selection.clone());
                self.report(Err(error));
            }
        }
    }

    pub(super) fn delete_profile(&mut self, id: &str) {
        let mut profiles = self.current_profiles();
        profiles.profiles.retain(|profile| profile.id != id);
        self.save_profiles(profiles);
    }

    pub(super) fn save_profiles(&mut self, profiles: LauncherProfiles) {
        if !self.may_save() {
            return;
        }
        match launcher_profiles::save(&profiles) {
            Ok(()) => self.profiles = profiles,
            Err(error) => self.report(Err(error)),
        }
    }

    fn save_profile_form(&mut self, form: ProfileForm) {
        self.remember_player(form.player.as_deref());
        let mut profiles = self.current_profiles();
        let name = form.name.trim().to_owned();
        let Some(id) = form.id else {
            let mut selection = self.selection.clone();
            selection.player_profile = form.player;
            let id = new_id("profile");
            profiles.profiles.push(LauncherProfile {
                id: id.clone(),
                name,
                selection,
                options: LauncherSettings::default().with_startup_options(&self.options.settings),
            });
            self.apply_profiles(profiles, &id);
            return;
        };
        if let Some(profile) = profiles.profiles.iter_mut().find(|item| item.id == id) {
            profile.name = name;
            profile.selection.player_profile = form.player.clone();
        }
        self.save_profiles(profiles);
        if id == self.profiles.active {
            let mut selection = self.selection.clone();
            selection.player_profile = form.player;
            self.save_selection(selection);
            self.refresh_missions();
        }
    }

    fn profile_summary(&self, profile: &LauncherProfile) -> String {
        let selection = &profile.selection;
        let target = if let Some(server) = selection.selected_server_id.as_ref().and_then(|id| {
            self.options
                .settings
                .servers
                .iter()
                .find(|server| server.id == *id)
        }) {
            server.name.clone()
        } else if let Some(mission) = selection.selected_mission.as_deref() {
            crate::missions::label_from_path(std::path::Path::new(mission))
        } else {
            "Main menu".into()
        };
        format!(
            "{}  ·  {target}  ·  Player: {}",
            kit::count(selection.modline(&self.groups).len(), "addon"),
            selection.player_profile.as_deref().unwrap_or("Default"),
        )
    }

    pub(super) fn profiles_dialog(&mut self, ctx: &Context) -> Option<Dialog> {
        let profiles = self.current_profiles();
        let (mut switch, mut next, mut close) = (None, None, false);
        let height = kit::dialog_height(140.0, 54.0 * profiles.profiles.len() as f32, 440.0);
        let closed = kit::modal(ctx, "profiles", vec2(600.0, height), |ui, area| {
            let y = title_row(ui, area, "Launcher profiles");
            kit::text(
                ui,
                rect(area.left() + 24.0, y - 12.0, area.width() - 48.0, 18.0),
                "Each keeps its own groups, launch target, player profile and startup options.",
                Font::Regular.id(11.5),
                kit::colors().muted,
                Align::Min,
            );
            let list = Rect::from_min_max(
                pos2(area.left(), y + 16.0),
                pos2(area.right(), area.bottom() - 60.0),
            );
            kit::scroll(ui, list, "profile-list", |ui| {
                for profile in &profiles.profiles {
                    let active = profile.id == profiles.active;
                    let (row, _) = kit::row(ui, 54.0, Sense::hover());
                    kit::row_background(ui, row, active, active, false);
                    let line = |y: f32| {
                        Rect::from_min_max(
                            pos2(row.left() + 24.0, row.top() + y),
                            pos2(row.right() - 200.0, row.top() + y + 18.0),
                        )
                    };
                    kit::text(
                        ui,
                        line(9.0),
                        &profile.name,
                        Font::Semi.id(12.5),
                        kit::colors().text,
                        Align::Min,
                    );
                    kit::text(
                        ui,
                        line(28.0),
                        &self.profile_summary(profile),
                        Font::Regular.id(11.0),
                        kit::colors().muted,
                        Align::Min,
                    );
                    if active {
                        kit::text(
                            ui,
                            kit::inset_right(row, 104.0, 76.0, 28.0),
                            "In use",
                            Font::Medium.id(11.5),
                            kit::colors().accent,
                            Align::Center,
                        );
                    } else if kit::button("Use")
                        .size(11.5)
                        .salt(&profile.id)
                        .show(ui, kit::inset_right(row, 104.0, 76.0, 28.0))
                        .clicked()
                    {
                        switch = Some(profile.id.clone());
                    }
                    if kit::icon_button("settings", &format!("Edit {}", profile.name))
                        .show(ui, kit::inset_right(row, 62.0, 34.0, 28.0))
                        .clicked()
                    {
                        next = Some(Dialog::Profile(ProfileForm {
                            id: Some(profile.id.clone()),
                            name: profile.name.clone(),
                            player: profile.selection.player_profile.clone(),
                            focused: false,
                        }));
                    }
                    let delete = kit::icon_button("trash", &format!("Delete {}", profile.name))
                        .enabled(!active)
                        .show(ui, kit::inset_right(row, 20.0, 34.0, 28.0));
                    if delete.clicked() {
                        next = Some(Dialog::Confirm(Confirm::Profile(profile.id.clone())));
                    }
                }
            });
            let y = area.bottom() - 50.0;
            if kit::button("New Profile")
                .icon("plus")
                .show(ui, rect(area.left() + 24.0, y, 130.0, 34.0))
                .on_hover_text("Starts as a copy of what is set up now")
                .clicked()
            {
                next = Some(Dialog::Profile(ProfileForm {
                    id: None,
                    name: String::new(),
                    player: self.selection.player_profile.clone(),
                    focused: false,
                }));
            }
            close = kit::button("Close")
                .show(ui, rect(area.right() - 124.0, y, 100.0, 34.0))
                .clicked();
        });
        if let Some(id) = switch {
            self.switch_profile(&id);
            return None;
        }
        next.or_else(|| (!closed && !close).then_some(Dialog::Profiles))
    }

    pub(super) fn profile_form(&mut self, ctx: &Context, mut form: ProfileForm) -> Option<Dialog> {
        let title = if form.id.is_some() {
            "Edit profile"
        } else {
            "New profile"
        };
        let mut players = vec![DEFAULT_PLAYER.to_owned()];
        players.extend(self.players());
        let mut answer = Answer::Open;
        let closed = kit::modal(ctx, "profile", vec2(460.0, 264.0), |ui, area| {
            let mut y = title_row(ui, area, title);
            let hint = "Unit night, Mission making…";
            let response = field(ui, area, &mut y, "Name", &mut form.name, hint, false);
            if !form.focused {
                response.request_focus();
                form.focused = true;
            }
            let submit = response.lost_focus() && ui.input(|input| input.key_pressed(Key::Enter));
            let (left, width) = (area.left() + 24.0, area.width() - 48.0);
            kit::text(
                ui,
                rect(left, y, width, 18.0),
                "Arma player profile",
                Font::Medium.id(11.5),
                kit::colors().secondary,
                Align::Min,
            );
            let current = form.player.as_deref().unwrap_or(DEFAULT_PLAYER);
            if let Some(index) = kit::select(
                ui,
                rect(left, y + 22.0, width, 36.0),
                "Arma player profile",
                current,
                None,
                &players,
            ) {
                form.player = (index > 0).then(|| players[index].clone());
            }
            let error = self.profile_name_error(&form);
            let named = !form.name.trim().is_empty();
            answer = buttons(
                ui,
                area,
                kit::button("Save").primary(),
                named && error.is_none(),
                error.as_deref().filter(|_| named),
            );
            if submit && error.is_none() {
                answer = Answer::Accept;
            }
        });
        match answer {
            Answer::Accept => {
                let created = form.id.is_none();
                self.save_profile_form(form);
                (!created).then_some(Dialog::Profiles)
            }
            Answer::Cancel => Some(Dialog::Profiles),
            Answer::Open => (!closed).then_some(Dialog::Profile(form)),
        }
    }

    fn profile_name_error(&self, form: &ProfileForm) -> Option<String> {
        let mut profiles = self.profiles.clone();
        let name = form.name.trim().to_owned();
        match profiles
            .profiles
            .iter_mut()
            .find(|profile| Some(&profile.id) == form.id.as_ref())
        {
            Some(profile) => profile.name = name,
            None => profiles.profiles.push(LauncherProfile {
                id: "new".into(),
                name,
                selection: Default::default(),
                options: Default::default(),
            }),
        }
        launcher_profiles::check(&profiles).err()
    }
}
