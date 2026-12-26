//! Online and External Apps.

use eframe::egui::{Align, Rect, Sense, Ui, WidgetInfo, WidgetType, pos2};

use super::{
    App,
    addons::empty,
    dialogs::{Confirm, Dialog, ServerForm},
    kit::{self, Font, rect},
};

#[derive(Default)]
pub(super) struct State {
    selected: Option<String>,
}

const NOT_YET: &str = "Not available yet";

impl App {
    pub(super) fn online_screen(&mut self, ui: &mut Ui, body: Rect) {
        let (top, shift) = (body.top(), body.right() - 1260.0);
        kit::tab(
            ui,
            rect(20.0, top, 144.0, 36.0),
            "Favorite Servers",
            None,
            true,
        );
        kit::caption(
            ui,
            rect(182.0, top, 260.0, 36.0),
            &kit::count(self.options.settings.servers.len(), "server"),
            Align::Min,
        );
        let selected = self
            .online
            .selected
            .clone()
            .or_else(|| self.selection.selected_server_id.clone())
            .and_then(|id| {
                self.options
                    .settings
                    .servers
                    .iter()
                    .find(|server| server.id == id)
                    .cloned()
            });
        kit::button("Refresh Ping")
            .icon("refresh")
            .enabled(false)
            .show(ui, rect(844.0 + shift, top, 118.0, 36.0))
            .on_hover_text(NOT_YET);
        if kit::button("Edit")
            .enabled(selected.is_some())
            .show(ui, rect(970.0 + shift, top, 74.0, 36.0))
            .clicked()
            && let Some(server) = &selected
        {
            self.dialog = Some(Dialog::Server(ServerForm::edit(server)));
        }
        if kit::button("Delete")
            .icon("trash")
            .enabled(selected.is_some())
            .show(ui, rect(1052.0 + shift, top, 84.0, 36.0))
            .clicked()
            && let Some(server) = &selected
        {
            self.dialog = Some(Dialog::Confirm(Confirm::Server(server.id.clone())));
        }
        if kit::button("Add Server")
            .icon("plus")
            .show(ui, rect(1144.0 + shift, top, 116.0, 36.0))
            .clicked()
        {
            self.dialog = Some(Dialog::Server(ServerForm::default()));
        }

        let details = Rect::from_min_max(pos2(body.left(), body.bottom() - 136.0), body.max);
        let pane = Rect::from_min_max(
            pos2(body.left(), top + 52.0),
            pos2(body.right(), details.top() - 16.0),
        );
        self.server_table(ui, pane, selected.as_ref().map(|server| server.id.as_str()));
        kit::fill(ui, details, kit::SURFACE);
        let left = details.left() + 20.0;
        kit::icon(
            ui,
            rect(left, details.top() + 15.0, 16.0, 16.0),
            "server",
            kit::ACCENT,
        );
        let title = selected.as_ref().map_or_else(
            || "NO SERVER SELECTED".to_owned(),
            |server| format!("SELECTED SERVER DETAILS  ·  {}", server.name.to_uppercase()),
        );
        kit::heading(
            ui,
            rect(
                left + 24.0,
                details.top() + 1.0,
                details.width() - 60.0,
                44.0,
            ),
            &title,
        );
        let Some(server) = selected else { return };
        let address = format!("{}:{}", server.address, server.port);
        let bottom = details.bottom() - 62.0;
        kit::text(
            ui,
            rect(left, bottom, details.width() - 420.0, 36.0),
            &format!(
                "Address: {address}  ·  {} in the current load order",
                kit::count(self.modline.len(), "addon")
            ),
            Font::Regular.id(12.0),
            kit::SECONDARY,
            Align::Min,
        );
        if kit::button("Copy Address")
            .show(ui, rect(details.right() - 366.0, bottom, 146.0, 36.0))
            .clicked()
        {
            ui.ctx().copy_text(address);
            self.report(Ok("Server address copied".into()));
        }
        if kit::button("Connect & Launch")
            .icon("play")
            .primary()
            .enabled(self.blocker.is_none() && !self.scanning)
            .show(ui, rect(details.right() - 208.0, bottom, 188.0, 36.0))
            .clicked()
        {
            self.join(server.id);
        }
    }

    fn join(&mut self, id: String) {
        self.select_server(Some(id));
        self.start_game();
    }

