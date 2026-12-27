//! Addon Options: search directories and load order.

use std::path::Path;

use eframe::egui::{Align, Color32, DragAndDrop, Rect, Sense, Ui, pos2, vec2};

use super::{
    App, FolderTarget,
    addons::{drag_row, empty, panes, plain_path},
    dialogs::{Confirm, Dialog},
    kit::{self, Font, rect},
};
use crate::sources::{self, AddonSource, SourceKind, SourceStatus};

/// Height of a row in the load order.
const PRIORITY: f32 = 46.0;

/// An addon dragged to another place in the load order.
struct DraggedPriority(String);

#[derive(Default)]
pub(super) struct State {
    source: Option<String>,
    addon: Option<String>,
}

impl App {
    pub(super) fn addon_options_screen(&mut self, ui: &mut Ui, body: Rect) {
        let (left, right) = panes(body);
        self.directories_pane(ui, left);
        self.priorities_pane(ui, right);
    }

    pub(super) fn change_sources(&mut self, result: Result<Vec<AddonSource>, String>) {
        match result {
            Ok(sources) => {
                self.sources = sources;
                self.scan();
            }
            Err(error) => self.report(Err(error)),
        }
    }

    fn directories_pane(&mut self, ui: &mut Ui, pane: Rect) {
        kit::fill(ui, pane, kit::colors().surface);
        let header = rect(pane.left(), pane.top(), pane.width(), 48.0);
        kit::heading(
            ui,
            kit::inset(header, 20.0, 260.0, 48.0),
            "ADDON SEARCH DIRECTORIES",
        );
        let selected = self
            .sources
            .iter()
            .position(|source| Some(&source.id) == self.addon_options.source.as_ref());
        // Repository folders are listed first and follow the repository list.
        let first = self
            .sources
            .iter()
            .take_while(|source| source.managed_by_repository)
            .count();
        let movable = selected.filter(|index| *index >= first);
        if kit::button("Add")
            .icon("plus")
            .size(11.5)
            .show(ui, kit::inset_right(header, 168.0, 74.0, 28.0))
            .clicked()
        {
            self.pick_folder(FolderTarget::Source, "Select an addon folder");
        }
        if kit::icon_button("trash", "Remove folder from Stepoff")
            .enabled(movable.is_some())
            .show(ui, kit::inset_right(header, 128.0, 32.0, 28.0))
            .clicked()
            && let Some(index) = movable
        {
            let id = self.sources[index].id.clone();
            self.dialog = Some(Dialog::Confirm(Confirm::Source(id)));
        }
        let mut swap = None;
        if kit::icon_button("arrow-up", "Move folder up")
            .enabled(movable.is_some_and(|index| index > first))
            .show(ui, kit::inset_right(header, 90.0, 32.0, 28.0))
            .clicked()
        {
            swap = movable.map(|index| (index, index - 1));
        }
        if kit::icon_button("arrow-down", "Move folder down")
            .enabled(movable.is_some_and(|index| index + 1 < self.sources.len()))
            .show(ui, kit::inset_right(header, 52.0, 32.0, 28.0))
            .clicked()
        {
            swap = movable.map(|index| (index, index + 1));
        }
        if let Some((from, to)) = swap {
            let mut ids = self.sources[first..]
                .iter()
                .map(|source| source.id.clone())
                .collect::<Vec<_>>();
            ids.swap(from - first, to - first);
            self.change_sources(sources::reorder(&ids));
        }
        if kit::icon_button("refresh", "Rescan")
            .enabled(!self.scanning)
            .show(ui, kit::inset_right(header, 16.0, 30.0, 28.0))
            .clicked()
        {
            self.scan();
        }

        let columns = rect(pane.left(), pane.top() + 48.0, pane.width(), 30.0);
        kit::column(ui, kit::inset(columns, 18.0, 24.0, 30.0), "#", Align::Min);
        kit::column(
            ui,
            kit::inset(columns, 48.0, 340.0, 30.0),
            "DIRECTORY PATH",
            Align::Min,
        );
        kit::column(
            ui,
            kit::inset_right(columns, 104.0, 72.0, 30.0),
            "ADDONS",
            Align::Max,
        );
        kit::column(
            ui,
            kit::inset_right(columns, 20.0, 76.0, 30.0),
            "SIZE",
            Align::Max,
        );

        let list = Rect::from_min_max(
            pos2(pane.left(), pane.top() + 78.0),
            pos2(pane.right(), pane.bottom() - 140.0),
        );
        if self.sources.is_empty() && !self.scanning {
            empty(
                ui,
                list,
                "No addon folders yet",
                "Add the folder that contains your @mods.",
            );
        }
        let sources = self.sources.clone();
        kit::scroll(ui, list, "directories", |ui| {
            for (index, source) in sources.iter().enumerate() {
                self.directory_row(ui, index, source, selected == Some(index));
            }
        });
        self.directory_options(ui, pane, selected);

        let footer = Rect::from_min_max(
            pos2(pane.left() + 16.0, pane.bottom() - 36.0),
            pos2(pane.right() - 16.0, pane.bottom()),
        );
        kit::text(
            ui,
            footer,
            &format!(
                "{}  ·  {} Indexed  ·  {}",
                kit::count(self.sources.len(), "Search Directory"),
                kit::count(self.catalog.len(), "Addon"),
                kit::bytes(self.total_size(self.catalog.iter().map(|addon| &addon.id)))
            ),
            Font::Regular.id(11.0),
            kit::colors().muted,
            Align::Min,
        );
    }

