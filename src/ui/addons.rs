use std::{
    collections::{BTreeMap, HashSet},
    path::Path,
};

use eframe::egui::{self, Align, Rect, Sense, Ui, pos2};

use super::{
    App, addon_name,
    dialogs::{Confirm, Dialog, GroupForm},
    kit::{self, Font, rect},
};
use crate::{
    addon_groups::AddonGroup,
    dlc::DlcStatus,
    sources::{DiscoveredAddon, SourceStatus},
};

#[derive(Default)]
pub(super) struct State {
    /// Sources by ID, and folders in them by `folder_key`.
    pub open_sources: HashSet<String>,
    pub open_groups: HashSet<String>,
    list: bool,
    dlc: bool,
    pub selected: Option<String>,
    sort: Sort,
    descending: bool,
    /// Addon to scroll to, set when search jumps to it.
    reveal: bool,
}

impl State {
    pub fn reveal(&mut self, id: String) {
        self.selected = Some(id);
        self.dlc = false;
        self.reveal = true;
    }
}

#[derive(Clone, Copy, Default, PartialEq)]
enum Sort {
    #[default]
    Name,
    Source,
    Size,
}

/// Dragged from the addon list onto a group: one addon, or a folder of them.
struct DraggedAddons(Vec<String>);

enum GroupAction {
    Toggle(String, bool),
    Expand(String),
    ToggleAddon(String, String, bool),
    RemoveAddon(String, String),
    Rename(String),
    Delete(String),
    Add(String, Vec<String>),
}

/// Both screen-filling panes: same width, 16px apart.
pub(super) fn panes(area: Rect) -> (Rect, Rect) {
    let width = (area.width() - 16.0) / 2.0;
    (
        rect(area.left(), area.top(), width, area.height()),
        rect(area.right() - width, area.top(), width, area.height()),
    )
}

impl App {
    pub(super) fn addons_screen(&mut self, ui: &mut Ui, body: Rect) {
        self.addons_toolbar(ui, body);
        let (left, right) = panes(Rect::from_min_max(
            pos2(body.left(), body.top() + 52.0),
            body.max,
        ));
        self.available_pane(ui, left);
        self.groups_pane(ui, right);
    }

    fn addons_toolbar(&mut self, ui: &mut Ui, body: Rect) {
        let top = body.top();
        kit::fill(ui, rect(20.0, top, 146.0, 36.0), kit::colors().surface);
        if kit::tab(
            ui,
            rect(20.0, top, 76.0, 36.0),
            "Tree",
            Some("tree-view"),
            !self.addons.list,
        ) {
            self.addons.list = false;
        }
        if kit::tab(
            ui,
            rect(97.0, top, 69.0, 36.0),
            "List",
            Some("list-view"),
            self.addons.list,
        ) {
            self.addons.list = true;
        }
        if kit::button("Refresh")
            .icon("refresh")
            .enabled(!self.scanning)
            .show(ui, rect(176.0, top, 96.0, 36.0))
            .clicked()
        {
            self.scan();
        }
        let shift = body.right() - 1260.0;
        kit::caption(
            ui,
            rect(292.0, top, 420.0 + shift, 36.0),
            &format!(
                "{}  ·  {}  ·  {} selected",
                kit::count(self.sources.len(), "source"),
                kit::count(self.catalog.len(), "addon"),
                self.modline.len()
            ),
            Align::Min,
        );

        let all_active = !self.groups.is_empty()
            && self.groups.iter().all(|group| {
                self.selection.is_active(group)
                    && self.selection.enabled_count(group) == group.addon_ids.len()
            });
        let label = if all_active {
            "Select None"
        } else {
            "Select All"
        };
        if kit::button(label)
            .show(ui, rect(730.0 + shift, top, 96.0, 36.0))
            .on_hover_text("Tick or untick every addon group")
            .clicked()
        {
            let mut selection = self.selection.clone();
            for group in &self.groups {
                selection.set_active(&group.id, !all_active);
            }
            self.save_selection(selection);
        }
        let sources = self.sources.iter().map(|source| source.id.clone());
        let folders = sources
            .chain(self.catalog.iter().flat_map(folder_keys))
            .collect::<HashSet<_>>();
        let expanded = self.addons.open_groups.len() >= self.groups.len()
            && folders
                .iter()
                .all(|key| self.addons.open_sources.contains(key));
        let label = if expanded {
            "Collapse All"
        } else {
            "Expand All"
        };
        if kit::button(label)
            .show(ui, rect(834.0 + shift, top, 102.0, 36.0))
            .clicked()
        {
            self.addons.open_groups.clear();
            self.addons.open_sources.clear();
            if !expanded {
                self.addons
                    .open_groups
                    .extend(self.groups.iter().map(|group| group.id.clone()));
                self.addons.open_sources = folders;
            }
        }
        if kit::button("Modsets")
            .icon("modsets-check")
            .show(ui, rect(944.0 + shift, top, 98.0, 36.0))
            .clicked()
        {
            self.open_modsets();
        }
        if kit::button("Import HTML")
            .enabled(!self.scanning)
            .show(ui, rect(1050.0 + shift, top, 101.0, 36.0))
            .on_hover_text(
                "Add a group from an Arma 3 Launcher preset. You can also drop the file here.",
            )
            .clicked()
        {
            self.open_preset();
        }
        if kit::button("Export HTML")
            .enabled(!self.scanning && !self.modline.is_empty())
            .show(ui, rect(1159.0 + shift, top, 101.0, 36.0))
            .on_hover_text("Save the selected addons as an Arma 3 Launcher preset")
            .clicked()
        {
            self.save_preset();
        }
    }

