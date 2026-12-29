//! Modal dialogs, the Ctrl+K palette and the launch status.

use std::path::Path;

use eframe::egui::{self, Align, Context, Key, Modifiers, Rect, Sense, Ui, pos2, vec2};

use super::{
    App, FolderTarget, Screen, addon_name,
    addons::{DLC_FOLDER, folder_keys},
    import::Import,
    kit::{self, Font, rect},
    new_id,
    presets::Missing,
    profiles::ProfileForm,
    server_label,
    settings::{SettingsForm, SettingsTab},
    trail,
    welcome::side_title,
};
use crate::{
    addon_groups::AddonGroup, game_launch::LaunchStep, launcher_options::SavedServer, sources,
};

pub(super) enum Dialog {
    Group(GroupForm),
    Server(ServerForm),
    DirectConnect(DirectConnectForm),
    Repository(RepositoryForm),
    Modsets,
    Profiles,
    Profile(ProfileForm),
    Missing(Missing),
    /// Files a repository no longer has, by repository ID.
    Leftovers(String),
    /// Pending sync plan breakdown, by repository ID.
    SyncPlan(String),
    CustomApps(CustomAppsForm),
    RptViewer(RptViewerState),
    WorkshopCollection(WorkshopCollectionForm),
    Confirm(Confirm),
    News,
    Import(Import),
    Settings(SettingsForm),
}

#[derive(Default)]
pub(super) struct GroupForm {
    pub name: String,
    /// Existing group to rename; `None` creates one.
    pub rename: Option<String>,
    pub focused: bool,
}

#[derive(Default)]
pub(super) struct ServerForm {
    id: Option<String>,
    name: String,
    address: String,
    port: String,
    password: String,
    teamspeak_url: String,
    ignored_mods: Vec<String>,
    show_password: bool,
    error: Option<String>,
}

impl ServerForm {
    pub fn edit(server: &SavedServer) -> Self {
        Self {
            id: Some(server.id.clone()),
            name: server.name.clone(),
            address: server.address.clone(),
            port: server.port.to_string(),
            password: server.password.clone().unwrap_or_default(),
            teamspeak_url: server.teamspeak_url.clone().unwrap_or_default(),
            ignored_mods: server.ignored_mods.clone(),
            show_password: false,
            error: None,
        }
    }
}

#[derive(Default)]
pub(super) struct DirectConnectForm {
    pub address: String,
    pub port: String,
    pub password: String,
    pub show_password: bool,
    pub error: Option<String>,
}

#[derive(Default)]
pub(super) struct CustomAppsForm {
    pub apps: Vec<crate::custom_apps::CustomApp>,
    pub name: String,
    pub executable: String,
    pub arguments: String,
    pub launch_with_arma: bool,
    pub error: Option<String>,
}

pub(super) struct RptViewerState {
    pub files: Vec<crate::rpt::RptFile>,
    pub selected: usize,
    pub errors_only: bool,
    pub content: String,
    pub notice: Option<String>,
}

#[derive(Default)]
pub(super) struct WorkshopCollectionForm {
    pub input: String,
    pub busy: bool,
    pub error: Option<String>,
}

#[derive(Default)]
pub(super) struct RepositoryForm {
    pub url: String,
    pub destination: String,
    pub busy: bool,
    pub error: Option<String>,
}

pub(super) enum Confirm {
    Groups(Vec<String>),
    Server(String),
    Repository(String),
    Source(String),
    Profile(String),
    #[cfg(target_os = "linux")]
    Linux(super::external_apps::Change),
}

#[derive(Default)]
pub(super) struct Palette {
    query: String,
    index: usize,
}

#[derive(Clone)]
enum Jump {
    Screen(Screen),
    Settings(SettingsTab),
    Addon(String),
    Group(String),
    Server(String),
    Mission(String),
}

pub(super) struct Launch {
    pub step: LaunchStep,
    pub checking_server: bool,
    pub warning: Option<crate::server_query::CompatibilityReport>,
    result: Option<Result<(), String>>,
    finished: f64,
}

impl Launch {
    pub fn new(checking_server: bool) -> Self {
        Self {
            step: LaunchStep::Mods,
            checking_server,
            warning: None,
            result: None,
            finished: 0.0,
        }
    }

    pub fn finish(&mut self, result: Result<(), String>) {
        self.checking_server = false;
        self.result = Some(result);
    }

    pub fn running(&self) -> bool {
        self.result.is_none() && self.warning.is_none()
    }
}

impl App {
    pub(super) fn dialogs(&mut self, ctx: &Context) {
        if let Some(dialog) = self.dialog.take() {
            let keep = match dialog {
                Dialog::Group(form) => self.group_dialog(ctx, form),
                Dialog::Server(form) => self.server_dialog(ctx, form),
                Dialog::DirectConnect(form) => self.direct_connect_dialog(ctx, form),
                Dialog::Repository(form) => self.repository_dialog(ctx, form),
                Dialog::Modsets => self.modsets_dialog(ctx),
                Dialog::Profiles => self.profiles_dialog(ctx),
                Dialog::Profile(form) => self.profile_form(ctx, form),
                Dialog::Missing(missing) => missing_dialog(ctx, missing),
                Dialog::Leftovers(id) => self.leftovers_dialog(ctx, id),
                Dialog::SyncPlan(id) => self.sync_plan_dialog(ctx, id),
                Dialog::CustomApps(form) => self.custom_apps_dialog(ctx, form),
                Dialog::RptViewer(state) => self.rpt_viewer_dialog(ctx, state),
                Dialog::WorkshopCollection(form) => self.workshop_collection_dialog(ctx, form),
                Dialog::Confirm(confirm) => self.confirm_dialog(ctx, confirm),
                Dialog::News => self.news_dialog(ctx),
                Dialog::Import(import) => self.import_dialog(ctx, import),
                Dialog::Settings(form) => self.settings_dialog(ctx, form),
            };
            // An action inside the dialog may have opened the next one.
            if self.dialog.is_none() {
                self.dialog = keep;
            }
        }
        if let Some(palette) = self.palette.take() {
            self.palette = self.palette_dialog(ctx, palette);
        }
        if let Some(launch) = self.launch.take() {
            self.launch = self.launch_dialog(ctx, launch);
        }
        if self.dialog.is_none()
            && self.palette.is_none()
            && self.launch.is_none()
            && self.first_start()
        {
            self.welcome_dialog(ctx);
        }
    }

    fn group_dialog(&mut self, ctx: &Context, mut form: GroupForm) -> Option<Dialog> {
        let title = if form.rename.is_some() {
            "Rename group"
        } else {
            "New group"
        };
        let name = form.name.trim().to_owned();
        let taken = self.groups.iter().any(|group| {
            Some(&group.id) != form.rename.as_ref() && group.name.eq_ignore_ascii_case(&name)
        });
        let mut answer = Answer::Open;
        let closed = kit::modal(ctx, "group", vec2(420.0, 190.0), |ui, area| {
            let mut y = title_row(ui, area, title);
            let response = field(ui, area, &mut y, "Group name", &mut form.name, "", false);
            if !form.focused {
                response.request_focus();
                form.focused = true;
            }
            let submit = response.lost_focus() && ui.input(|input| input.key_pressed(Key::Enter));
            answer = buttons(
                ui,
                area,
                kit::button("Save").primary(),
                !name.is_empty() && !taken,
                taken.then_some("Another group has this name"),
            );
            if submit && !name.is_empty() && !taken {
                answer = Answer::Accept;
            }
        });
        if matches!(answer, Answer::Accept) {
            let mut groups = self.groups.clone();
            if let Some(id) = &form.rename {
                if let Some(group) = groups.iter_mut().find(|group| group.id == *id) {
                    group.name = name;
                }
            } else {
                groups.push(AddonGroup {
                    id: new_id("group"),
                    name,
                    addon_ids: Vec::new(),
                    source: None,
                });
            }
            self.save_groups(groups);
            return None;
        }
        (!closed && matches!(answer, Answer::Open)).then_some(Dialog::Group(form))
    }