    fn directory_row(&mut self, ui: &mut Ui, index: usize, source: &AddonSource, selected: bool) {
        let (row, response) = kit::row(ui, 56.0, Sense::click());
        response.widget_info(|| {
            eframe::egui::WidgetInfo::labeled(
                eframe::egui::WidgetType::Button,
                true,
                format!("Folder {}", source.name),
            )
        });
        kit::row_background(ui, row, selected, selected, response.hovered());
        kit::text(
            ui,
            kit::inset(row, 18.0, 24.0, 56.0),
            &format!("{:02}", index + 1),
            Font::Mono.id(10.5),
            if selected {
                kit::colors().accent
            } else {
                kit::colors().muted
            },
            Align::Min,
        );
        kit::icon(
            ui,
            rect(row.left() + 48.0, row.top() + 12.0, 15.0, 15.0),
            if selected { "folder-open" } else { "folder" },
            kit::colors().text,
        );
        let width = row.width() - 250.0;
        kit::text(
            ui,
            rect(row.left() + 70.0, row.top() + 9.0, width, 20.0),
            plain_path(&source.path),
            Font::Mono.id(11.5),
            if source.enabled {
                kit::colors().text
            } else {
                kit::colors().muted
            },
            Align::Min,
        );
        let kind = match (source.managed_by_repository, source.kind) {
            (true, _) => "REPOSITORY",
            (_, SourceKind::Workshop) => "STEAM",
            (_, SourceKind::Game) => "GAME ROOT",
            (_, SourceKind::Custom) => "LOCAL",
        };
        let (state, color) = match source.status {
            SourceStatus::Ready if source.part_of.is_some() => {
                ("  ·  SHOWN IN ITS PARENT FOLDER", kit::colors().muted)
            }
            SourceStatus::Ready => ("", kit::colors().muted),
            SourceStatus::Disabled => ("  ·  DISABLED", kit::colors().muted),
            SourceStatus::Missing => ("  ·  FOLDER MISSING", kit::colors().danger),
            SourceStatus::Unreadable => ("  ·  NOT READABLE", kit::colors().danger),
        };
        kit::text(
            ui,
            rect(row.left() + 70.0, row.top() + 30.0, width, 16.0),
            &format!("Search priority #{}  ·  {kind}{state}", index + 1),
            Font::Regular.id(10.0),
            color,
            Align::Min,
        );
        kit::text(
            ui,
            kit::inset_right(row, 104.0, 72.0, 56.0),
            &kit::count(source.addon_count, "mod"),
            Font::Medium.id(11.0),
            kit::colors().secondary,
            Align::Max,
        );
        let size = self.total_size(
            self.catalog
                .iter()
                .filter(|addon| addon.source_id == source.id)
                .map(|addon| &addon.id),
        );
        kit::text(
            ui,
            kit::inset_right(row, 20.0, 76.0, 56.0),
            &if size == 0 {
                "—".into()
            } else {
                kit::bytes(size)
            },
            Font::Mono.id(11.0),
            kit::colors().secondary,
            Align::Max,
        );
        if response.clicked() || response.secondary_clicked() {
            self.addon_options.source = Some(source.id.clone());
        }
        response.context_menu(|ui| {
            if ui.button("Open folder").clicked() {
                self.open_path(Path::new(&source.path));
            }
        });
    }