    fn available_pane(&mut self, ui: &mut Ui, pane: Rect) {
        kit::fill(ui, pane, kit::colors().surface);
        let top = pane.top() + 8.0;
        if kit::tab(
            ui,
            rect(pane.left() + 16.0, top, 152.0, 28.0),
            "Available Addons",
            None,
            !self.addons.dlc,
        ) {
            self.addons.dlc = false;
        }
        if kit::tab(
            ui,
            rect(pane.left() + 169.0, top, 71.0, 28.0),
            "DLC",
            None,
            self.addons.dlc,
        ) {
            self.addons.dlc = true;
        }
        let header = rect(pane.right() - 212.0, pane.top(), 196.0, 44.0);
        let list = Rect::from_min_max(
            pos2(pane.left(), pane.top() + 44.0),
            pos2(pane.right(), pane.bottom() - 36.0),
        );
        let (left, right) = if self.addons.dlc {
            let active = self
                .modline
                .iter()
                .filter(|id| id.starts_with("dlc:"))
                .count();
            kit::caption(
                ui,
                header,
                &format!("{} DLC  ·  {active} enabled", self.dlc.dlcs.len()),
                Align::Max,
            );
            self.dlc_list(ui, list);
            (
                "Enabled DLC is added to -mod=".to_owned(),
                format!("{active} DLC Active"),
            )
        } else if self.addons.list {
            kit::caption(
                ui,
                header,
                &format!("Flat list  ·  {} shown", self.catalog.len()),
                Align::Max,
            );
            self.flat_list(ui, list);
            (
                "Click a column header to sort".to_owned(),
                format!("{} Total Addons", self.catalog.len()),
            )
        } else {
            kit::caption(
                ui,
                header,
                &format!(
                    "{}  ·  {}",
                    kit::count(
                        self.sources
                            .iter()
                            .filter(|source| source.part_of.is_none())
                            .count(),
                        "folder"
                    ),
                    kit::count(self.catalog.len(), "addon")
                ),
                Align::Max,
            );
            self.source_tree(ui, list);
            let path = self
                .addons
                .selected
                .as_deref()
                .and_then(|id| self.addon(id))
                .map(|addon| plain_path(&addon.path).to_owned())
                .unwrap_or_default();
            (path, "Drag to Addon Groups  →".to_owned())
        };
        let footer = Rect::from_min_max(
            pos2(pane.left() + 16.0, pane.bottom() - 36.0),
            pos2(pane.right() - 16.0, pane.bottom()),
        );
        let font = if self.addons.dlc || self.addons.list {
            Font::Regular.id(11.0)
        } else {
            Font::Mono.id(10.5)
        };
        kit::text(
            ui,
            Rect::from_min_max(footer.min, pos2(footer.right() - 180.0, footer.bottom())),
            &left,
            font,
            kit::colors().muted,
            Align::Min,
        );
        kit::text(
            ui,
            footer,
            &right,
            Font::Medium.id(11.0),
            kit::colors().secondary,
            Align::Max,
        );
    }