    fn server_dialog(&mut self, ctx: &Context, mut form: ServerForm) -> Option<Dialog> {
        let title = if form.id.is_some() {
            "Edit server"
        } else {
            "Add server"
        };
        let has_ignored = !form.ignored_mods.is_empty();
        let modal_height = if has_ignored { 582.0 } else { 476.0 };
        let mut answer = Answer::Open;
        let closed = kit::modal(ctx, "server", vec2(460.0, modal_height), |ui, area| {
            let mut y = title_row(ui, area, title);
            field(ui, area, &mut y, "Name", &mut form.name, "", false);
            field(
                ui,
                area,
                &mut y,
                "Address",
                &mut form.address,
                "IP or hostname",
                true,
            );
            field(ui, area, &mut y, "Port", &mut form.port, "2302", true);
            field(
                ui,
                area,
                &mut y,
                "TeamSpeak server (optional)",
                &mut form.teamspeak_url,
                "ts3server://ts.unit.org?channel=Lobby",
                true,
            );
            let (left, width) = (area.left() + 24.0, area.width() - 48.0);
            let password_label = if self.options.settings.use_keyring && crate::secrets::available()
            {
                "Password (stored in OS keyring)"
            } else {
                "Password (saved unencrypted)"
            };
            kit::text(
                ui,
                rect(left, y, width, 18.0),
                password_label,
                Font::Medium.id(11.5),
                kit::colors().secondary,
                Align::Min,
            );
            let toggle_width = 64.0;
            kit::password_input(
                ui,
                rect(left, y + 22.0, width - toggle_width - 8.0, 36.0),
                password_label,
                &mut form.password,
                "Optional",
                form.show_password,
            );
            let toggle_label = if form.show_password { "Hide" } else { "Show" };
            if kit::button(toggle_label)
                .size(11.5)
                .show(
                    ui,
                    rect(left + width - toggle_width, y + 22.0, toggle_width, 36.0),
                )
                .on_hover_text(if form.show_password {
                    "Hide password"
                } else {
                    "Reveal password"
                })
                .clicked()
            {
                form.show_password = !form.show_password;
            }
            if has_ignored {
                y += 72.0;
                kit::text(
                    ui,
                    rect(left, y, width - 76.0, 18.0),
                    &format!("Ignored server mods ({})", form.ignored_mods.len()),
                    Font::Medium.id(11.5),
                    kit::colors().secondary,
                    Align::Min,
                );
                if kit::button("Clear all")
                    .size(10.5)
                    .show(ui, rect(left + width - 68.0, y - 3.0, 68.0, 22.0))
                    .on_hover_text("Stop ignoring all dismissed server mods")
                    .clicked()
                {
                    form.ignored_mods.clear();
                }
                let box_rect = rect(left, y + 24.0, width, 68.0);
                kit::fill(ui, box_rect, kit::colors().canvas);
                ui.painter().rect_stroke(
                    box_rect,
                    egui::CornerRadius::same(2),
                    egui::Stroke::new(1.0_f32, kit::colors().border),
                    egui::StrokeKind::Inside,
                );
                let mut remove_idx: Option<usize> = None;
                let inner = box_rect.shrink(6.0);
                kit::scroll(ui, inner, "edit-ignored-mods", |ui| {
                    let row_w = inner.width().max(100.0);
                    let mut rows: Vec<Vec<(usize, String, f32)>> = vec![Vec::new()];
                    let mut cur_x = 0.0_f32;
                    for (index, item) in form.ignored_mods.iter().enumerate() {
                        let w = kit::chip_width(ui, item, row_w);
                        if !rows.last().unwrap().is_empty() && cur_x + w > row_w {
                            rows.push(Vec::new());
                            cur_x = 0.0;
                        }
                        rows.last_mut().unwrap().push((index, item.clone(), w));
                        cur_x += w + 6.0;
                    }
                    for row_items in rows {
                        let (row_rect, _) = kit::row(ui, 26.0, Sense::hover());
                        let mut x = row_rect.left();
                        for (index, item, w) in row_items {
                            let chip_rect = rect(x, row_rect.top() + 2.0, w, 22.0);
                            if kit::removable_chip(
                                ui,
                                chip_rect,
                                ("edit-ignored", index, &item),
                                &item,
                                kit::colors().border,
                                &format!("Restore {item}"),
                                &format!("{item} is ignored in mod checks for this server"),
                                &format!("Stop ignoring {item}"),
                            ) {
                                remove_idx = Some(index);
                            }
                            x += w + 6.0;
                        }
                    }
                });
                if let Some(index) = remove_idx
                    && index < form.ignored_mods.len()
                {
                    form.ignored_mods.remove(index);
                }
            }
            answer = buttons(
                ui,
                area,
                kit::button("Save").primary(),
                !form.name.trim().is_empty() && !form.address.trim().is_empty(),
                form.error.as_deref(),
            );
        });
        if matches!(answer, Answer::Accept) {
            let port = match form.port.trim() {
                "" => Ok(2302),
                port => port.parse::<u16>(),
            };
            let Ok(port) = port else {
                form.error = Some("Port must be a number up to 65535".into());
                return Some(Dialog::Server(form));
            };
            let teamspeak_url = if form.teamspeak_url.trim().is_empty() {
                None
            } else {
                match crate::launcher_options::normalize_teamspeak_url(&form.teamspeak_url) {
                    Ok(url) => Some(url),
                    Err(error) => {
                        form.error = Some(error);
                        return Some(Dialog::Server(form));
                    }
                }
            };
            let server_id = form.id.clone().unwrap_or_else(|| new_id("server"));
            let server = SavedServer {
                id: server_id.clone(),
                name: form.name.trim().into(),
                address: form.address.trim().into(),
                port,
                password: (!form.password.is_empty()).then(|| form.password.clone()),
                teamspeak_url,
                ignored_mods: form.ignored_mods.clone(),
            };
            let mut settings = self.options.settings.clone();
            match settings
                .servers
                .iter_mut()
                .find(|item| item.id == server.id)
            {
                Some(item) => *item = server,
                None => settings.servers.push(server),
            }
            // Keep the form open on a rejected address instead of losing input.
            if let Err(error) = crate::launcher_options::check(&settings) {
                form.error = Some(error);
                return Some(Dialog::Server(form));
            }
            self.save_settings(settings);
            self.recompute_server_compatibility(&server_id);
            return None;
        }
        (!closed && matches!(answer, Answer::Open)).then_some(Dialog::Server(form))
    }