    fn directory_options(&mut self, ui: &mut Ui, pane: Rect, selected: Option<usize>) {
        let (left, top) = (pane.left() + 20.0, pane.bottom() - 128.0);
        kit::subheading(ui, rect(left, top, 300.0, 16.0), "SCANNING OPTIONS");
        let source = selected.map(|index| self.sources[index].clone());
        let editable = source
            .as_ref()
            .is_some_and(|source| !source.managed_by_repository);
        let enabled = source.as_ref().is_some_and(|source| source.enabled);
        if kit::checkbox(
            ui,
            rect(left, top + 28.0, 14.0, 14.0),
            "source-enabled",
            "Scan the selected folder",
            enabled,
            editable,
        ) && let Some(source) = &source
        {
            self.change_sources(sources::set_enabled(&source.id, !enabled));
        }
        let hint = match &source {
            None => "Select a folder to turn scanning on or off",
            Some(source) if source.managed_by_repository => {
                "Always scanned: this folder belongs to a repository"
            }
            Some(_) => "Scan the selected folder for addons",
        };
        kit::text(
            ui,
            rect(left + 22.0, top + 25.0, 360.0, 20.0),
            hint,
            Font::Medium.id(12.0),
            if editable {
                kit::colors().text
            } else {
                kit::colors().secondary
            },
            Align::Min,
        );
        let has_workshop = self
            .sources
            .iter()
            .any(|source| source.kind == SourceKind::Workshop);
        if !has_workshop
            && kit::button("Add Steam Workshop folder")
                .size(11.5)
                .show(ui, rect(left, top + 54.0, 190.0, 28.0))
                .clicked()
        {
            self.change_sources(sources::add_workshop());
        }
    }

    fn priorities_pane(&mut self, ui: &mut Ui, pane: Rect) {
        kit::fill(ui, pane, kit::colors().surface);
        let header = rect(pane.left(), pane.top(), pane.width(), 48.0);
        kit::heading(
            ui,
            kit::inset(header, 20.0, 260.0, 48.0),
            "ADDON PRIORITIES",
        );
        let selected = self
            .modline
            .iter()
            .position(|id| Some(id) == self.addon_options.addon.as_ref());
        if kit::button("Reset")
            .size(11.5)
            .enabled(!self.selection.load_order.is_empty())
            .show(ui, kit::inset_right(header, 146.0, 74.0, 28.0))
            .on_hover_text("Go back to the order of the addon groups")
            .clicked()
        {
            let mut selection = self.selection.clone();
            selection.load_order.clear();
            self.save_selection(selection);
        }
        let mut target = None;
        let above = selected.is_some_and(|index| index > 0);
        if kit::icon_button("arrow-top", "Load first")
            .enabled(above)
            .show(ui, kit::inset_right(header, 104.0, 34.0, 28.0))
            .clicked()
        {
            target = Some(0);
        }
        if kit::icon_button("arrow-up", "Load earlier")
            .enabled(above)
            .show(ui, kit::inset_right(header, 64.0, 34.0, 28.0))
            .clicked()
        {
            target = selected.map(|index| index - 1);
        }
        if kit::icon_button("arrow-down", "Load later")
            .enabled(selected.is_some_and(|index| index + 1 < self.modline.len()))
            .show(ui, kit::inset_right(header, 24.0, 34.0, 28.0))
            .clicked()
        {
            target = selected.map(|index| index + 1);
        }
        if let Some((from, to)) = selected.zip(target) {
            self.prioritize(from, to);
        }

        let columns = rect(pane.left(), pane.top() + 48.0, pane.width(), 30.0);
        kit::column(
            ui,
            kit::inset(columns, 18.0, 80.0, 30.0),
            "LOAD ORDER",
            Align::Min,
        );
        kit::column(
            ui,
            kit::inset(columns, 104.0, 160.0, 30.0),
            "ADDON",
            Align::Min,
        );
        kit::column(
            ui,
            kit::inset_right(columns, 126.0, 150.0, 30.0),
            "SOURCE",
            Align::Center,
        );
        kit::column(
            ui,
            kit::inset_right(columns, 20.0, 80.0, 30.0),
            "SIZE",
            Align::Max,
        );
        let list = Rect::from_min_max(
            pos2(pane.left(), pane.top() + 78.0),
            pos2(pane.right(), pane.bottom() - 36.0),
        );
        if self.modline.is_empty() {
            empty(
                ui,
                list,
                "No active addons",
                "Activate an addon group on the Addons tab.",
            );
        }
        let mut dropped = None;
        kit::scroll(ui, list, "priorities", |ui| {
            let top = ui.cursor().top();
            for (index, id) in self.modline.iter().enumerate() {
                let active = selected == Some(index);
                let (row, response) = kit::row(ui, PRIORITY, Sense::click_and_drag());
                if response.clicked() || response.drag_started() {
                    self.addon_options.addon = Some(id.clone());
                }
                let label = self.addon_label(id);
                drag_row(ui, &response, &label, DraggedPriority(id.clone()));
                if !ui.is_rect_visible(row) {
                    continue;
                }
                response.widget_info(|| {
                    eframe::egui::WidgetInfo::labeled(
                        eframe::egui::WidgetType::Button,
                        true,
                        format!("Priority {} {label}", index + 1),
                    )
                });
                kit::row_background(ui, row, active, active, response.hovered());
                let tone = |normal: Color32| if active { kit::colors().accent } else { normal };
                kit::text(
                    ui,
                    kit::inset(row, 28.0, 34.0, 46.0),
                    &format!("{:02}", index + 1),
                    Font::Mono.id(10.5),
                    tone(kit::colors().secondary),
                    Align::Min,
                );
                kit::dot(
                    ui,
                    pos2(row.left() + 71.0, row.center().y),
                    6.0,
                    tone(kit::colors().text),
                );
                let missing = self.is_missing(id);
                kit::text(
                    ui,
                    Rect::from_min_max(
                        pos2(row.left() + 84.0, row.top()),
                        pos2(row.right() - 290.0, row.bottom()),
                    ),
                    &label,
                    if active { Font::Semi } else { Font::Medium }.id(12.5),
                    if missing {
                        kit::colors().danger
                    } else {
                        kit::colors().text
                    },
                    Align::Min,
                );
                let source = if missing {
                    "Missing".into()
                } else if id.starts_with("dlc:") {
                    "DLC".into()
                } else {
                    self.addon(id)
                        .map(|addon| self.source_name(&addon.source_id))
                        .unwrap_or_default()
                };
                kit::pill(
                    ui,
                    kit::inset_right(row, 126.0, 150.0, 20.0),
                    &source,
                    if missing {
                        kit::colors().danger
                    } else {
                        kit::colors().muted
                    },
                );
                kit::text(
                    ui,
                    kit::inset_right(row, 20.0, 80.0, 46.0),
                    &self.size_label(id),
                    Font::Mono.id(11.0),
                    kit::colors().secondary,
                    Align::Max,
                );
            }
            dropped = self.priority_drop(ui, list, top);
        });
        if let Some((from, to)) = dropped {
            self.prioritize(from, to);
        }
        let footer = Rect::from_min_max(
            pos2(pane.left() + 16.0, pane.bottom() - 36.0),
            pos2(pane.right() - 16.0, pane.bottom()),
        );
        kit::text(
            ui,
            footer,
            "Drag to reorder. Addons at the top come first in -mod=",
            Font::Regular.id(11.0),
            kit::colors().muted,
            Align::Min,
        );
        kit::text(
            ui,
            footer,
            &format!("{} in modline", self.modline.len()),
            Font::Medium.id(11.0),
            kit::colors().accent,
            Align::Max,
        );
    }