    fn source_tree(&mut self, ui: &mut Ui, area: Rect) {
        if self.sources.is_empty() && !self.scanning {
            empty(
                ui,
                area,
                "No addon folders yet",
                "Add one in Addon Options, or add a repository.",
            );
            return;
        }
        let sources = self.sources.clone();
        kit::scroll(ui, area, "source-tree", |ui| {
            for source in sources.iter().filter(|source| source.part_of.is_none()) {
                let open = self.addons.open_sources.contains(&source.id);
                let (row, response) = kit::row(ui, 39.0, Sense::click());
                kit::row_background(ui, row, false, false, response.hovered());
                folder_glyphs(ui, row, 14.0, 34.0, open);
                let font = if open { Font::Semi } else { Font::Medium };
                kit::text(
                    ui,
                    Rect::from_min_max(
                        pos2(row.left() + 58.0, row.top()),
                        pos2(row.right() - 172.0, row.bottom()),
                    ),
                    &source.name,
                    font.id(12.5),
                    kit::colors().text,
                    Align::Min,
                );
                let note = match source.status {
                    SourceStatus::Ready => kit::count(source.addon_count, "addon"),
                    SourceStatus::Disabled => "Disabled".into(),
                    SourceStatus::Missing => "Folder missing".into(),
                    SourceStatus::Unreadable => "Not readable".into(),
                };
                kit::text(
                    ui,
                    kit::inset_right(row, 18.0, 154.0, 39.0),
                    &note,
                    Font::Regular.id(11.0),
                    kit::colors().muted,
                    Align::Max,
                );
                if response.clicked() {
                    toggle(&mut self.addons.open_sources, &source.id);
                }
                response.context_menu(|ui| {
                    if ui.button("Open folder").clicked() {
                        self.open_path(Path::new(&source.path));
                    }
                });
                if open {
                    let addons = self
                        .catalog
                        .iter()
                        .filter(|addon| addon.source_id == source.id)
                        .cloned()
                        .collect::<Vec<_>>();
                    self.tree_folder(ui, &source.id, "", 0, &addons);
                }
            }
        });
    }

    /// What is in the folder `path` of a source: addons and folders together by
    /// name, as in Arma3Sync. `addons` are all those in it at any depth.
    fn tree_folder(
        &mut self,
        ui: &mut Ui,
        source: &str,
        path: &str,
        depth: usize,
        addons: &[DiscoveredAddon],
    ) {
        let mut entries = BTreeMap::<(String, bool), (String, Vec<DiscoveredAddon>)>::new();
        for addon in addons {
            let below = Path::new(&addon.subfolder).components().nth(depth);
            let name = below.map_or_else(
                || addon.folder.clone(),
                |part| part.as_os_str().to_string_lossy().into_owned(),
            );
            entries
                .entry((name.to_lowercase(), below.is_some()))
                .or_insert_with(|| (name, Vec::new()))
                .1
                .push(addon.clone());
        }
        for ((_, is_folder), (name, addons)) in entries {
            if !is_folder {
                for addon in &addons {
                    self.tree_addon(ui, addon, depth);
                }
                continue;
            }
            let path = Path::new(path).join(&name).to_string_lossy().into_owned();
            let key = folder_key(source, &path);
            let open = self.addons.open_sources.contains(&key);
            self.folder_row(ui, &key, &name, depth, open, &addons);
            if open {
                self.tree_folder(ui, source, &path, depth + 1, &addons);
            }
        }
    }

    fn folder_row(
        &mut self,
        ui: &mut Ui,
        key: &str,
        name: &str,
        depth: usize,
        open: bool,
        addons: &[DiscoveredAddon],
    ) {
        let (row, response) = kit::row(ui, 37.0, Sense::click_and_drag());
        kit::row_background(ui, row, false, false, response.hovered());
        let indent = INDENT * (depth + 1) as f32;
        folder_glyphs(ui, row, 14.0 + indent, 34.0 + indent, open);
        let font = if open { Font::Semi } else { Font::Medium };
        let label = Rect::from_min_max(
            pos2(row.left() + 58.0 + indent, row.top()),
            pos2(row.right() - 172.0, row.bottom()),
        );
        let (text, muted) = (kit::colors().text, kit::colors().muted);
        kit::text(ui, label, name, font.id(12.0), text, Align::Min);
        kit::text(
            ui,
            kit::inset_right(row, 18.0, 154.0, 37.0),
            &kit::count(addons.len(), "addon"),
            Font::Regular.id(11.0),
            muted,
            Align::Max,
        );
        response.widget_info(|| {
            egui::WidgetInfo::selected(egui::WidgetType::CollapsingHeader, true, open, name)
        });
        let ids = addons.iter().map(|addon| addon.id.clone());
        let ids = ids.collect::<Vec<_>>();
        drag_row(ui, &response, name, DraggedAddons(ids.clone()));
        if response.clicked() {
            toggle(&mut self.addons.open_sources, key);
        }
        response.context_menu(|ui| self.add_menu(ui, &ids));
    }