    fn direct_connect_dialog(
        &mut self,
        ctx: &Context,
        mut form: DirectConnectForm,
    ) -> Option<Dialog> {
        let mut answer = Answer::Open;
        let closed = kit::modal(ctx, "direct-connect", vec2(440.0, 336.0), |ui, area| {
            let mut y = title_row(ui, area, "Direct Connect");
            field(
                ui,
                area,
                &mut y,
                "Address",
                &mut form.address,
                "IP or hostname",
                true,
            );
            field(ui, area, &mut y, "Port", &mut form.port, "2302", true);
            let (left, width) = (area.left() + 24.0, area.width() - 48.0);
            kit::text(
                ui,
                rect(left, y, width, 18.0),
                "Password (not saved)",
                Font::Medium.id(11.5),
                kit::colors().secondary,
                Align::Min,
            );
            let toggle_width = 64.0;
            kit::password_input(
                ui,
                rect(left, y + 22.0, width - toggle_width - 8.0, 36.0),
                "Password (not saved)",
                &mut form.password,
                "Optional",
                form.show_password,
            );
            if kit::button(if form.show_password { "Hide" } else { "Show" })
                .size(11.5)
                .show(
                    ui,
                    rect(left + width - toggle_width, y + 22.0, toggle_width, 36.0),
                )
                .clicked()
            {
                form.show_password = !form.show_password;
            }
            answer = buttons(
                ui,
                area,
                kit::button("Connect & Launch").primary(),
                !form.address.trim().is_empty(),
                form.error.as_deref(),
            );
        });
        if matches!(answer, Answer::Accept) {
            let port = match form.port.trim() {
                "" => Ok(2302),
                port => port.parse::<u16>(),
            };
            let Some(port) = port.ok().filter(|p| *p > 0) else {
                form.error = Some("Port must be a number from 1 to 65535".into());
                return Some(Dialog::DirectConnect(form));
            };
            let address = form.address.trim().to_owned();
            if address.is_empty() || address.contains(['\0', ' ', ';', '/', '\\']) {
                form.error = Some("Enter a valid server IP or hostname".into());
                return Some(Dialog::DirectConnect(form));
            }
            self.launch_direct_connect(crate::game_launch::DirectConnect {
                address,
                port,
                password: (!form.password.is_empty()).then_some(form.password),
            });
            return None;
        }
        (!closed && matches!(answer, Answer::Open)).then_some(Dialog::DirectConnect(form))
    }

    pub(super) fn open_custom_apps(&mut self) {
        let apps = crate::custom_apps::list().unwrap_or_default();
        self.dialog = Some(Dialog::CustomApps(CustomAppsForm {
            apps,
            ..Default::default()
        }));
    }

    pub(super) fn open_rpt_viewer(&mut self) {
        let files = crate::rpt::list(self.installation.as_ref());
        let content = files
            .first()
            .map(|f| {
                crate::rpt::read_tail(&f.path, crate::rpt::DEFAULT_TAIL_BYTES)
                    .unwrap_or_else(|error| format!("Could not read {}: {error}", f.name))
            })
            .unwrap_or_else(|| "No Arma 3 .rpt log files were found yet.".into());
        self.dialog = Some(Dialog::RptViewer(RptViewerState {
            files,
            selected: 0,
            errors_only: false,
            content,
            notice: None,
        }));
    }

    fn custom_apps_dialog(&mut self, ctx: &Context, mut form: CustomAppsForm) -> Option<Dialog> {
        let mut close = false;
        let mut browse_exe = false;
        let mut add_clicked = false;
        let mut launch_id: Option<String> = None;
        let mut toggle_id: Option<(String, bool)> = None;
        let mut delete_id: Option<String> = None;

        let closed = kit::modal(ctx, "custom-apps", vec2(660.0, 560.0), |ui, area| {
            let y = title_row(ui, area, "Custom External Apps");
            let (left, width) = (area.left() + 24.0, area.width() - 48.0);
            kit::text(
                ui,
                rect(left, y - 10.0, width, 18.0),
                "Launch companion tools (OpenTrack, TrackIR, OBS, scripts) manually or automatically with Arma 3.",
                Font::Regular.id(11.5),
                kit::colors().secondary,
                Align::Min,
            );

            let list_area = rect(left, y + 18.0, width, 214.0);
            kit::fill(ui, list_area, kit::colors().input);
            if form.apps.is_empty() {
                kit::text(
                    ui,
                    list_area,
                    "No custom apps configured yet — add one below.",
                    Font::Regular.id(12.0),
                    kit::colors().muted,
                    Align::Center,
                );
            } else {
                kit::scroll(ui, list_area, "custom-apps-list", |ui| {
                    for app in &form.apps {
                        let (row, _) = kit::row(ui, 44.0, Sense::hover());
                        let name_rect = rect(row.left() + 12.0, row.top() + 4.0, 210.0, 18.0);
                        kit::text(
                            ui,
                            name_rect,
                            &app.name,
                            Font::Semi.id(12.0),
                            kit::colors().text,
                            Align::Min,
                        );
                        kit::text(
                            ui,
                            rect(row.left() + 12.0, row.top() + 22.0, 280.0, 16.0),
                            &app.executable,
                            Font::Mono.id(10.0),
                            kit::colors().muted,
                            Align::Min,
                        );
                        if kit::checkbox(
                            ui,
                            rect(row.right() - 256.0, row.top() + 14.0, 16.0, 16.0),
                            ("auto-app", &app.id),
                            "Auto-start",
                            app.launch_with_arma,
                            true,
                        ) {
                            toggle_id = Some((app.id.clone(), !app.launch_with_arma));
                        }
                        kit::text(
                            ui,
                            rect(row.right() - 234.0, row.top(), 84.0, 44.0),
                            "With Arma",
                            Font::Regular.id(11.0),
                            kit::colors().secondary,
                            Align::Min,
                        );
                        if kit::button("Launch")
                            .size(11.0)
                            .salt(("launch", &app.id))
                            .show(ui, rect(row.right() - 144.0, row.top() + 8.0, 68.0, 28.0))
                            .clicked()
                        {
                            launch_id = Some(app.id.clone());
                        }
                        if kit::button("Remove")
                            .size(11.0)
                            .salt(("del", &app.id))
                            .show(ui, rect(row.right() - 70.0, row.top() + 8.0, 62.0, 28.0))
                            .clicked()
                        {
                            delete_id = Some(app.id.clone());
                        }
                    }
                });
            }

            let mut fy = list_area.bottom() + 16.0;
            kit::subheading(ui, rect(left, fy, width, 18.0), "ADD EXTERNAL APP");
            fy += 22.0;
            field(
                ui,
                area,
                &mut fy,
                "Name",
                &mut form.name,
                "e.g. OpenTrack",
                false,
            );
            let exe_row = fy;
            let narrow = Rect::from_min_max(area.min, pos2(area.right() - 104.0, area.bottom()));
            field(
                ui,
                narrow,
                &mut fy,
                "Executable",
                &mut form.executable,
                "/usr/bin/opentrack or C:\\Program Files\\...",
                true,
            );
            browse_exe = kit::button("Browse")
                .show(ui, rect(area.right() - 116.0, exe_row + 22.0, 92.0, 36.0))
                .clicked();
            field(
                ui,
                area,
                &mut fy,
                "Arguments (optional)",
                &mut form.arguments,
                "--minimized",
                true,
            );
            if kit::checkbox(
                ui,
                rect(left, fy, 16.0, 16.0),
                "new-app-auto",
                "Launch automatically when starting Arma 3",
                form.launch_with_arma,
                true,
            ) {
                form.launch_with_arma = !form.launch_with_arma;
            }
            kit::text(
                ui,
                rect(left + 24.0, fy - 2.0, width - 24.0, 20.0),
                "Launch automatically when starting Arma 3",
                Font::Regular.id(12.0),
                kit::colors().text,
                Align::Min,
            );
            if let Some(err) = &form.error {
                kit::text(
                    ui,
                    rect(left, area.bottom() - 48.0, width - 210.0, 34.0),
                    err,
                    Font::Regular.id(11.5),
                    kit::colors().danger,
                    Align::Min,
                );
            }
            if kit::button("Add App")
                .primary()
                .enabled(!form.name.trim().is_empty() && !form.executable.trim().is_empty())
                .show(
                    ui,
                    rect(area.right() - 214.0, area.bottom() - 48.0, 96.0, 34.0),
                )
                .clicked()
            {
                add_clicked = true;
            }
            close = kit::button("Close")
                .show(
                    ui,
                    rect(area.right() - 110.0, area.bottom() - 48.0, 86.0, 34.0),
                )
                .clicked();
        });

        if browse_exe
            && let Some(picked) = rfd::FileDialog::new()
                .set_title("Select external app executable")
                .pick_file()
        {
            form.executable = picked.to_string_lossy().into_owned();
            if form.name.trim().is_empty()
                && let Some(stem) = picked.file_stem().and_then(|s| s.to_str())
            {
                form.name = stem.to_owned();
            }
        }
        if add_clicked {
            match crate::custom_apps::add(
                form.name.clone(),
                form.executable.clone(),
                form.arguments.clone(),
                form.launch_with_arma,
            ) {
                Ok(apps) => {
                    form.apps = apps;
                    form.name.clear();
                    form.executable.clear();
                    form.arguments.clear();
                    form.launch_with_arma = false;
                    form.error = None;
                }
                Err(error) => form.error = Some(error),
            }
        }
        if let Some((id, enabled)) = toggle_id {
            match crate::custom_apps::set_launch_with_arma(&id, enabled) {
                Ok(apps) => form.apps = apps,
                Err(error) => form.error = Some(error),
            }
        }
        if let Some(id) = delete_id {
            match crate::custom_apps::remove(&id) {
                Ok(apps) => form.apps = apps,
                Err(error) => form.error = Some(error),
            }
        }
        if let Some(id) = launch_id
            && let Some(app) = form.apps.iter().find(|a| a.id == id)
        {
            match crate::custom_apps::launch(app) {
                Ok(()) => self.report(Ok(format!("Started {}", app.name))),
                Err(error) => form.error = Some(error),
            }
        }
        (!closed && !close).then_some(Dialog::CustomApps(form))
    }

