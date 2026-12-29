//! Favorite servers and their status.

use std::collections::HashMap;

use eframe::egui::{self, Align, CursorIcon, Rect, Sense, Ui, WidgetInfo, WidgetType, pos2};

use super::{
    App,
    addons::{drag_row, drag_scroll, empty},
    dialogs::{Confirm, Dialog, DirectConnectForm, ServerForm},
    kit::{self, Font, rect},
    new_id,
};
use crate::{
    launcher_options::{self, SavedServer},
    server_query::{self, CompatibilityReport, ServerPlayer, ServerStatus},
};

#[derive(Clone, Copy)]
struct ReorderServer(usize);

#[derive(Default)]
pub(super) struct State {
    selected: Option<String>,
    /// By `address:port`; `None` while the answer is on its way.
    statuses: HashMap<String, Option<Result<ServerStatus, String>>>,
    /// By `address:port`; `None` while the player list is on its way.
    players: HashMap<String, Option<Result<Vec<ServerPlayer>, String>>>,
    /// By server ID; `None` while a mod compatibility check is in flight.
    checks: HashMap<String, Option<CompatibilityReport>>,
    asked_repositories: bool,
}

impl State {
    pub fn set_status(&mut self, server: String, result: Result<ServerStatus, String>) {
        self.statuses.insert(server, Some(result));
    }

    pub fn set_players(&mut self, server: String, result: Result<Vec<ServerPlayer>, String>) {
        self.players.insert(server, Some(result));
    }

    pub fn set_compatibility(&mut self, server_id: String, report: CompatibilityReport) {
        self.checks.insert(server_id, Some(report));
    }

    pub fn compatibility(&self, server_id: &str) -> Option<&Option<CompatibilityReport>> {
        self.checks.get(server_id)
    }

    pub fn start_compatibility(&mut self, server_id: String) {
        self.checks.insert(server_id, None);
    }

    pub fn clear_compatibility(&mut self) {
        self.checks.clear();
    }
}

fn key(server: &SavedServer) -> String {
    format!("{}:{}", server.address, server.port)
}

impl App {
    /// Asks every server that has no answer yet.
    fn query_servers(&mut self) {
        for server in &self.options.settings.servers {
            let key = key(server);
            if self.online.statuses.contains_key(&key) {
                continue;
            }
            self.online.statuses.insert(key.clone(), None);
            let worker = self.worker.clone();
            let (address, port) = (server.address.clone(), server.port);
            std::thread::spawn(move || {
                let result = server_query::query(&address, port);
                worker.send(super::Event::Server(key, result));
            });
        }
    }

    /// Servers the repositories publish that are not in the list yet.
    fn new_servers(&self) -> Vec<SavedServer> {
        let mut known = self
            .options
            .settings
            .servers
            .iter()
            .map(key)
            .collect::<Vec<_>>();
        let mut found = Vec::new();
        for published in self.repositories.servers() {
            let server = SavedServer {
                id: format!("{}-{}", new_id("server"), found.len()),
                name: published.name.chars().take(80).collect(),
                address: published.address.clone(),
                port: published.port,
                password: published.password.clone(),
                teamspeak_url: None,
                ignored_mods: Vec::new(),
            };
            if !known.contains(&key(&server)) {
                known.push(key(&server));
                found.push(server);
            }
        }
        found
    }