    /// Lists the groups that lack some of `addons`.
    fn add_menu(&mut self, ui: &mut Ui, addons: &[String]) {
        ui.menu_button("Add to group", |ui| {
            if self.groups.is_empty() {
                ui.weak("No groups yet");
            }
            for group in self.groups.clone() {
                let present = addons.iter().all(|id| group.addon_ids.contains(id));
                if ui
                    .add_enabled(!present, egui::Button::new(&group.name))
                    .clicked()
                {
                    self.add_to_group(&group.id, addons);
                }
            }
        });
    }

    fn tree_addon(&mut self, ui: &mut Ui, addon: &DiscoveredAddon, depth: usize) {
        let indent = INDENT * depth as f32;
        let (row, response) = kit::row(ui, 37.0, Sense::click_and_drag());
        if ui.is_rect_visible(row) {
            let selected = self.addons.selected.as_ref() == Some(&addon.id);
            kit::row_background(ui, row, selected, false, response.hovered());
            let (status, color) = self.addon_status(addon);
            let dot = if color == kit::colors().muted {
                kit::colors().text
            } else {
                color
            };
            kit::dot(
                ui,
                pos2(row.left() + 63.0 + indent, row.center().y),
                6.0,
                dot,
            );
            kit::text(
                ui,
                Rect::from_min_max(
                    pos2(row.left() + 74.0 + indent, row.top()),
                    pos2(row.right() - 260.0, row.bottom()),
                ),
                addon_name(addon),
                Font::Medium.id(12.0),
                kit::colors().text,
                Align::Min,
            );
            let version = self
                .measures
                .get(&addon.id)
                .and_then(|measure| measure.version.as_ref());
            let size = self.size_label(&addon.id);
            kit::text(
                ui,
                kit::inset_right(row, 96.0, 160.0, 37.0),
                &version.map_or_else(|| size.clone(), |version| format!("v{version}  ·  {size}")),
                Font::Regular.id(11.0),
                kit::colors().muted,
                Align::Max,
            );
            kit::pill(ui, kit::inset_right(row, 18.0, 66.0, 19.0), status, color);
        }
        self.addon_interaction(ui, addon, response);
    }

    /// Selection, dragging and the context menu, shared by tree and list.
    fn addon_interaction(&mut self, ui: &Ui, addon: &DiscoveredAddon, response: egui::Response) {
        if self.addons.reveal && self.addons.selected.as_ref() == Some(&addon.id) {
            response.scroll_to_me(Some(Align::Center));
            self.addons.reveal = false;
        }
        response.widget_info(|| {
            egui::WidgetInfo::labeled(egui::WidgetType::Button, true, addon_name(addon))
        });
        let ids = std::slice::from_ref(&addon.id);
        drag_row(
            ui,
            &response,
            addon_name(addon),
            DraggedAddons(ids.to_vec()),
        );
        if response.clicked() || response.secondary_clicked() {
            self.addons.selected = Some(addon.id.clone());
        }
        response.context_menu(|ui| {
            self.add_menu(ui, ids);
            if ui.button("Open folder").clicked() {
                self.open_path(Path::new(&addon.path));
            }
        });
    }