    fn rpt_viewer_dialog(&mut self, ctx: &Context, mut state: RptViewerState) -> Option<Dialog> {
        let mut close = false;
        let mut clean_clicked = false;
        let mut open_folder_clicked = false;
        let mut picked_index = None;

        let closed = kit::modal(ctx, "rpt-viewer", vec2(820.0, 620.0), |ui, area| {
            let y = title_row(ui, area, "Arma 3 RPT Log Viewer");
            let (left, width) = (area.left() + 24.0, area.width() - 48.0);
            let labels: Vec<String> = state
                .files
                .iter()
                .map(|f| format!("{} ({})", f.name, kit::bytes(f.size)))
                .collect();
            let current_label = labels
                .get(state.selected)
                .map(String::as_str)
                .unwrap_or("No .rpt files found");
            if let Some(idx) = kit::select(
                ui,
                rect(left, y - 4.0, 360.0, 34.0),
                "RPT file",
                current_label,
                None,
                &labels,
            ) {
                picked_index = Some(idx);
            }
            if kit::tab(
                ui,
                rect(left + 372.0, y - 4.0, 86.0, 34.0),
                "All Lines",
                None,
                !state.errors_only,
            ) {
                state.errors_only = false;
            }
            if kit::tab(
                ui,
                rect(left + 462.0, y - 4.0, 140.0, 34.0),
                "Errors & Warnings",
                None,
                state.errors_only,
            ) {
                state.errors_only = true;
            }
            let shown = if state.errors_only {
                crate::rpt::filter_errors(&state.content)
            } else {
                state.content.clone()
            };
            if kit::button("Copy Tail")
                .enabled(!state.files.is_empty())
                .show(ui, rect(area.right() - 122.0, y - 4.0, 98.0, 34.0))
                .clicked()
            {
                ui.ctx().copy_text(shown.clone());
                state.notice = Some("Copied RPT view to clipboard".into());
            }

            let viewer = Rect::from_min_max(
                pos2(left, y + 40.0),
                pos2(area.right() - 24.0, area.bottom() - 60.0),
            );
            kit::fill(ui, viewer, kit::colors().input);
            egui::ScrollArea::both()
                .id_salt("rpt-scroll")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.set_min_width(viewer.width() - 16.0);
                    let mut text = shown;
                    ui.add(
                        egui::TextEdit::multiline(&mut text)
                            .font(Font::Mono.id(11.0))
                            .frame(false)
                            .desired_width(f32::INFINITY)
                            .interactive(false),
                    );
                });

            if kit::button("Open RPT Folder")
                .enabled(!state.files.is_empty())
                .show(ui, rect(left, area.bottom() - 48.0, 136.0, 34.0))
                .clicked()
            {
                open_folder_clicked = true;
            }
            if kit::button("Clean Old RPTs (keep 3)")
                .enabled(state.files.len() > 3)
                .show(ui, rect(left + 144.0, area.bottom() - 48.0, 184.0, 34.0))
                .clicked()
            {
                clean_clicked = true;
            }
            if let Some(notice) = &state.notice {
                kit::text(
                    ui,
                    rect(left + 338.0, area.bottom() - 48.0, width - 440.0, 34.0),
                    notice,
                    Font::Regular.id(11.5),
                    kit::colors().accent,
                    Align::Min,
                );
            }
            close = kit::button("Close")
                .show(
                    ui,
                    rect(area.right() - 110.0, area.bottom() - 48.0, 86.0, 34.0),
                )
                .clicked();
        });

        if let Some(idx) = picked_index
            && let Some(file) = state.files.get(idx)
        {
            state.selected = idx;
            state.content = crate::rpt::read_tail(&file.path, crate::rpt::DEFAULT_TAIL_BYTES)
                .unwrap_or_else(|error| format!("Could not read {}: {error}", file.name));
        }
        if open_folder_clicked
            && let Some(parent) = state
                .files
                .get(state.selected)
                .and_then(|f| f.path.parent())
        {
            self.open_path(parent);
        }
        if clean_clicked {
            match crate::rpt::clean_old(self.installation.as_ref(), 3) {
                Ok((deleted, freed)) => {
                    state.files = crate::rpt::list(self.installation.as_ref());
                    state.selected = 0;
                    state.content = state
                        .files
                        .first()
                        .map(|f| {
                            crate::rpt::read_tail(&f.path, crate::rpt::DEFAULT_TAIL_BYTES)
                                .unwrap_or_default()
                        })
                        .unwrap_or_else(|| "No Arma 3 .rpt log files found.".into());
                    state.notice = Some(format!(
                        "Removed {} ({} freed)",
                        kit::count(deleted, "file"),
                        kit::bytes(freed)
                    ));
                }
                Err(error) => state.notice = Some(error),
            }
        }
        (!closed && !close).then_some(Dialog::RptViewer(state))
    }

    fn workshop_collection_dialog(
        &mut self,
        ctx: &Context,
        mut form: WorkshopCollectionForm,
    ) -> Option<Dialog> {
        let mut answer = Answer::Open;
        let closed = kit::modal(
            ctx,
            "workshop-collection",
            vec2(540.0, 226.0),
            |ui, area| {
                let mut y = title_row(ui, area, "Import Steam Workshop Collection");
                field(
                    ui,
                    area,
                    &mut y,
                    "Collection URL or ID",
                    &mut form.input,
                    "https://steamcommunity.com/sharedfiles/filedetails/?id=...",
                    true,
                );
                let label = if form.busy { "Fetching…" } else { "Import" };
                answer = buttons(
                    ui,
                    area,
                    kit::button(label).primary(),
                    !form.busy && !form.input.trim().is_empty(),
                    form.error.as_deref(),
                );
            },
        );
        if matches!(answer, Answer::Accept) {
            match crate::workshop_collection::parse_collection_id(&form.input) {
                Ok(_) => {
                    form.busy = true;
                    form.error = None;
                    self.fetch_workshop_collection(form.input.clone());
                    return Some(Dialog::WorkshopCollection(form));
                }
                Err(error) => {
                    form.error = Some(error);
                    return Some(Dialog::WorkshopCollection(form));
                }
            }
        }
        (!closed && matches!(answer, Answer::Open)).then_some(Dialog::WorkshopCollection(form))
    }

    fn repository_dialog(&mut self, ctx: &Context, mut form: RepositoryForm) -> Option<Dialog> {
        let mut answer = Answer::Open;
        let mut browse = false;
        let closed = kit::modal(ctx, "repository", vec2(560.0, 270.0), |ui, area| {
            let mut y = title_row(ui, area, "Add repository");
            field(
                ui,
                area,
                &mut y,
                "Repository URL",
                &mut form.url,
                "https://example.org/.a3s/autoconfig or .../repo.json",
                true,
            );
            let narrow = Rect::from_min_max(area.min, pos2(area.right() - 108.0, area.bottom()));
            let row = y;
            field(
                ui,
                narrow,
                &mut y,
                "Download folder",
                &mut form.destination,
                "",
                true,
            );
            browse = kit::button("Browse")
                .show(ui, rect(area.right() - 116.0, row + 22.0, 92.0, 36.0))
                .clicked();
            let ready = !form.busy
                && !form.url.trim().is_empty()
                && Path::new(form.destination.trim()).is_absolute();
            let label = if form.busy { "Connecting…" } else { "Add" };
            answer = buttons(
                ui,
                area,
                kit::button(label).primary(),
                ready,
                form.error.as_deref(),
            );
        });
        if browse {
            self.pick_folder(FolderTarget::Repository, "Select the download folder");
        }
        if matches!(answer, Answer::Accept) {
            form.busy = true;
            form.error = None;
            self.preview_repository(
                form.url.trim().to_owned(),
                form.destination.trim().to_owned(),
            );
            return Some(Dialog::Repository(form));
        }
        (!closed && matches!(answer, Answer::Open)).then_some(Dialog::Repository(form))
    }

    pub(super) fn open_modsets(&mut self) {
        self.connect_all();
        self.dialog = Some(Dialog::Modsets);
    }

    fn modsets_dialog(&mut self, ctx: &Context) -> Option<Dialog> {
        let repositories = self.repositories.modsets();
        let mut apply = None;
        let mut close = false;
        let list: f32 = repositories
            .iter()
            .map(|(_, modsets)| 34.0 + 44.0 * modsets.as_ref().map_or(0, Vec::len) as f32)
            .sum();
        let height = kit::dialog_height(140.0, list.max(80.0), 440.0);
        let closed = kit::modal(ctx, "modsets", vec2(560.0, height), |ui, area| {
            let y = title_row(ui, area, "Repository modsets");
            kit::text(
                ui,
                rect(area.left() + 24.0, y - 12.0, area.width() - 48.0, 18.0),
                "Copies a modset into its own addon group, replacing that group's addons.",
                Font::Regular.id(11.5),
                kit::colors().muted,
                Align::Min,
            );
            let list = Rect::from_min_max(
                pos2(area.left(), y + 16.0),
                pos2(area.right(), area.bottom() - 60.0),
            );
            if repositories.is_empty() {
                super::addons::empty(
                    ui,
                    list,
                    "No repositories yet",
                    "Add one on the Repositories tab.",
                );
            }
            kit::scroll(ui, list, "modset-list", |ui| {
                for (saved, modsets) in &repositories {
                    let (row, _) = kit::row(ui, 34.0, Sense::hover());
                    kit::subheading(ui, row.shrink2(vec2(24.0, 0.0)), &saved.name.to_uppercase());
                    let note = match modsets {
                        None => Some("Not connected"),
                        Some(list) if list.is_empty() => Some("Publishes no modsets"),
                        Some(_) => None,
                    };
                    if let Some(note) = note {
                        kit::text(
                            ui,
                            row.shrink2(vec2(24.0, 0.0)),
                            note,
                            Font::Regular.id(11.0),
                            kit::colors().muted,
                            Align::Max,
                        );
                    }
                    for modset in modsets.iter().flatten() {
                        let (row, _) = kit::row(ui, 44.0, Sense::hover());
                        kit::text(
                            ui,
                            Rect::from_min_max(
                                pos2(row.left() + 24.0, row.top()),
                                pos2(row.right() - 240.0, row.bottom()),
                            ),
                            &modset.name,
                            Font::Medium.id(12.5),
                            kit::colors().text,
                            Align::Min,
                        );
                        kit::text(
                            ui,
                            kit::inset_right(row, 140.0, 90.0, 44.0),
                            &kit::count(modset.addons.len(), "addon"),
                            Font::Regular.id(11.0),
                            kit::colors().muted,
                            Align::Max,
                        );
                        if kit::button("Apply")
                            .size(11.5)
                            .salt((&saved.id, &modset.name))
                            .show(ui, kit::inset_right(row, 24.0, 100.0, 28.0))
                            .clicked()
                        {
                            apply = Some((saved.clone(), modset.clone()));
                        }
                    }
                }
            });
            close = kit::button("Close")
                .show(
                    ui,
                    rect(area.right() - 124.0, area.bottom() - 50.0, 100.0, 34.0),
                )
                .clicked();
        });
        if let Some((saved, modset)) = apply {
            self.apply_modset(&saved, &modset);
        }
        (!closed && !close).then_some(Dialog::Modsets)
    }

    fn confirm_dialog(&mut self, ctx: &Context, confirm: Confirm) -> Option<Dialog> {
        let (title, body) = match &confirm {
            Confirm::Groups(ids) => match ids.as_slice() {
                [id] => (
                    "Delete group?",
                    format!(
                        "{} will be deleted. The addons stay on disk.",
                        self.groups
                            .iter()
                            .find(|group| group.id == *id)
                            .map_or("This group", |group| &group.name)
                    ),
                ),
                many => (
                    "Delete groups?",
                    format!(
                        "{} will be deleted. The addons stay on disk.",
                        kit::count(many.len(), "group")
                    ),
                ),
            },
            Confirm::Server(id) => (
                "Delete server?",
                format!(
                    "{} will be removed from your favorites.",
                    self.options
                        .settings
                        .servers
                        .iter()
                        .find(|server| server.id == *id)
                        .map_or("This server", |server| &server.name)
                ),
            ),
            Confirm::Repository(id) => (
                "Remove repository?",
                format!(
                    "{} will be removed. Downloaded addons stay on disk.",
                    self.repositories
                        .saved
                        .iter()
                        .find(|saved| saved.id == *id)
                        .map_or("This repository", |saved| &saved.name)
                ),
            ),
            Confirm::Source(id) => (
                "Remove addon folder?",
                format!(
                    "{} will no longer be scanned. Its files stay on disk.",
                    self.source_name(id)
                ),
            ),
            Confirm::Profile(id) => (
                "Delete profile?",
                format!(
                    "{} will be deleted. Its groups and servers stay.",
                    self.profiles
                        .get(id)
                        .map_or("This profile", |profile| &profile.name)
                ),
            ),
            #[cfg(target_os = "linux")]
            Confirm::Linux(change) => {
                let (title, body) = change.question();
                (title, body.to_owned())
            }
        };
        let accept = match &confirm {
            #[cfg(target_os = "linux")]
            Confirm::Linux(_) => kit::button("Continue").primary(),
            _ => kit::button("Remove").danger(),
        };
        let mut answer = Answer::Open;
        let closed = kit::modal(ctx, "confirm", vec2(440.0, 176.0), |ui, area| {
            let y = title_row(ui, area, title);
            kit::paragraph(
                ui,
                rect(area.left() + 24.0, y - 4.0, area.width() - 48.0, 48.0),
                &body,
                kit::colors().secondary,
            );
            answer = buttons(ui, area, accept, true, None);
        });
        if matches!(answer, Answer::Accept) {
            match confirm {
                Confirm::Groups(ids) => {
                    let mut groups = self.groups.clone();
                    groups.retain(|group| !ids.contains(&group.id));
                    self.save_groups(groups);
                    let mut selection = self.selection.clone();
                    for id in &ids {
                        selection.set_active(id, false);
                    }
                    self.save_selection(selection);
                    self.addons.prune_group_selection(&self.groups);
                }
                Confirm::Server(id) => {
                    let mut settings = self.options.settings.clone();
                    settings.servers.retain(|server| server.id != id);
                    self.save_settings(settings);
                    if self.selection.selected_server_id.as_ref() == Some(&id) {
                        self.select_server(None);
                    }
                }
                Confirm::Repository(id) => self.remove_repository(&id),
                Confirm::Source(id) => self.change_sources(sources::remove(&id)),
                Confirm::Profile(id) => {
                    self.delete_profile(&id);
                    return Some(Dialog::Profiles);
                }
                #[cfg(target_os = "linux")]
                Confirm::Linux(change) => self.linux_change(change),
            }
            return None;
        }
        (!closed && matches!(answer, Answer::Open)).then_some(Dialog::Confirm(confirm))
    }

    fn matches(&self, query: &str) -> Vec<(Jump, &'static str, String, String)> {
        let query = query.trim().to_lowercase();
        let hit = |value: &str| value.to_lowercase().contains(&query);
        let mut found = Screen::ALL
            .iter()
            .filter(|(_, label, ..)| hit(label))
            .map(|(screen, label, _, icon, description)| {
                (
                    Jump::Screen(*screen),
                    *icon,
                    (*label).to_owned(),
                    (*description).to_owned(),
                )
            })
            .collect::<Vec<_>>();
        let settings_entries = [
            (
                SettingsTab::General,
                "Settings",
                "General app behavior, Look & Feel, and language",
            ),
            (
                SettingsTab::LookAndFeel,
                "Look & Feel",
                "Color palettes, custom colors, and TeamSpeak theme",
            ),
            (
                SettingsTab::Language,
                "Language",
                "Display language and future translations",
            ),
        ];
        if query.is_empty() {
            found.push((
                Jump::Settings(SettingsTab::General),
                "settings",
                "Settings".into(),
                "General app behavior, Look & Feel, and language".into(),
            ));
            return found;
        }
        found.extend(
            settings_entries
                .into_iter()
                .filter(|(_, label, description)| hit(label) || hit(description))
                .map(|(tab, label, description)| {
                    (
                        Jump::Settings(tab),
                        "settings",
                        label.to_owned(),
                        description.to_owned(),
                    )
                }),
        );
        found.extend(
            self.groups
                .iter()
                .filter(|group| hit(&group.name))
                .map(|group| {
                    (
                        Jump::Group(group.id.clone()),
                        "folder",
                        group.name.clone(),
                        format!(
                            "Addon group · {}",
                            kit::count(group.addon_ids.len(), "addon")
                        ),
                    )
                }),
        );
        found.extend(
            self.options
                .settings
                .servers
                .iter()
                .filter(|server| hit(&server.name) || hit(&server.address))
                .map(|server| {
                    (
                        Jump::Server(server.id.clone()),
                        "server",
                        server.name.clone(),
                        format!("Select server · {}", server_label(server)),
                    )
                }),
        );
        found.extend(
            self.missions
                .iter()
                .filter(|mission| {
                    hit(&mission.name)
                        || mission.terrain.as_deref().is_some_and(hit)
                        || mission.folder.as_deref().is_some_and(hit)
                })
                .take(30)
                .map(|mission| {
                    (
                        Jump::Mission(mission.path_string()),
                        "play",
                        mission.name.clone(),
                        format!("Eden Editor · {}", mission.menu_label()),
                    )
                }),
        );
        found.extend(
            self.catalog
                .iter()
                .filter(|addon| hit(addon_name(addon)) || hit(&addon.name))
                .take(50)
                .map(|addon| {
                    (
                        Jump::Addon(addon.id.clone()),
                        "tree-view",
                        addon_name(addon).to_owned(),
                        format!("Addon · {}", self.source_name(&addon.source_id)),
                    )
                }),
        );
        found.extend(
            self.dlc
                .dlcs
                .iter()
                .filter(|dlc| hit(&dlc.name))
                .map(|dlc| {
                    (
                        Jump::Addon(dlc.id()),
                        "tree-view",
                        dlc.name.clone(),
                        "DLC".into(),
                    )
                }),
        );
        found
    }

    fn palette_dialog(&mut self, ctx: &Context, mut palette: Palette) -> Option<Palette> {
        let mut jump = None;
        let mut close = false;
        let (up, down, enter) = ctx.input_mut(|input| {
            (
                input.consume_key(Modifiers::NONE, Key::ArrowUp),
                input.consume_key(Modifiers::NONE, Key::ArrowDown),
                input.key_pressed(Key::Enter),
            )
        });
        let closed = kit::modal(ctx, "palette", vec2(620.0, 428.0), |ui, area| {
            kit::icon(
                ui,
                rect(area.left() + 20.0, area.top() + 20.0, 16.0, 16.0),
                "search",
                kit::colors().accent,
            );
            let response = ui.put(
                rect(area.left() + 48.0, area.top() + 18.0, 480.0, 20.0),
                egui::TextEdit::singleline(&mut palette.query)
                    .frame(false)
                    .margin(egui::Vec2::ZERO)
                    .font(Font::Regular.id(13.5))
                    .text_color(kit::colors().text)
                    .hint_text("Search screens, addons, groups, or servers..."),
            );
            response.request_focus();
            if response.changed() {
                palette.index = 0;
            }
            let results = self.matches(&palette.query);
            let last = results.len().saturating_sub(1);
            if down {
                palette.index += 1;
            }
            if up {
                palette.index = palette.index.saturating_sub(1);
            }
            palette.index = palette.index.min(last);
            if kit::button("ESC")
                .size(10.0)
                .show(ui, rect(area.right() - 68.0, area.top() + 16.0, 48.0, 24.0))
                .clicked()
            {
                close = true;
            }
            let list = Rect::from_min_max(
                pos2(area.left() + 12.0, area.top() + 68.0),
                pos2(area.right() - 12.0, area.bottom() - 52.0),
            );
            if results.is_empty() {
                super::addons::empty(ui, list, "No matches", "Try part of a name.");
            }
            kit::scroll(ui, list, "results", |ui| {
                for (index, (target, icon, label, description)) in results.iter().enumerate() {
                    let active = index == palette.index;
                    let (row, response) = kit::row(ui, 50.0, Sense::click());
                    response.widget_info(|| {
                        egui::WidgetInfo::labeled(
                            egui::WidgetType::Button,
                            true,
                            format!("Go to {label}"),
                        )
                    });
                    let row = rect(row.left(), row.top(), row.width(), 48.0);
                    kit::row_background(ui, row, active, active, response.hovered());
                    if active && (up || down) {
                        response.scroll_to_me(None);
                    }
                    kit::icon(
                        ui,
                        kit::inset(row, 14.0, 16.0, 16.0),
                        icon,
                        if active {
                            kit::colors().accent
                        } else {
                            kit::colors().secondary
                        },
                    );
                    let width = row.width() - 90.0;
                    kit::text(
                        ui,
                        rect(row.left() + 42.0, row.top() + 7.0, width, 18.0),
                        label,
                        Font::Semi.id(13.0),
                        kit::colors().text,
                        Align::Min,
                    );
                    kit::text(
                        ui,
                        rect(row.left() + 42.0, row.top() + 26.0, width, 15.0),
                        description,
                        Font::Regular.id(11.0),
                        kit::colors().muted,
                        Align::Min,
                    );
                    if response.clicked() || (active && enter) {
                        jump = Some(target.clone());
                    }
                }
            });
            kit::text(
                ui,
                rect(area.left() + 20.0, area.bottom() - 46.0, 460.0, 46.0),
                "Click to jump  ·  ↑↓ Navigate  ·  Enter Open",
                Font::Regular.id(10.5),
                kit::colors().muted,
                Align::Min,
            );
            if kit::button("Close")
                .size(11.5)
                .show(
                    ui,
                    rect(area.right() - 94.0, area.bottom() - 37.0, 76.0, 28.0),
                )
                .clicked()
            {
                close = true;
            }
        });
        let Some(jump) = jump else {
            return (!closed && !close).then_some(palette);
        };
        match jump {
            Jump::Screen(screen) => self.screen = screen,
            Jump::Settings(tab) => self.open_settings(tab),
            Jump::Addon(id) => {
                self.screen = Screen::Addons;
                if let Some(addon) = self.addon(&id) {
                    let folders = folder_keys(addon);
                    self.addons.open_sources.extend(folders);
                } else {
                    self.addons.open_sources.insert(DLC_FOLDER.into());
                }
                self.addons.reveal(id);
            }
            Jump::Group(id) => {
                self.screen = Screen::Addons;
                self.addons.open_groups.insert(id);
            }
            Jump::Server(id) => {
                self.screen = Screen::Online;
                self.select_server(Some(id));
            }
            Jump::Mission(path) => {
                self.select_mission(Some(path));
            }
        }
        None
    }

    fn launch_dialog(&mut self, ctx: &Context, mut launch: Launch) -> Option<Launch> {
        let now = ctx.input(|input| input.time);
        if matches!(launch.result, Some(Ok(()))) {
            if launch.finished == 0.0 {
                launch.finished = now;
            } else if now - launch.finished > 2.5 {
                return None;
            }
            ctx.request_repaint_after(std::time::Duration::from_millis(250));
        }
        let failed = matches!(launch.result, Some(Err(_)));
        let started = matches!(launch.result, Some(Ok(())));
        let has_warning = launch.warning.is_some();
        let mut close = false;
        let mut launch_anyway = false;
        kit::modal(ctx, "launch", vec2(640.0, trail::SIZE.y), |ui, area| {
            let lit = if started {
                trail::STEPS
            } else {
                launch.step as usize + 1
            };
            let left = self.trail_side(ui, area, lit);
            let width = area.right() - 32.0 - left;
            side_title(
                ui,
                area,
                if has_warning {
                    "Mod mismatch detected"
                } else {
                    match &launch.result {
                        None => "Launching Arma 3",
                        Some(Ok(())) => "Arma 3 is starting",
                        Some(Err(_)) => "Arma 3 did not start",
                    }
                },
                &self.launch_target_subtitle(),
            );
            if let Some(report) = &launch.warning {
                let message = Rect::from_min_max(
                    pos2(left, area.top() + 118.0),
                    pos2(area.right() - 32.0, area.bottom() - 80.0),
                );
                kit::scroll(ui, message, "launch-compat-warning", |ui| {
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(report.summary())
                                .font(Font::Semi.id(12.5))
                                .color(kit::colors().warning),
                        )
                        .wrap(),
                    );
                    ui.add_space(6.0);
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(report.details_text())
                                .font(Font::Regular.id(11.5))
                                .color(kit::colors().text),
                        )
                        .wrap()
                        .selectable(true),
                    );
                });
            } else if let Some(Err(error)) = &launch.result {
                let message = Rect::from_min_max(
                    pos2(left, area.top() + 118.0),
                    pos2(area.right() - 32.0, area.bottom() - 80.0),
                );
                kit::scroll(ui, message, "launch-error", |ui| {
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(error)
                                .size(12.0)
                                .color(kit::colors().danger),
                        )
                        .wrap()
                        .selectable(true),
                    );
                });
            } else {
                let mods = if launch.checking_server {
                    "Checking server compatibility…".to_owned()
                } else {
                    format!(
                        "{} · {}",
                        kit::count(self.modline.len(), "mod"),
                        kit::bytes(self.total_size(&self.modline))
                    )
                };
                let steps = [
                    (LaunchStep::Mods, "Check mods", mods.as_str()),
                    (LaunchStep::Steam, "Get Steam ready", ""),
                    (LaunchStep::Game, "Start Arma 3", ""),
                ];
                for (index, (step, name, detail)) in steps.into_iter().enumerate() {
                    let row = rect(left, area.top() + 118.0 + index as f32 * 44.0, width, 40.0);
                    let done = started || step < launch.step;
                    let now = !done && step == launch.step;
                    if now {
                        kit::row_background(ui, row, true, true, false);
                    }
                    if done {
                        kit::icon(
                            ui,
                            kit::inset(row, 12.0, 14.0, 14.0),
                            "check",
                            kit::colors().text,
                        );
                    } else {
                        let color = if now {
                            kit::colors().accent
                        } else {
                            kit::colors().border
                        };
                        kit::dot(ui, pos2(row.left() + 19.0, row.center().y), 8.0, color);
                    }
                    let (font, color) = match (now, done) {
                        (true, _) => (Font::Semi, kit::colors().text),
                        (_, true) => (Font::Medium, kit::colors().text),
                        _ => (Font::Medium, kit::colors().muted),
                    };
                    kit::text(
                        ui,
                        kit::inset(row, 38.0, 170.0, 40.0),
                        name,
                        font.id(12.0),
                        color,
                        Align::Min,
                    );
                    kit::text(
                        ui,
                        kit::inset_right(row, 12.0, 210.0, 40.0),
                        detail,
                        Font::Mono.id(11.0),
                        kit::colors().secondary,
                        Align::Max,
                    );
                }
            }
            if has_warning {
                if let Some(report) = launch
                    .warning
                    .as_ref()
                    .filter(|w| !w.server_mods.is_empty())
                    && kit::button("Match Server Mods")
                        .show(ui, rect(left, area.bottom() - 64.0, 152.0, 36.0))
                        .clicked()
                {
                    let report = report.clone();
                    let (name, ignored) = self
                        .server()
                        .map(|s| (s.name.clone(), s.ignored_mods.clone()))
                        .unwrap_or_else(|| ("Server".into(), Vec::new()));
                    self.match_server_mods(&name, &report, &ignored);
                    close = true;
                }
                if kit::button("Cancel")
                    .show(
                        ui,
                        rect(area.right() - 280.0, area.bottom() - 64.0, 100.0, 36.0),
                    )
                    .clicked()
                {
                    close = true;
                }
                if kit::button("Launch Anyway")
                    .primary()
                    .show(
                        ui,
                        rect(area.right() - 172.0, area.bottom() - 64.0, 140.0, 36.0),
                    )
                    .clicked()
                {
                    launch_anyway = true;
                }
            } else {
                // Once the process is being created there is nothing safe to
                // cancel, so the button only dismisses this window.
                let label = if launch.running() { "Hide" } else { "Close" };
                if kit::button(label)
                    .show(
                        ui,
                        rect(area.right() - 132.0, area.bottom() - 64.0, 100.0, 36.0),
                    )
                    .clicked()
                {
                    close = true;
                }
            }
            if failed
                && kit::button("Open log folder")
                    .show(ui, rect(left, area.bottom() - 64.0, 140.0, 36.0))
                    .clicked()
            {
                close = true;
                match crate::game_launch::log_directory() {
                    Ok(path) => self.open_path(&path),
                    Err(error) => self.report(Err(error)),
                }
            }
        });
        if launch_anyway {
            self.launch_game(false);
            return self.launch.take();
        }
        (!close).then_some(launch)
    }
}