    pub(super) fn online_screen(&mut self, ui: &mut Ui, body: Rect) {
        self.query_servers();
        if !std::mem::replace(&mut self.online.asked_repositories, true) {
            self.connect_all();
        }
        let (top, shift) = (body.top(), body.right() - 1260.0);
        kit::tab(
            ui,
            rect(20.0, top, 144.0, 36.0),
            "Favorite Servers",
            None,
            true,
        );
        let total = self.options.settings.servers.len();
        let mut online_count = 0usize;
        let mut offline_count = 0usize;
        let mut checking_count = 0usize;
        for server in &self.options.settings.servers {
            match self.online.statuses.get(&key(server)) {
                Some(Some(Ok(_))) => online_count += 1,
                Some(Some(Err(_))) => offline_count += 1,
                _ => checking_count += 1,
            }
        }
        let header_caption = if total == 0 {
            kit::count(0, "server")
        } else if checking_count > 0 {
            format!("{}  ·  Checking…", kit::count(total, "server"))
        } else {
            format!(
                "{}  ·  {} online  ·  {} offline",
                kit::count(total, "server"),
                online_count,
                offline_count
            )
        };
        kit::caption(
            ui,
            rect(182.0, top, 320.0, 36.0),
            &header_caption,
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
        let new_servers = self.new_servers();
        let mut toolbar_right = 1260.0 + shift;
        let add_btn = rect(toolbar_right - 116.0, top, 116.0, 36.0);
        if kit::button("Add Server")
            .icon("plus")
            .show(ui, add_btn)
            .clicked()
        {
            self.dialog = Some(Dialog::Server(ServerForm::default()));
        }
        toolbar_right = add_btn.left() - 8.0;
        let direct_btn = rect(toolbar_right - 122.0, top, 122.0, 36.0);
        if kit::button("Direct Connect")
            .show(ui, direct_btn)
            .on_hover_text("Join an IP:Port directly without saving a favorite")
            .clicked()
        {
            self.dialog = Some(Dialog::DirectConnect(DirectConnectForm::default()));
        }
        toolbar_right = direct_btn.left() - 8.0;
        let del_btn = rect(toolbar_right - 84.0, top, 84.0, 36.0);
        if kit::button("Delete")
            .icon("trash")
            .enabled(selected.is_some())
            .show(ui, del_btn)
            .clicked()
            && let Some(server) = &selected
        {
            self.dialog = Some(Dialog::Confirm(Confirm::Server(server.id.clone())));
        }
        toolbar_right = del_btn.left() - 8.0;
        let edit_btn = rect(toolbar_right - 74.0, top, 74.0, 36.0);
        if kit::button("Edit")
            .enabled(selected.is_some())
            .show(ui, edit_btn)
            .clicked()
            && let Some(server) = &selected
        {
            self.dialog = Some(Dialog::Server(ServerForm::edit(server)));
        }
        toolbar_right = edit_btn.left() - 8.0;
        let waiting = self.online.statuses.values().any(Option::is_none);
        let refresh_btn = rect(toolbar_right - 118.0, top, 118.0, 36.0);
        if kit::button("Refresh Ping")
            .icon("refresh")
            .enabled(!waiting && !self.options.settings.servers.is_empty())
            .show(ui, refresh_btn)
            .clicked()
        {
            self.online.statuses.clear();
            self.online.players.clear();
        }
        toolbar_right = refresh_btn.left() - 8.0;
        if !new_servers.is_empty()
            && kit::button(&format!("Add {} from Repos", new_servers.len()))
                .show(ui, rect(toolbar_right - 150.0, top, 150.0, 36.0))
                .on_hover_text("Servers your repositories publish that are not listed here yet")
                .clicked()
        {
            let mut settings = self.options.settings.clone();
            for server in new_servers {
                settings.servers.push(server);
                // One bad entry should not keep the others out.
                if let Err(error) = launcher_options::check(&settings) {
                    settings.servers.pop();
                    self.report(Err(error));
                }
            }
            self.save_settings(settings);
        }

        let selected_compat = selected
            .as_ref()
            .and_then(|server| self.online.compatibility(&server.id).cloned());
        let has_missing_chips = matches!(
            &selected_compat,
            Some(Some(report)) if !report.missing_entries.is_empty()
        );
        let details_height = if has_missing_chips { 170.0 } else { 136.0 };
        let details =
            Rect::from_min_max(pos2(body.left(), body.bottom() - details_height), body.max);
        let pane = Rect::from_min_max(
            pos2(body.left(), top + 52.0),
            pos2(body.right(), details.top() - 16.0),
        );
        self.server_table(ui, pane, selected.as_ref().map(|server| server.id.as_str()));
        kit::fill(ui, details, kit::colors().surface);
        let left = details.left() + 20.0;
        kit::icon(
            ui,
            rect(left, details.top() + 15.0, 16.0, 16.0),
            "server",
            kit::colors().accent,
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
                details.width() - 220.0,
                44.0,
            ),
            &title,
        );
        let Some(server) = selected else { return };
        let (badge_label, badge_color) = match self.online.statuses.get(&key(&server)) {
            Some(Some(Ok(st))) => (format!("ONLINE  ·  {} ms", st.ping), kit::colors().success),
            Some(Some(Err(_))) => ("OFFLINE".to_owned(), kit::colors().danger),
            _ => ("CHECKING…".to_owned(), kit::colors().muted),
        };
        let badge_area = rect(details.right() - 184.0, details.top() + 1.0, 164.0, 44.0);
        let badge_w = kit::tracked(
            ui,
            badge_area,
            &badge_label,
            Font::Semi.id(11.0),
            badge_color,
            Align::Max,
            0.5,
        );
        kit::dot(
            ui,
            pos2(badge_area.right() - badge_w - 11.0, badge_area.center().y),
            7.0,
            badge_color,
        );
        let server_key = key(&server);
        if !self.online.players.contains_key(&server_key) {
            self.online.players.insert(server_key.clone(), None);
            let worker = self.worker.clone();
            let (addr, port) = (server.address.clone(), server.port);
            std::thread::spawn(move || {
                let result = server_query::query_players(&addr, port);
                worker.send(super::Event::ServerPlayers(server_key, result));
            });
        }
        let address = format!("{}:{}", server.address, server.port);
        let bottom = details.bottom() - 62.0;
        let players_summary = match self.online.players.get(&key(&server)) {
            Some(Some(Ok(players))) if !players.is_empty() => {
                let preview = players
                    .iter()
                    .take(4)
                    .map(|p| format!("{} ({})", p.name, p.duration_label()))
                    .collect::<Vec<_>>()
                    .join(", ");
                let suffix = if players.len() > 4 {
                    format!(" +{} more", players.len() - 4)
                } else {
                    String::new()
                };
                Some((
                    format!("  ·  Online: {preview}{suffix}"),
                    players
                        .iter()
                        .map(|p| format!("{}  ({})", p.name, p.duration_label()))
                        .collect::<Vec<_>>()
                        .join("\n"),
                ))
            }
            _ => None,
        };
        let status = match self.online.statuses.get(&key(&server)) {
            Some(Some(Ok(status))) => {
                let part = |value: &str, none: &str| match value {
                    "" => none.to_owned(),
                    value => value.to_owned(),
                };
                format!(
                    "Mission: {}  ·  Map: {}{}",
                    part(&status.mission, "none running"),
                    part(&status.map, "unknown"),
                    players_summary
                        .as_ref()
                        .map(|(s, _)| s.as_str())
                        .unwrap_or("")
                )
            }
            Some(Some(Err(error))) => format!("{error}. The server may be off or hide its status."),
            _ => "Asking the server…".into(),
        };
        let line = rect(left, details.top() + 42.0, details.width() - 40.0, 22.0);
        let status_resp = ui.interact(line, ui.id().with("server-status"), Sense::hover());
        status_resp.widget_info(|| WidgetInfo::labeled(WidgetType::Label, true, &status));
        if let Some((_, tooltip)) = players_summary {
            status_resp.on_hover_text(format!("Connected players:\n{tooltip}"));
        }
        kit::text(
            ui,
            line,
            &status,
            Font::Medium.id(12.0),
            kit::colors().text,
            Align::Min,
        );
        let compat_state = selected_compat;
        let checking_compat = matches!(compat_state, Some(None));
        let matchable_report = match &compat_state {
            Some(Some(report)) if !report.server_mods.is_empty() => Some(report.clone()),
            _ => None,
        };
        let mut ignore_requested: Option<String> = None;
        if let Some(Some(report)) = &compat_state
            && !report.missing_entries.is_empty()
        {
            let chip_y = details.top() + 70.0;
            let chip_h = 22.0;
            let row_right = details.right() - 20.0;
            let mut x = left;
            let prefix_w = kit::text(
                ui,
                rect(x, chip_y, 72.0, chip_h),
                "Missing:",
                Font::Medium.id(11.5),
                kit::colors().warning,
                Align::Min,
            );
            x += prefix_w + 8.0;
            let total = report.missing_entries.len();
            let mut shown = 0usize;
            for (index, entry) in report.missing_entries.iter().enumerate() {
                let remaining_after = total - index - 1;
                let overflow_reserve = if remaining_after > 0 { 76.0 } else { 0.0 };
                let short = entry.short_name();
                let available = row_right - x - overflow_reserve;
                let width = kit::chip_width(ui, &short, 210.0);
                if shown > 0 && width > available {
                    break;
                }
                let chip_w = width.min((row_right - x).max(44.0));
                let chip_rect = rect(x, chip_y, chip_w, chip_h);
                let detail = entry.display_label();
                let body_tip =
                    format!("{detail}\nClick × to ignore for this server (reversible in Edit)");
                let dismiss_tip = format!("Ignore {short} for this server");
                if kit::removable_chip(
                    ui,
                    chip_rect,
                    (&server.id, index, &short),
                    &short,
                    kit::colors().warning,
                    &format!("Ignore {short}"),
                    &body_tip,
                    &dismiss_tip,
                ) {
                    ignore_requested = Some(entry.ignore_key());
                }
                x += chip_w + 6.0;
                shown += 1;
            }
            if shown < total {
                let rest = total - shown;
                let more_label = format!("+{rest} more");
                let more_w = (kit::chip_width(ui, &more_label, 96.0) - 14.0).max(58.0);
                let more_rect = rect(x, chip_y, more_w.min((row_right - x).max(44.0)), chip_h);
                kit::fill(ui, more_rect, kit::colors().input);
                ui.painter().rect_stroke(
                    more_rect,
                    egui::CornerRadius::same(2),
                    egui::Stroke::new(1.0_f32, kit::colors().border),
                    egui::StrokeKind::Inside,
                );
                kit::text(
                    ui,
                    more_rect,
                    &more_label,
                    Font::Medium.id(11.0),
                    kit::colors().secondary,
                    Align::Center,
                );
                let hidden_tip = report.missing_entries[shown..]
                    .iter()
                    .map(|m| format!("• {}", m.display_label()))
                    .collect::<Vec<_>>()
                    .join("\n");
                ui.interact(
                    more_rect,
                    ui.id().with(("missing-more", &server.id)),
                    Sense::hover(),
                )
                .on_hover_text(hidden_tip);
            }
        }
        if let Some(mod_key) = ignore_requested {
            self.ignore_server_mod(&server.id, &mod_key);
        }

        let compat_state = self.online.compatibility(&server.id).cloned();
        let (status_text, status_color, sub_tip) = match compat_state {
            Some(None) => (
                "Checking server mod compatibility…".to_owned(),
                kit::colors().accent,
                None,
            ),
            Some(Some(report)) => {
                let color = if report.has_issues() {
                    kit::colors().warning
                } else if report.query_error.is_some() {
                    kit::colors().muted
                } else {
                    kit::colors().success
                };
                let tip = report.details_text();
                (report.summary(), color, (!tip.is_empty()).then_some(tip))
            }
            None => (
                format!(
                    "{} in the current load order",
                    kit::count(self.modline.len(), "addon")
                ),
                kit::colors().secondary,
                None,
            ),
        };
        let is_active_target =
            self.selection.selected_server_id.as_deref() == Some(server.id.as_str());
        let mut btn_right = details.right() - 20.0;
        if !is_active_target {
            let target_btn = rect(btn_right - 134.0, bottom, 134.0, 36.0);
            if kit::button("Set as Target")
                .show(ui, target_btn)
                .on_hover_text("Select this server in the bottom bar Launch Target")
                .clicked()
            {
                self.select_server(Some(server.id.clone()));
                self.report(Ok(format!("Launch target set to {}", server.name)));
            }
            btn_right = target_btn.left() - 8.0;
        }
        if let Some(ts_url) = server.teamspeak_url.clone() {
            let ts_btn = rect(btn_right - 92.0, bottom, 92.0, 36.0);
            if kit::button("Join TS3")
                .show(ui, ts_btn)
                .on_hover_text(&ts_url)
                .clicked()
            {
                match crate::voice_plugins::launch_teamspeak_with_url(Some(&ts_url)) {
                    Ok(()) => self.report(Ok("Opening TeamSpeak server…".into())),
                    Err(error) => self.report(Err(error)),
                }
            }
            btn_right = ts_btn.left() - 8.0;
        }
        if let Some(report) = matchable_report {
            let match_btn = rect(btn_right - 116.0, bottom, 116.0, 36.0);
            if kit::button("Match Mods")
                .primary()
                .show(ui, match_btn)
                .on_hover_text("Activate a group matching this server's required mods and open Steam links for missing ones")
                .clicked()
            {
                self.match_server_mods(&server.name, &report, &server.ignored_mods);
            }
            btn_right = match_btn.left() - 8.0;
        }
        let copy_btn = rect(btn_right - 118.0, bottom, 118.0, 36.0);
        if kit::button("Copy Address").show(ui, copy_btn).clicked() {
            ui.ctx().copy_text(address.clone());
            self.report(Ok("Server address copied".into()));
        }
        btn_right = copy_btn.left() - 8.0;
        let check_btn = rect(btn_right - 122.0, bottom, 122.0, 36.0);
        if kit::button(if checking_compat {
            "Checking…"
        } else {
            "Check Mods"
        })
        .icon("modsets-check")
        .enabled(!checking_compat)
        .show(ui, check_btn)
        .on_hover_text("Compare active load order against this server's required mods and pending repo updates")
        .clicked()
        {
            self.check_server_compatibility(&server);
        }
        btn_right = check_btn.left() - 12.0;

        let sub_rect = rect(left, bottom, (btn_right - left).max(120.0), 36.0);
        let addr_text = format!("Address: {address}");
        let addr_w = kit::text(
            ui,
            sub_rect,
            &addr_text,
            Font::Regular.id(12.0),
            kit::colors().secondary,
            Align::Min,
        );
        let sep_x = sub_rect.left() + addr_w;
        if sep_x < sub_rect.right() - 12.0 {
            let sep_w = kit::text(
                ui,
                Rect::from_min_max(pos2(sep_x, sub_rect.top()), sub_rect.max),
                "  ·  ",
                Font::Regular.id(12.0),
                kit::colors().muted,
                Align::Min,
            );
            let status_x = sep_x + sep_w;
            if status_x < sub_rect.right() {
                let status_rect = Rect::from_min_max(pos2(status_x, sub_rect.top()), sub_rect.max);
                kit::text(
                    ui,
                    status_rect,
                    &status_text,
                    Font::Medium.id(12.0),
                    status_color,
                    Align::Min,
                );
                if let Some(tip) = sub_tip {
                    ui.interact(
                        status_rect,
                        ui.id().with(("compat-tip", &server.id)),
                        Sense::hover(),
                    )
                    .on_hover_text(tip);
                }
            }
        }
    }