    fn flat_list(&mut self, ui: &mut Ui, area: Rect) {
        let header = rect(area.left(), area.top(), area.width(), 30.0);
        let columns = |row: Rect| {
            // Source, version, size and status keep their width; names stretch.
            let source = row.right() - 392.0;
            (
                rect(
                    row.left() + 16.0,
                    row.top(),
                    source - row.left() - 32.0,
                    row.height(),
                ),
                rect(source, row.top(), 110.0, row.height()),
                rect(row.right() - 272.0, row.top(), 80.0, row.height()),
                rect(row.right() - 184.0, row.top(), 78.0, row.height()),
                rect(row.right() - 88.0, row.top(), 70.0, row.height()),
            )
        };
        let (name, source, version, size, status) = columns(header);
        for (area, label, align, sort) in [
            (name, "ADDON", Align::Min, Some(Sort::Name)),
            (source, "SOURCE", Align::Min, Some(Sort::Source)),
            (version, "VERSION", Align::Max, None),
            (size, "SIZE", Align::Max, Some(Sort::Size)),
            (status, "STATUS", Align::Max, None),
        ] {
            let active = sort == Some(self.addons.sort);
            let arrow = match (active, self.addons.descending) {
                (true, false) => " ↑",
                (true, true) => " ↓",
                _ => "",
            };
            kit::column(ui, area, &format!("{label}{arrow}"), align);
            if let Some(sort) = sort {
                let response = ui.interact(area, ui.id().with(("sort", label)), Sense::click());
                response.widget_info(|| {
                    egui::WidgetInfo::labeled(
                        egui::WidgetType::Button,
                        true,
                        format!("Sort by {}", label.to_lowercase()),
                    )
                });
                if response.clicked() {
                    self.addons.descending = active && !self.addons.descending;
                    self.addons.sort = sort;
                }
            }
        }
        let mut addons = self.catalog.clone();
        match self.addons.sort {
            Sort::Name => addons.sort_by_cached_key(|addon| addon_name(addon).to_lowercase()),
            Sort::Source => addons.sort_by_cached_key(|addon| self.source_name(&addon.source_id)),
            Sort::Size => {
                addons.sort_by_key(|addon| self.measures.get(&addon.id).map_or(0, |item| item.size))
            }
        }
        if self.addons.descending {
            addons.reverse();
        }
        let list = Rect::from_min_max(pos2(area.left(), area.top() + 30.0), area.max);
        kit::scroll(ui, list, "addon-list", |ui| {
            for addon in &addons {
                let (row, response) = kit::row(ui, 40.0, Sense::click_and_drag());
                if ui.is_rect_visible(row) {
                    let selected = self.addons.selected.as_ref() == Some(&addon.id);
                    kit::row_background(ui, row, selected, false, response.hovered());
                    let (name, source, version, size, status) = columns(row);
                    let (label, color) = self.addon_status(addon);
                    let dot = if color == kit::colors().muted {
                        kit::colors().text
                    } else {
                        color
                    };
                    kit::dot(ui, pos2(name.left() + 3.0, row.center().y), 6.0, dot);
                    kit::text(
                        ui,
                        Rect::from_min_max(pos2(name.left() + 14.0, name.top()), name.max),
                        addon_name(addon),
                        Font::Medium.id(12.0),
                        kit::colors().text,
                        Align::Min,
                    );
                    kit::text(
                        ui,
                        source,
                        &self.source_name(&addon.source_id),
                        Font::Regular.id(11.0),
                        kit::colors().secondary,
                        Align::Min,
                    );
                    let measured = self.measures.get(&addon.id);
                    kit::text(
                        ui,
                        version,
                        measured
                            .and_then(|measure| measure.version.as_deref())
                            .unwrap_or("—"),
                        Font::Mono.id(10.5),
                        kit::colors().muted,
                        Align::Max,
                    );
                    kit::text(
                        ui,
                        size,
                        &self.size_label(&addon.id),
                        Font::Mono.id(10.5),
                        kit::colors().secondary,
                        Align::Max,
                    );
                    kit::pill(ui, status, label, color);
                }
                self.addon_interaction(ui, addon, response);
            }
        });
    }

    fn dlc_list(&mut self, ui: &mut Ui, area: Rect) {
        let columns = |row: Rect| {
            (
                rect(
                    row.left() + 44.0,
                    row.top(),
                    row.width() - 350.0,
                    row.height(),
                ),
                rect(row.right() - 302.0, row.top(), 100.0, row.height()),
                rect(row.right() - 192.0, row.top(), 80.0, row.height()),
                rect(row.right() - 98.0, row.top(), 82.0, row.height()),
            )
        };
        let header = rect(area.left(), area.top(), area.width(), 30.0);
        let (name, kind, size, status) = columns(header);
        kit::column(ui, name, "DLC NAME", Align::Min);
        kit::column(ui, kind, "TYPE", Align::Min);
        kit::column(ui, size, "SIZE", Align::Max);
        kit::column(ui, status, "STATUS", Align::Max);
        let list = Rect::from_min_max(pos2(area.left(), area.top() + 30.0), area.max);
        kit::scroll(ui, list, "dlc-list", |ui| {
            for dlc in self.dlc.dlcs.clone() {
                let id = format!("dlc:{}", dlc.handle);
                let on = self.modline.contains(&id);
                let installed = matches!(dlc.status, DlcStatus::Installed);
                let (row, _) = kit::row(ui, 44.0, Sense::hover());
                kit::row_background(ui, row, on, on, false);
                let (name, kind, size, status) = columns(row);
                if kit::checkbox(
                    ui,
                    kit::inset(row, 16.0, 14.0, 14.0),
                    &id,
                    &dlc.name,
                    on,
                    installed || on,
                ) {
                    let mut selection = self.selection.clone();
                    selection.set_dlc(&self.groups, &id, !on);
                    self.save_selection(selection);
                }
                kit::text(
                    ui,
                    name,
                    &dlc.name,
                    if on { Font::Semi } else { Font::Medium }.id(12.5),
                    if on {
                        kit::colors().text
                    } else {
                        kit::colors().secondary
                    },
                    Align::Min,
                );
                kit::text(
                    ui,
                    kind,
                    if dlc.creator_dlc {
                        "Creator DLC"
                    } else {
                        "Official DLC"
                    },
                    Font::Regular.id(11.0),
                    kit::colors().muted,
                    Align::Min,
                );
                kit::text(
                    ui,
                    size,
                    &self.size_label(&id),
                    Font::Mono.id(11.0),
                    kit::colors().secondary,
                    Align::Max,
                );
                let (label, color) = match dlc.status {
                    DlcStatus::Installed => ("Installed", kit::colors().muted),
                    DlcStatus::Disabled => ("Off in Steam", kit::colors().muted),
                    DlcStatus::FilesOnly => ("Files only", kit::colors().accent),
                    DlcStatus::Incomplete => ("Incomplete", kit::colors().accent),
                    DlcStatus::Unavailable => ("Not installed", kit::colors().muted),
                };
                kit::pill(ui, status, label, color);
            }
        });
    }