pub(super) enum Answer {
    Open,
    Accept,
    Cancel,
}

/// Paints the title; returns where the content below it starts.
fn missing_dialog(ctx: &Context, missing: Missing) -> Option<Dialog> {
    let mut close = false;
    let height = kit::dialog_height(150.0, 40.0 * missing.items.len() as f32, 440.0);
    let closed = kit::modal(ctx, "missing", vec2(560.0, height), |ui, area| {
        let count = kit::count(missing.items.len(), "addon");
        let y = title_row(ui, area, &format!("{count} not found"));
        kit::paragraph(
            ui,
            rect(area.left() + 24.0, y - 10.0, area.width() - 48.0, 34.0),
            &format!(
                "{} also uses these. Download them, then import the preset again.",
                missing.group
            ),
            kit::colors().muted,
        );
        let list = Rect::from_min_max(
            pos2(area.left(), y + 26.0),
            pos2(area.right(), area.bottom() - 60.0),
        );
        kit::scroll(ui, list, "missing-list", |ui| {
            for (index, (name, link)) in missing.items.iter().enumerate() {
                let (row, _) = kit::row(ui, 40.0, Sense::hover());
                kit::text(
                    ui,
                    Rect::from_min_max(
                        pos2(row.left() + 24.0, row.top()),
                        pos2(row.right() - 160.0, row.bottom()),
                    ),
                    name,
                    Font::Medium.id(12.5),
                    kit::colors().text,
                    Align::Min,
                );
                let place = kit::inset_right(row, 24.0, 116.0, 28.0);
                match link {
                    Some(link) => {
                        if let Some(ws_id) = link
                            .rsplit_once("id=")
                            .and_then(|(_, id)| id.parse::<u64>().ok())
                        {
                            let client_place = rect(place.left() - 110.0, place.top(), 102.0, 28.0);
                            if kit::button("Steam Client")
                                .size(11.0)
                                .salt((index, "steam"))
                                .show(ui, client_place)
                                .on_hover_text("Open directly in the Steam desktop client")
                                .clicked()
                            {
                                ui.ctx().open_url(egui::OpenUrl::new_tab(format!(
                                    "steam://url/CommunityFilePage/{ws_id}"
                                )));
                            }
                        }
                        if kit::button("Open in Steam")
                            .size(11.5)
                            .salt(index)
                            .show(ui, place)
                            .clicked()
                        {
                            ui.ctx().open_url(egui::OpenUrl::new_tab(link));
                        }
                    }
                    None => {
                        kit::text(
                            ui,
                            place,
                            "Local mod",
                            Font::Regular.id(11.0),
                            kit::colors().muted,
                            Align::Max,
                        );
                    }
                }
            }
        });
        close = kit::button("Close")
            .show(
                ui,
                rect(area.right() - 114.0, area.bottom() - 48.0, 90.0, 34.0),
            )
            .clicked();
    });
    (!closed && !close).then_some(Dialog::Missing(missing))
}