    fn server_table(&mut self, ui: &mut Ui, pane: Rect, selected: Option<&str>) {
        kit::fill(ui, pane, kit::SURFACE);
        let header = rect(pane.left(), pane.top(), pane.width(), 38.0);
        // The name column takes the extra width of larger windows.
        let columns = |row: Rect| {
            let from_right = |x: f32, width: f32| {
                rect(row.right() - (1260.0 - x), row.top(), width, row.height())
            };
            (
                Rect::from_min_max(
                    pos2(row.left() + 22.0, row.top()),
                    pos2(row.right() - 640.0, row.bottom()),
                ),
                from_right(640.0, 220.0),
                from_right(880.0, 60.0),
                from_right(970.0, 90.0),
            )
        };
        let (name, address, port, access) = columns(header);
        kit::column(ui, name, "SERVER NAME", Align::Min);
        kit::column(ui, address, "IP ADDRESS", Align::Min);
        kit::column(ui, port, "PORT", Align::Min);
        kit::column(ui, access, "ACCESS", Align::Min);
        kit::column(
            ui,
            kit::inset_right(header, 20.0, 126.0, 38.0),
            "ACTION",
            Align::Max,
        );
        let list = Rect::from_min_max(pos2(pane.left(), pane.top() + 38.0), pane.max);
        let servers = self.options.settings.servers.clone();
        if servers.is_empty() {
            empty(
                ui,
                list,
                "No servers yet",
                "Add a server to join it straight from the launch bar.",
            );
        }
        kit::scroll(ui, list, "servers", |ui| {
            for server in servers {
                let active = selected == Some(server.id.as_str());
                let (row, response) = kit::row(ui, 66.0, Sense::click());
                response.widget_info(|| {
                    WidgetInfo::labeled(WidgetType::Button, true, format!("Server {}", server.name))
                });
                kit::row_background(ui, row, active, active, response.hovered());
                let (name, address, port, access) = columns(row);
                kit::text(
                    ui,
                    name,
                    &server.name,
                    if active { Font::Semi } else { Font::Medium }.id(13.0),
                    kit::TEXT,
                    Align::Min,
                );
                kit::text(
                    ui,
                    address,
                    &server.address,
                    Font::Mono.id(11.5),
                    kit::SECONDARY,
                    Align::Min,
                );
                kit::text(
                    ui,
                    port,
                    &server.port.to_string(),
                    Font::Mono.id(11.5),
                    kit::MUTED,
                    Align::Min,
                );
                if server.password.is_some() {
                    kit::icon(ui, kit::inset(access, 0.0, 14.0, 14.0), "lock", kit::MUTED);
                    kit::text(
                        ui,
                        kit::inset(access, 20.0, 60.0, 66.0),
                        "Pass",
                        Font::Regular.id(11.0),
                        kit::MUTED,
                        Align::Min,
                    );
                } else {
                    kit::text(
                        ui,
                        access,
                        "Open",
                        Font::Regular.id(11.0),
                        kit::MUTED,
                        Align::Min,
                    );
                }
                let mut join = kit::button("Join")
                    .size(11.5)
                    .salt(&server.id)
                    .enabled(self.blocker.is_none() && !self.scanning);
                if active {
                    join = join.primary();
                }
                if join
                    .show(ui, kit::inset_right(row, 20.0, 102.0, 30.0))
                    .clicked()
                {
                    self.join(server.id.clone());
                }
                if response.clicked() {
                    self.online.selected = Some(server.id.clone());
                }
            }
        });
    }

    #[cfg(not(target_os = "linux"))]
    /// Layout only: the backend cannot start companion apps yet.
    pub(super) fn external_apps_screen(&mut self, ui: &mut Ui, body: Rect) {
        let (top, shift) = (body.top(), body.right() - 1260.0);
        kit::tab(ui, rect(20.0, top, 118.0, 36.0), "All Apps (0)", None, true);
        kit::button("Add App")
            .icon("plus")
            .enabled(false)
            .show(ui, rect(1154.0 + shift, top, 106.0, 36.0))
            .on_hover_text(NOT_YET);
        let pane = Rect::from_min_max(pos2(body.left(), top + 52.0), body.max);
        kit::fill(ui, pane, kit::SURFACE);
        empty(
            ui,
            pane,
            "External apps are not available yet",
            "TeamSpeak, TrackIR and Discord will start together with Arma 3 from here.",
        );
    }
}