    fn groups_pane(&mut self, ui: &mut Ui, pane: Rect) {
        kit::fill(ui, pane, kit::colors().surface);
        kit::tab(
            ui,
            rect(pane.left() + 16.0, pane.top() + 8.0, 128.0, 28.0),
            "Addon Groups",
            None,
            true,
        );
        if kit::button("New Group")
            .icon("plus")
            .size(11.5)
            .show(
                ui,
                rect(pane.right() - 126.0, pane.top() + 8.0, 110.0, 28.0),
            )
            .clicked()
        {
            self.dialog = Some(Dialog::Group(GroupForm::default()));
        }
        let list = Rect::from_min_max(
            pos2(pane.left(), pane.top() + 44.0),
            pos2(pane.right(), pane.bottom() - 36.0),
        );
        let mut action = None;
        let groups = self.groups.clone();
        if groups.is_empty() {
            empty(
                ui,
                list,
                "No addon groups",
                "Choose New Group, or Modsets for those of your repositories.",
            );
        }
        kit::scroll(ui, list, "groups", |ui| {
            for group in &groups {
                self.group_row(ui, group, &mut action);
            }
        });
        if let Some(action) = action {
            self.group_action(action);
        }

        let footer = Rect::from_min_max(
            pos2(pane.left() + 16.0, pane.bottom() - 36.0),
            pos2(pane.right() - 16.0, pane.bottom()),
        );
        kit::dot(
            ui,
            pos2(footer.left() + 3.0, footer.center().y),
            6.0,
            kit::colors().accent,
        );
        kit::text(
            ui,
            Rect::from_min_max(pos2(footer.left() + 12.0, footer.top()), footer.max),
            &format!(
                "Active Load Order: {}  ·  Total Size: {}",
                kit::count(self.modline.len(), "Addon"),
                kit::bytes(self.total_size(&self.modline))
            ),
            Font::Medium.id(11.0),
            kit::colors().secondary,
            Align::Min,
        );
        let conflicts = self.conflicts();
        kit::text(
            ui,
            footer,
            conflicts.as_deref().unwrap_or("No conflicts"),
            Font::Medium.id(11.0),
            if conflicts.is_some() {
                kit::colors().danger
            } else {
                kit::colors().text
            },
            Align::Max,
        );
    }