    fn server_table(&mut self, ui: &mut Ui, pane: Rect, selected: Option<&str>) {
        kit::fill(ui, pane, kit::colors().surface);
        let header = rect(pane.left(), pane.top(), pane.width(), 38.0);
        // The name column takes the extra width of larger windows.
        let columns = |row: Rect| {
            let from_right = |x: f32, width: f32| {
                rect(row.right() - (1260.0 - x), row.top(), width, row.height())
            };
            (
                Rect::from_min_max(
                    pos2(row.left() + 34.0, row.top()),
                    pos2(row.right() - 848.0, row.bottom()),
                ),
                from_right(420.0, 174.0),
                from_right(602.0, 54.0),
                from_right(664.0, 92.0),
                [from_right(764.0, 74.0), from_right(846.0, 72.0)],
                from_right(926.0, 72.0),
            )
        };
        let (name, address, port, status_col, [ping, players], access) = columns(header);
        kit::column(ui, name, "SERVER NAME", Align::Min);
        kit::column(ui, address, "IP ADDRESS", Align::Min);
        kit::column(ui, port, "PORT", Align::Min);
        kit::column(ui, status_col, "STATUS", Align::Min);
        kit::column(ui, ping, "PING", Align::Min);
        kit::column(ui, players, "PLAYERS", Align::Min);
        kit::column(ui, access, "ACCESS", Align::Min);
        kit::column(
            ui,
            kit::inset_right(header, 20.0, 126.0, 38.0),
            "LAUNCH TARGET",
            Align::Max,
        );
        let list = Rect::from_min_max(pos2(pane.left(), pane.top() + 38.0), pane.max);
        let servers = self.options.settings.servers.clone();
        if servers.is_empty() {
            empty(
                ui,
                list,
                "No servers yet",
                "Add a server to select it in the launch bar.",
            );
        }
        let can_reorder = servers.len() > 1;
        let dragged = egui::DragAndDrop::payload::<ReorderServer>(ui.ctx()).map(|item| item.0);
        let mut drop_slot: Option<(usize, f32)> = None;
        let mut reorder: Option<(usize, usize)> = None;
        let active_target_id = self.selection.selected_server_id.clone();

        kit::scroll(ui, list, "servers", |ui| {
            let pointer = dragged.and_then(|_| drag_scroll(ui, list));
            for (index, server) in servers.iter().enumerate() {
                let active = selected == Some(server.id.as_str());
                let is_target = active_target_id.as_deref() == Some(server.id.as_str());
                let (row, response) = kit::row(ui, 66.0, Sense::click());
                response.widget_info(|| {
                    WidgetInfo::labeled(WidgetType::Button, true, format!("Server {}", server.name))
                });
                kit::row_background(
                    ui,
                    row,
                    active,
                    active,
                    response.hovered() || dragged == Some(index),
                );
                if can_reorder {
                    let grip_area = rect(row.left() + 8.0, row.top(), 22.0, row.height());
                    let handle = ui
                        .interact(
                            grip_area,
                            ui.id().with(("server-drag", &server.id)),
                            Sense::drag(),
                        )
                        .on_hover_cursor(CursorIcon::Grab)
                        .on_hover_text("Drag to reorder");
                    handle.widget_info(|| {
                        WidgetInfo::labeled(
                            WidgetType::Button,
                            true,
                            format!("Reorder {}", server.name),
                        )
                    });
                    kit::drag_grip(ui, grip_area, handle.hovered() || dragged == Some(index));
                    drag_row(ui, &handle, &server.name, ReorderServer(index));
                }
                if let Some(pointer) = pointer {
                    if pointer.y >= row.top() && pointer.y <= row.bottom() {
                        if pointer.y < row.center().y {
                            drop_slot = Some((index, row.top()));
                        } else {
                            drop_slot = Some((index + 1, row.bottom()));
                        }
                    } else if index == 0 && pointer.y < row.top() {
                        drop_slot = Some((0, row.top()));
                    } else if index + 1 == servers.len() && pointer.y > row.bottom() {
                        drop_slot = Some((servers.len(), row.bottom()));
                    }
                }
                let (name, address, port, status_col, [ping, players], access) = columns(row);
                kit::text(
                    ui,
                    name,
                    &server.name,
                    if active { Font::Semi } else { Font::Medium }.id(13.0),
                    kit::colors().text,
                    Align::Min,
                );
                kit::text(
                    ui,
                    address,
                    &server.address,
                    Font::Mono.id(11.5),
                    kit::colors().secondary,
                    Align::Min,
                );
                kit::text(
                    ui,
                    port,
                    &server.port.to_string(),
                    Font::Mono.id(11.5),
                    kit::colors().muted,
                    Align::Min,
                );
                let (state_text, state_color, state_tip, delay, count, metric_color) =
                    match self.online.statuses.get(&key(server)) {
                        Some(Some(Ok(status))) => (
                            "Online",
                            kit::colors().success,
                            format!(
                                "Online · {} ms · {}/{} players{}",
                                status.ping,
                                status.players,
                                status.max_players,
                                if status.map.is_empty() {
                                    String::new()
                                } else {
                                    format!(" · {}", status.map)
                                }
                            ),
                            format!("{} ms", status.ping),
                            format!("{}/{}", status.players, status.max_players),
                            kit::colors().text,
                        ),
                        Some(Some(Err(error))) => (
                            "Offline",
                            kit::colors().danger,
                            format!(
                                "Offline ({error} on query port {})",
                                server.port.saturating_add(1)
                            ),
                            "—".into(),
                            "—".into(),
                            kit::colors().muted,
                        ),
                        _ => (
                            "Checking…",
                            kit::colors().muted,
                            "Querying server…".into(),
                            "…".into(),
                            "…".into(),
                            kit::colors().muted,
                        ),
                    };
                kit::dot(
                    ui,
                    pos2(status_col.left() + 4.0, status_col.center().y),
                    7.0,
                    state_color,
                );
                kit::text(
                    ui,
                    Rect::from_min_max(
                        pos2(status_col.left() + 14.0, status_col.top()),
                        status_col.max,
                    ),
                    state_text,
                    Font::Semi.id(11.5),
                    state_color,
                    Align::Min,
                );
                ui.interact(
                    status_col,
                    ui.id().with(("status-tip", &server.id)),
                    Sense::hover(),
                )
                .on_hover_text(state_tip);
                for (place, value) in [(ping, &delay), (players, &count)] {
                    kit::text(
                        ui,
                        place,
                        value,
                        Font::Medium.id(11.5),
                        metric_color,
                        Align::Min,
                    );
                }
                if server.password.is_some() {
                    kit::icon(
                        ui,
                        kit::inset(access, 0.0, 14.0, 14.0),
                        "lock",
                        kit::colors().muted,
                    );
                    kit::text(
                        ui,
                        kit::inset(access, 20.0, 60.0, 66.0),
                        "Pass",
                        Font::Regular.id(11.0),
                        kit::colors().muted,
                        Align::Min,
                    );
                } else {
                    kit::text(
                        ui,
                        access,
                        "Open",
                        Font::Regular.id(11.0),
                        kit::colors().muted,
                        Align::Min,
                    );
                }
                if is_target {
                    let badge = kit::inset_right(row, 20.0, 114.0, 30.0);
                    kit::icon(
                        ui,
                        kit::inset(badge, 12.0, 12.0, 12.0),
                        "check",
                        kit::colors().accent,
                    );
                    kit::text(
                        ui,
                        Rect::from_min_max(pos2(badge.left() + 28.0, badge.top()), badge.max),
                        "Active Target",
                        Font::Medium.id(11.5),
                        kit::colors().accent,
                        Align::Min,
                    );
                } else if kit::button("Set as Target")
                    .size(11.5)
                    .salt(&server.id)
                    .show(ui, kit::inset_right(row, 20.0, 114.0, 30.0))
                    .on_hover_text("Select this server in the bottom bar Launch Target")
                    .clicked()
                {
                    self.online.selected = Some(server.id.clone());
                    self.select_server(Some(server.id.clone()));
                }
                if response.clicked() {
                    self.online.selected = Some(server.id.clone());
                }
            }
            if let (Some(from), Some((to, line_y))) = (dragged, drop_slot) {
                let bar = rect(list.left() + 12.0, line_y - 1.0, list.width() - 24.0, 2.0);
                kit::fill(ui, bar, kit::colors().accent);
                if ui.input(|input| input.pointer.any_released()) {
                    reorder = Some((from, to));
                }
            }
        });
        if let Some((from, to)) = reorder {
            let mut settings = self.options.settings.clone();
            if from < settings.servers.len() {
                let target = if to > from { to - 1 } else { to };
                if target != from && target < settings.servers.len() {
                    let moved = settings.servers.remove(from);
                    settings.servers.insert(target, moved);
                    self.save_settings(settings);
                }
            }
        }
    }
}