    fn prioritize(&mut self, from: usize, to: usize) {
        let mut selection = self.selection.clone();
        selection.prioritize(&self.groups, from, to);
        self.save_selection(selection);
    }

    /// Shows where a dragged addon would land in the load order, whose first row
    /// is at `top`, and returns the move once it is dropped.
    fn priority_drop(&self, ui: &Ui, list: Rect, top: f32) -> Option<(usize, usize)> {
        let dragged = DragAndDrop::payload::<DraggedPriority>(ui.ctx())?;
        let pointer = ui.ctx().pointer_interact_pos()?;
        if !list.contains(pointer) {
            return None;
        }
        // Near an edge, go on to the rows beyond it.
        let edge = PRIORITY / 2.0;
        let beyond =
            (list.top() + edge - pointer.y).max(0.0) - (pointer.y - list.bottom() + edge).max(0.0);
        if beyond != 0.0 {
            let step = beyond * 20.0 * ui.input(|input| input.stable_dt.min(0.1));
            ui.scroll_with_delta(vec2(0.0, step));
            ui.ctx().request_repaint();
        }
        let from = self.modline.iter().position(|id| *id == dragged.0)?;
        // The gap between two rows that is closest to the pointer.
        let gap = ((pointer.y - top) / PRIORITY).round().max(0.0) as usize;
        let gap = gap.min(self.modline.len());
        let to = if gap > from { gap - 1 } else { gap };
        if to == from {
            return None;
        }
        let line = rect(
            list.left(),
            (top + gap as f32 * PRIORITY - 1.0).max(list.top()),
            list.width(),
            2.0,
        );
        kit::fill(ui, line, kit::colors().accent);
        ui.input(|input| input.pointer.any_released())
            .then_some((from, to))
    }
}