    fn group_row(&self, ui: &mut Ui, group: &AddonGroup, action: &mut Option<GroupAction>) {
        let open = self.addons.open_groups.contains(&group.id);
        let active = self.selection.is_active(group);
        let (ticked, total) = (self.selection.enabled_count(group), group.addon_ids.len());
        let partial = active && ticked < total;
        let (row, response) = kit::row(ui, 39.0, Sense::click());
        response.widget_info(|| {
            egui::WidgetInfo::labeled(egui::WidgetType::CollapsingHeader, true, &group.name)
        });
        let dropping = response.dnd_hover_payload::<DraggedAddons>().is_some();
        kit::row_background(ui, row, active || dropping, active, response.hovered());
        folder_glyphs(ui, row, 14.0, 57.0, open);
        let tick = kit::inset(row, 34.0, 15.0, 15.0);
        if kit::checkbox(
            ui,
            tick,
            &group.id,
            &format!("Activate {}", group.name),
            active,
            true,
        ) {
            *action = Some(GroupAction::Toggle(group.id.clone(), !active || partial));
        }
        if partial {
            kit::fill(ui, tick, kit::colors().accent);
            kit::fill(
                ui,
                tick.shrink2(egui::vec2(3.5, 6.5)),
                kit::colors().on_accent,
            );
        }
        kit::text(
            ui,
            Rect::from_min_max(
                pos2(row.left() + 81.0, row.top()),
                pos2(row.right() - 210.0, row.bottom()),
            ),
            &group.name,
            if active { Font::Semi } else { Font::Medium }.id(12.5),
            kit::colors().text,
            Align::Min,
        );
        let mut addons = kit::count(total, "addon");
        if partial {
            addons = format!("{ticked} of {addons}");
        }
        kit::text(
            ui,
            kit::inset_right(row, 18.0, 184.0, 39.0),
            &if active {
                format!("{addons}  ·  Active")
            } else {
                addons
            },
            if active { Font::Medium } else { Font::Regular }.id(11.0),
            if active {
                kit::colors().accent
            } else {
                kit::colors().muted
            },
            Align::Max,
        );
        if let Some(addon) = response.dnd_release_payload::<DraggedAddons>() {
            *action = Some(GroupAction::Add(group.id.clone(), addon.0.clone()));
        } else if response.clicked() {
            *action = Some(GroupAction::Expand(group.id.clone()));
        }
        response.context_menu(|ui| {
            if ui.button("Rename").clicked() {
                *action = Some(GroupAction::Rename(group.id.clone()));
            }
            if ui.button("Delete").clicked() {
                *action = Some(GroupAction::Delete(group.id.clone()));
            }
        });
        if !open {
            return;
        }
        for id in &group.addon_ids {
            let (row, response) = kit::row(ui, 37.0, Sense::click());
            if ui.is_rect_visible(row) {
                kit::row_background(ui, row, false, false, response.hovered());
                if active {
                    let bar = rect(row.left(), row.top(), 2.0, row.height());
                    ui.painter()
                        .rect_filled(bar, 0.0, kit::colors().accent.gamma_multiply(0.5));
                }
                let on = self.selection.is_enabled(&group.id, id);
                let label = self.addon_label(id);
                if kit::checkbox(
                    ui,
                    kit::inset(row, 58.0, 14.0, 14.0),
                    (&group.id, id),
                    &format!("{label} in {}", group.name),
                    on,
                    true,
                ) {
                    *action = Some(GroupAction::ToggleAddon(group.id.clone(), id.clone(), !on));
                }
                let missing = self.is_missing(id);
                kit::text(
                    ui,
                    Rect::from_min_max(
                        pos2(row.left() + 81.0, row.top()),
                        pos2(row.left() + 280.0, row.bottom()),
                    ),
                    &label,
                    Font::Medium.id(12.0),
                    if missing {
                        kit::colors().danger
                    } else if on {
                        kit::colors().text
                    } else {
                        kit::colors().secondary
                    },
                    Align::Min,
                );
                let note = if missing {
                    "Missing".into()
                } else if id.starts_with("dlc:") {
                    "DLC".into()
                } else {
                    self.addon(id)
                        .map(|addon| self.source_name(&addon.source_id))
                        .unwrap_or_default()
                };
                kit::text(
                    ui,
                    Rect::from_min_max(
                        pos2(row.left() + 286.0, row.top()),
                        pos2(row.right() - 100.0, row.bottom()),
                    ),
                    &note,
                    Font::Regular.id(11.0),
                    if missing {
                        kit::colors().danger
                    } else {
                        kit::colors().muted
                    },
                    Align::Min,
                );
                kit::text(
                    ui,
                    kit::inset_right(row, 18.0, 80.0, 37.0),
                    &self.size_label(id),
                    Font::Medium.id(11.0),
                    kit::colors().secondary,
                    Align::Max,
                );
            }
            response.context_menu(|ui| {
                if ui.button("Remove from group").clicked() {
                    *action = Some(GroupAction::RemoveAddon(group.id.clone(), id.clone()));
                }
            });
        }
    }