pub(super) fn title_row(ui: &Ui, area: Rect, title: &str) -> f32 {
    kit::text(
        ui,
        rect(
            area.left() + 24.0,
            area.top() + 18.0,
            area.width() - 48.0,
            24.0,
        ),
        title,
        Font::Bold.id(16.0),
        kit::colors().text,
        Align::Min,
    );
    area.top() + 56.0
}

/// Labelled text field; advances `y` past itself.
pub(super) fn field(
    ui: &mut Ui,
    area: Rect,
    y: &mut f32,
    label: &str,
    value: &mut String,
    hint: &str,
    mono: bool,
) -> egui::Response {
    let (left, width) = (area.left() + 24.0, area.width() - 48.0);
    kit::text(
        ui,
        rect(left, *y, width, 18.0),
        label,
        Font::Medium.id(11.5),
        kit::colors().secondary,
        Align::Min,
    );
    let response = kit::input(
        ui,
        rect(left, *y + 22.0, width, 36.0),
        label,
        value,
        hint,
        mono,
    );
    *y += 70.0;
    response
}

pub(super) fn buttons(
    ui: &Ui,
    area: Rect,
    accept: kit::Button,
    enabled: bool,
    error: Option<&str>,
) -> Answer {
    let y = area.bottom() - 50.0;
    if let Some(error) = error {
        let message = rect(area.left() + 24.0, y, area.width() - 264.0, 34.0);
        kit::text(
            ui,
            message,
            error,
            Font::Regular.id(11.5),
            kit::colors().danger,
            Align::Min,
        );
        ui.interact(message, ui.id().with("form-error"), Sense::hover())
            .on_hover_text(error);
    }
    let accepted = accept
        .enabled(enabled)
        .show(ui, rect(area.right() - 124.0, y, 100.0, 34.0))
        .clicked();
    let cancelled = kit::button("Cancel")
        .show(ui, rect(area.right() - 232.0, y, 100.0, 34.0))
        .clicked();
    match (accepted, cancelled) {
        (true, _) => Answer::Accept,
        (_, true) => Answer::Cancel,
        _ => Answer::Open,
    }
}
