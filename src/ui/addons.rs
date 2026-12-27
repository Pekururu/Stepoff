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
    dlc::{DetectedDlc, DlcStatus},
    sources::{DiscoveredAddon, SourceStatus},
};

#[derive(Default)]
pub(super) struct State {
    /// Sources by ID, and folders in them by `folder_key`.
    pub open_sources: HashSet<String>,
    pub open_groups: HashSet<String>,
    list: bool,
    pub selected: Option<String>,
    sort: Sort,
    descending: bool,
    /// Addon to scroll to, set when search jumps to it.
    reveal: bool,
}

impl State {
    pub fn reveal(&mut self, id: String) {
        self.selected = Some(id);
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

/// Dragged onto a group: one addon, or a folder of them.
#[derive(Clone)]
struct DraggedAddons {
    ids: Vec<String>,
    /// The group they are dragged out of, if not from the addon list.
    from: Option<String>,
}

/// An addon group dragged to another place among the groups.
struct DraggedGroup(String);

/// A row of Available Addons: an addon on disk or a DLC.
struct Entry {
    id: String,
    name: String,
    source_id: String,
    path: Option<String>,
}

impl From<&DiscoveredAddon> for Entry {
    fn from(addon: &DiscoveredAddon) -> Self {
        Self {
            id: addon.id.clone(),
            name: addon_name(addon).to_owned(),
            source_id: addon.source_id.clone(),
            path: Some(addon.path.clone()),
        }
    }
}

impl From<&DetectedDlc> for Entry {
    fn from(dlc: &DetectedDlc) -> Self {
        Self {
            id: dlc.id(),
            name: dlc.name.clone(),
            source_id: DLC_FOLDER.into(),
            path: dlc.directory.clone(),
        }
    }
}

enum GroupAction {
    Toggle(String, bool),
    Expand(String),
    ToggleAddon(String, String, bool),
    RemoveAddon(String, String),
    Rename(String),
    Delete(String),
    /// Adds addons before the one at the index, or at the end.
    Add(String, DraggedAddons, Option<usize>),
    /// Moves the group at the first index to the second.
    Move(usize, usize),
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
            .chain([DLC_FOLDER.to_owned()])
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
        kit::tab(
            ui,
            rect(pane.left() + 16.0, top, 152.0, 28.0),
            "Available Addons",
            None,
            true,
        );
        let header = rect(pane.right() - 212.0, pane.top(), 196.0, 44.0);
        let list = Rect::from_min_max(
            pos2(pane.left(), pane.top() + 44.0),
            pos2(pane.right(), pane.bottom() - 36.0),
        );
        let (left, right) = if self.addons.list {
            kit::caption(
                ui,
                header,
                &format!(
                    "Flat list  ·  {} shown",
                    self.catalog.len() + self.dlc.dlcs.len()
                ),
                Align::Max,
            );
            self.flat_list(ui, list);
            (
                "Click a column header to sort".to_owned(),
                format!(
                    "{}  ·  {} DLC",
                    kit::count(self.catalog.len(), "addon"),
                    self.dlc.dlcs.len()
                ),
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
                .and_then(|id| match self.addon(id) {
                    Some(addon) => Some(&addon.path),
                    None => self.dlc(id)?.directory.as_ref(),
                })
                .map(|path| plain_path(path).to_owned())
                .unwrap_or_default();
            (path, "Drag to Addon Groups  →".to_owned())
        };
        let footer = Rect::from_min_max(
            pos2(pane.left() + 16.0, pane.bottom() - 36.0),
            pos2(pane.right() - 16.0, pane.bottom()),
        );
        let font = if self.addons.list {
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
        let dlc_open = self.addons.open_sources.contains(DLC_FOLDER);
        if self.sources.is_empty() && !self.scanning && !dlc_open {
            empty(
                ui,
                area,
                "No addon folders yet",
                "Add one in Addon Options, or add a repository.",
            );
        }
        let sources = self.sources.clone();
        kit::scroll(ui, area, "source-tree", |ui| {
            self.dlc_folder(ui, dlc_open);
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

    /// The DLC of the game, above the folders with mods.
    fn dlc_folder(&mut self, ui: &mut Ui, open: bool) {
        let entries = self.dlc.dlcs.iter().map(Entry::from).collect::<Vec<_>>();
        if entries.is_empty() {
            return;
        }
        let installed = entries
            .iter()
            .filter(|entry| !self.is_missing(&entry.id))
            .map(|entry| entry.id.clone())
            .collect::<Vec<_>>();
        let note = format!("{} installed", installed.len());
        self.folder_row(ui, DLC_FOLDER, "DLC", 0.0, open, &note, &installed);
        if open {
            for entry in &entries {
                self.tree_addon(ui, entry, 0);
            }
        }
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
                    self.tree_addon(ui, &addon.into(), depth);
                }
                continue;
            }
            let path = Path::new(path).join(&name).to_string_lossy().into_owned();
            let key = folder_key(source, &path);
            let open = self.addons.open_sources.contains(&key);
            let indent = INDENT * (depth + 1) as f32;
            let note = kit::count(addons.len(), "addon");
            let ids = addons.iter().map(|addon| addon.id.clone());
            let ids = ids.collect::<Vec<_>>();
            self.folder_row(ui, &key, &name, indent, open, &note, &ids);
            if open {
                self.tree_folder(ui, source, &path, depth + 1, &addons);
            }
        }
    }

    /// A folder that can be dragged with the addons `ids` in it.
    #[allow(clippy::too_many_arguments)]
    fn folder_row(
        &mut self,
        ui: &mut Ui,
        key: &str,
        name: &str,
        indent: f32,
        open: bool,
        note: &str,
        ids: &[String],
    ) {
        let (row, response) = kit::row(ui, 37.0, Sense::click_and_drag());
        kit::row_background(ui, row, false, false, response.hovered());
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
            note,
            Font::Regular.id(11.0),
            muted,
            Align::Max,
        );
        response.widget_info(|| {
            egui::WidgetInfo::selected(egui::WidgetType::CollapsingHeader, true, open, name)
        });
        if !ids.is_empty() {
            let ids = ids.to_vec();
            drag_row(ui, &response, name, DraggedAddons { ids, from: None });
        }
        if response.clicked() {
            toggle(&mut self.addons.open_sources, key);
        }
        if !ids.is_empty() {
            response.context_menu(|ui| self.add_menu(ui, ids));
        }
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
                    self.add_to_group(&group.id, addons, None);
                }
            }
        });
    }

    fn tree_addon(&mut self, ui: &mut Ui, addon: &Entry, depth: usize) {
        let indent = INDENT * depth as f32;
        let (row, response) = kit::row(ui, 37.0, Sense::click_and_drag());
        if ui.is_rect_visible(row) {
            let selected = self.addons.selected.as_ref() == Some(&addon.id);
            kit::row_background(ui, row, selected, false, response.hovered());
            let (status, color) = self.entry_status(addon);
            let text = self.entry_color(addon);
            let dot = if color == kit::colors().muted {
                text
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
                &addon.name,
                Font::Medium.id(12.0),
                text,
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
            kit::pill(ui, kit::inset_right(row, 14.0, 76.0, 19.0), status, color);
        }
        self.addon_interaction(ui, addon, response);
    }

    /// Selection, dragging and the context menu, shared by tree and list.
    fn addon_interaction(&mut self, ui: &Ui, addon: &Entry, response: egui::Response) {
        if self.addons.reveal && self.addons.selected.as_ref() == Some(&addon.id) {
            response.scroll_to_me(Some(Align::Center));
            self.addons.reveal = false;
        }
        response
            .widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &addon.name));
        let ids = std::slice::from_ref(&addon.id);
        // A DLC that is not installed would only stop the game from starting.
        let usable = !self.is_missing(&addon.id);
        if usable {
            let ids = ids.to_vec();
            drag_row(
                ui,
                &response,
                &addon.name,
                DraggedAddons { ids, from: None },
            );
        }
        if response.clicked() || response.secondary_clicked() {
            self.addons.selected = Some(addon.id.clone());
        }
        if !usable && addon.path.is_none() {
            response.on_hover_text("Install this DLC in Steam to use it");
            return;
        }
        response.context_menu(|ui| {
            if usable {
                self.add_menu(ui, ids);
            }
            if let Some(path) = &addon.path
                && ui.button("Open folder").clicked()
            {
                self.open_path(Path::new(path));
            }
        });
    }

    fn entry_status(&self, entry: &Entry) -> (&'static str, egui::Color32) {
        if let Some(addon) = self.addon(&entry.id) {
            return self.addon_status(addon);
        }
        let (muted, accent) = (kit::colors().muted, kit::colors().accent);
        match self.dlc(&entry.id).map(|dlc| dlc.status) {
            Some(DlcStatus::Installed) => ("Installed", muted),
            Some(DlcStatus::Disabled) => ("Off in Steam", muted),
            Some(DlcStatus::FilesOnly) => ("Files only", accent),
            Some(DlcStatus::Incomplete) => ("Incomplete", accent),
            Some(DlcStatus::Unavailable) | None => ("Not installed", muted),
        }
    }

    fn entry_color(&self, entry: &Entry) -> egui::Color32 {
        if self.is_missing(&entry.id) {
            kit::colors().muted
        } else {
            kit::colors().text
        }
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
                rect(row.right() - 92.0, row.top(), 76.0, row.height()),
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
        let dlcs = self.dlc.dlcs.iter().map(Entry::from);
        let mut addons = self
            .catalog
            .iter()
            .map(Entry::from)
            .chain(dlcs)
            .collect::<Vec<_>>();
        match self.addons.sort {
            Sort::Name => addons.sort_by_cached_key(|addon| addon.name.to_lowercase()),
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
                    let (label, color) = self.entry_status(addon);
                    let text = self.entry_color(addon);
                    let dot = if color == kit::colors().muted {
                        text
                    } else {
                        color
                    };
                    kit::dot(ui, pos2(name.left() + 3.0, row.center().y), 6.0, dot);
                    kit::text(
                        ui,
                        Rect::from_min_max(pos2(name.left() + 14.0, name.top()), name.max),
                        &addon.name,
                        Font::Medium.id(12.0),
                        text,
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
            // Where each group starts, and where the last one ends.
            let mut edges = vec![ui.cursor().top()];
            for group in &groups {
                self.group_row(ui, group, &mut action);
                edges.push(ui.cursor().top());
            }
            if egui::DragAndDrop::has_payload_of_type::<DraggedAddons>(ui.ctx()) {
                drag_scroll(ui, list);
            }
            if let Some((from, to)) = self.group_drop(ui, list, &edges) {
                action = Some(GroupAction::Move(from, to));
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

    /// Shows where a dragged group would land between the `edges` of the groups,
    /// and returns the move once it is dropped.
    fn group_drop(&self, ui: &Ui, list: Rect, edges: &[f32]) -> Option<(usize, usize)> {
        let dragged = egui::DragAndDrop::payload::<DraggedGroup>(ui.ctx())?;
        let pointer = drag_scroll(ui, list)?;
        let from = self.groups.iter().position(|item| item.id == dragged.0)?;
        let distance = |gap: usize| (edges[gap] - pointer.y).abs();
        let gap = (0..edges.len()).min_by(|a, b| distance(*a).total_cmp(&distance(*b)))?;
        let to = if gap > from { gap - 1 } else { gap };
        if to == from {
            return None;
        }
        let y = (edges[gap] - 2.0).max(list.top());
        kit::fill(
            ui,
            rect(list.left(), y, list.width(), 2.0),
            kit::colors().accent,
        );
        ui.input(|input| input.pointer.any_released())
            .then_some((from, to))
    }

    fn group_row(&self, ui: &mut Ui, group: &AddonGroup, action: &mut Option<GroupAction>) {
        let open = self.addons.open_groups.contains(&group.id);
        let active = self.selection.is_active(group);
        let (ticked, total) = (self.selection.enabled_count(group), group.addon_ids.len());
        let partial = active && ticked < total;
        let (row, response) = kit::row(ui, 39.0, Sense::click_and_drag());
        drag_row(ui, &response, &group.name, DraggedGroup(group.id.clone()));
        response.widget_info(|| {
            egui::WidgetInfo::labeled(egui::WidgetType::CollapsingHeader, true, &group.name)
        });
        let released = ui.input(|input| input.pointer.any_released());
        let dragged = response.dnd_hover_payload::<DraggedAddons>();
        kit::row_background(
            ui,
            row,
            active || dragged.is_some(),
            active,
            response.hovered(),
        );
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
        if let Some(addons) = dragged.filter(|_| released) {
            *action = Some(GroupAction::Add(group.id.clone(), (*addons).clone(), None));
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
        for (index, id) in group.addon_ids.iter().enumerate() {
            let (row, response) = kit::row(ui, 37.0, Sense::click_and_drag());
            drag_row(
                ui,
                &response,
                &self.addon_label(id),
                DraggedAddons {
                    ids: vec![id.clone()],
                    from: Some(group.id.clone()),
                },
            );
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
            // Above or below this addon, whichever is closer to the pointer.
            if let Some(addons) = response.dnd_hover_payload::<DraggedAddons>()
                && let Some(pointer) = ui.ctx().pointer_interact_pos()
            {
                let below = pointer.y > row.center().y;
                let y = if below { row.bottom() } else { row.top() };
                let left = row.left() + 58.0;
                kit::fill(
                    ui,
                    rect(left, y - 2.0, row.right() - left, 2.0),
                    kit::colors().accent,
                );
                if released {
                    let at = index + usize::from(below);
                    *action = Some(GroupAction::Add(
                        group.id.clone(),
                        (*addons).clone(),
                        Some(at),
                    ));
                }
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
            GroupAction::Add(group, addons, at) => match addons.from {
                Some(from) if from != group => self.move_to_group(&from, &group, &addons.ids, at),
                _ => self.add_to_group(&group, &addons.ids, at),
            },
            GroupAction::Move(from, to) => {
                let mut groups = self.groups.clone();
                let group = groups.remove(from);
                groups.insert(to, group);
                self.save_groups(groups);
            }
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

    /// Adds `addons` before the one at `at`, moving those already in the group.
    /// Without `at`, those not in the group yet go to its end.
    fn add_to_group(&mut self, group: &str, addons: &[String], at: Option<usize>) {
        let mut groups = self.groups.clone();
        let Some(target) = groups.iter_mut().find(|item| item.id == group) else {
            return;
        };
        if let Some(at) = at {
            place(&mut target.addon_ids, addons, at);
            self.save_groups(groups);
            return;
        }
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

    /// Moves addons to another group, before the one at `at` or to the end. They
    /// stay ticked or unticked, in every launcher profile.
    fn move_to_group(&mut self, from: &str, to: &str, addons: &[String], at: Option<usize>) {
        let mut groups = self.groups.clone();
        for group in &mut groups {
            if group.id == from {
                group.addon_ids.retain(|id| !addons.contains(id));
            } else if group.id == to {
                let at = at.unwrap_or(group.addon_ids.len());
                place(&mut group.addon_ids, addons, at);
            }
        }
        let mut profiles = self.current_profiles();
        for profile in &mut profiles.profiles {
            profile.selection.change_group(from, to, addons);
        }
        let mut selection = self.selection.clone();
        selection.change_group(from, to, addons);
        self.addons.open_groups.insert(to.to_owned());
        self.save_groups(groups);
        self.save_profiles(profiles);
        self.save_selection(selection);
    }

    pub(super) fn source_name(&self, id: &str) -> String {
        if id == DLC_FOLDER {
            return "DLC".into();
        }
        self.sources
            .iter()
            .find(|source| source.id == id)
            .map(|source| source.name.clone())
            .unwrap_or_default()
    }
}

/// Extra space on the left for every folder an addon is in.
const INDENT: f32 = 18.0;

/// Key of the DLC folder among the sources.
pub(super) const DLC_FOLDER: &str = "dlc";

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

/// Puts `addons` in `list` before the one at `at`, also those already in it.
fn place(list: &mut Vec<String>, addons: &[String], at: usize) {
    let mut rest = list.split_off(at);
    list.retain(|id| !addons.contains(id));
    rest.retain(|id| !addons.contains(id));
    list.extend(addons.iter().cloned().chain(rest));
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

/// The pointer while something is dragged over `list`. Near an edge, the list
/// goes on to the rows beyond it.
pub(super) fn drag_scroll(ui: &Ui, list: Rect) -> Option<egui::Pos2> {
    const EDGE: f32 = 23.0;
    let pointer = ui.ctx().pointer_interact_pos()?;
    if !list.contains(pointer) {
        return None;
    }
    let beyond =
        (list.top() + EDGE - pointer.y).max(0.0) - (pointer.y - list.bottom() + EDGE).max(0.0);
    if beyond != 0.0 {
        let step = beyond * 20.0 * ui.input(|input| input.stable_dt.min(0.1));
        ui.scroll_with_delta(egui::vec2(0.0, step));
        ui.ctx().request_repaint();
    }
    Some(pointer)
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