    fn group_action(&mut self, action: GroupAction) {
        match action {
            GroupAction::Toggle(group, active) => {
                let mut selection = self.selection.clone();
                selection.set_active(&group, active);
                self.save_selection(selection);
            }
            GroupAction::ToggleAddon(group, addon, enabled) => {
                let mut selection = self.selection.clone();
                if let Some(group) = self.groups.iter().find(|item| item.id == group) {
                    selection.set_enabled(group, &addon, enabled);
                }
                self.save_selection(selection);
            }
            GroupAction::Expand(group) => toggle(&mut self.addons.open_groups, &group),
            GroupAction::Add(group, addon) => self.add_to_group(&group, &addon),
            GroupAction::RemoveAddon(group, addon) => {
                let mut groups = self.groups.clone();
                if let Some(group) = groups.iter_mut().find(|item| item.id == group) {
                    group.addon_ids.retain(|id| *id != addon);
                }
                self.save_groups(groups);
            }
            GroupAction::Rename(id) => {
                if let Some(group) = self.groups.iter().find(|group| group.id == id) {
                    self.dialog = Some(Dialog::Group(GroupForm {
                        name: group.name.clone(),
                        rename: Some(id),
                        ..Default::default()
                    }));
                }
            }
            GroupAction::Delete(id) => self.dialog = Some(Dialog::Confirm(Confirm::Group(id))),
        }
    }

    fn add_to_group(&mut self, group: &str, addons: &[String]) {
        let mut groups = self.groups.clone();
        let Some(target) = groups.iter_mut().find(|item| item.id == group) else {
            return;
        };
        let mut new = addons.to_vec();
        new.retain(|id| !target.addon_ids.contains(id));
        if new.is_empty() {
            let what = match addons {
                [addon] => format!("{} is", self.addon_label(addon)),
                _ => "These addons are".into(),
            };
            let message = format!("{what} already in {}", target.name);
            self.report(Ok(message));
            return;
        }
        target.addon_ids.extend(new);
        self.addons.open_groups.insert(group.to_owned());
        self.save_groups(groups);
    }

    pub(super) fn source_name(&self, id: &str) -> String {
        self.sources
            .iter()
            .find(|source| source.id == id)
            .map(|source| source.name.clone())
            .unwrap_or_default()
    }
}

/// Extra space on the left for every folder an addon is in.
const INDENT: f32 = 18.0;

fn folder_key(source: &str, path: &str) -> String {
    format!("{source}|{path}")
}

/// Everything to open in the tree for `addon` to be visible.
pub(super) fn folder_keys(addon: &DiscoveredAddon) -> Vec<String> {
    Path::new(&addon.subfolder)
        .ancestors()
        .filter(|path| !path.as_os_str().is_empty())
        .map(|path| folder_key(&addon.source_id, &path.to_string_lossy()))
        .chain([addon.source_id.clone()])
        .collect()
}

/// Lets a row be dragged, with `name` at the pointer.
pub(super) fn drag_row<T: Send + Sync + 'static>(
    ui: &Ui,
    response: &egui::Response,
    name: &str,
    payload: T,
) {
    if !response.dragged() && !response.drag_started() {
        return;
    }
    response.dnd_set_drag_payload(payload);
    if let Some(pointer) = ui.ctx().pointer_interact_pos() {
        let layer = egui::LayerId::new(egui::Order::Tooltip, ui.id().with("dragged-addon"));
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
        ui.ctx().layer_painter(layer).text(
            pointer + egui::vec2(14.0, 10.0),
            egui::Align2::LEFT_TOP,
            name,
            Font::Semi.id(12.0),
            kit::colors().accent,
        );
    }
}

pub(super) fn toggle(set: &mut HashSet<String>, id: &str) {
    if !set.remove(id) {
        set.insert(id.to_owned());
    }
}

/// Windows canonical paths start with `\\?\`, which means nothing to a reader.
pub(super) fn plain_path(path: &str) -> &str {
    path.strip_prefix(r"\\?\").unwrap_or(path)
}

pub(super) fn empty(ui: &Ui, area: Rect, title: &str, hint: &str) {
    let middle = area.center().y;
    kit::text(
        ui,
        rect(area.left(), middle - 24.0, area.width(), 24.0),
        title,
        Font::Semi.id(13.0),
        kit::colors().secondary,
        Align::Center,
    );
    kit::text(
        ui,
        rect(area.left(), middle, area.width(), 20.0),
        hint,
        Font::Regular.id(11.5),
        kit::colors().muted,
        Align::Center,
    );
}

fn folder_glyphs(ui: &Ui, row: Rect, chevron: f32, folder: f32, open: bool) {
    let (arrow, glyph) = if open {
        ("chevron-down", "folder-open")
    } else {
        ("chevron-right", "folder")
    };
    kit::icon(
        ui,
        kit::inset(row, chevron, 15.0, 15.0),
        arrow,
        kit::colors().secondary,
    );
    kit::icon(
        ui,
        kit::inset(row, folder, 15.0, 15.0),
        glyph,
        kit::colors().text,
    );
}
