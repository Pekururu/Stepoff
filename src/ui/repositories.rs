//! Repositories: arma3sync checks and downloads.

use std::{
    collections::{HashMap, HashSet, VecDeque},
    path::{Path, PathBuf},
    sync::Arc,
    time::Instant,
};

use eframe::egui::{self, Align, Color32, Rect, Sense, Ui, pos2};

use super::{
    App, addon_name,
    addons::empty,
    dialogs::{Confirm, Dialog, RepositoryForm},
    kit::{self, Font, rect},
    new_id,
};
use crate::{
    addon_groups::{AddonGroup, GroupSource},
    model::{
        CheckPhase, CheckProgress, PublishedModset, RepositorySnapshot, SyncPhase, SyncPlan,
        SyncProgress, SyncResult,
    },
    repository::{self, SyncControl, SyncCoordinator},
    repository_store::{self, SavedRepository},
    sources::{DiscoveredAddon, SourceKind},
};

pub(super) enum Event {
    /// Preview for the add dialog, with the URL and folder it was asked for.
    Previewed(String, String, Result<Box<RepositorySnapshot>, String>),
    Inspected(String, Result<Box<RepositorySnapshot>, String>),
    Checking(String, CheckProgress),
    Checked(String, Result<SyncPlan, String>),
    Syncing(String, SyncProgress),
    Synced(String, Result<SyncResult, String>),
}

#[derive(Default)]
struct Detail {
    snapshot: Option<RepositorySnapshot>,
    plan: Option<SyncPlan>,
    checked: Option<Instant>,
    error: Option<String>,
}

impl Detail {
    fn updates(&self) -> Option<&SyncPlan> {
        self.plan
            .as_ref()
            .filter(|plan| !plan.operations.is_empty())
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Task {
    Check { full: bool },
    Update,
}

enum Progress {
    Starting,
    Check(CheckProgress),
    Sync(SyncProgress),
}

struct Job {
    repository: String,
    task: Task,
    control: Arc<SyncControl>,
    paused: bool,
    progress: Progress,
}

#[derive(Clone, Copy, Default, PartialEq)]
enum Filter {
    #[default]
    All,
    Synced,
    Updates,
}

pub(super) struct State {
    pub saved: Vec<SavedRepository>,
    details: HashMap<String, Detail>,
    coordinator: SyncCoordinator,
    job: Option<Job>,
    queue: VecDeque<(String, Task)>,
    filter: Filter,
}

impl State {
    pub fn new(saved: Vec<SavedRepository>) -> Self {
        Self {
            saved,
            details: HashMap::new(),
            coordinator: SyncCoordinator::default(),
            job: None,
            queue: VecDeque::new(),
            filter: Filter::All,
        }
    }

    pub fn busy(&self) -> bool {
        self.job.is_some()
    }

    /// Modsets each connected repository publishes.
    pub fn modsets(&self) -> Vec<(SavedRepository, Option<Vec<PublishedModset>>)> {
        self.saved
            .iter()
            .map(|saved| {
                let modsets = self
                    .details
                    .get(&saved.id)
                    .and_then(|detail| detail.snapshot.as_ref())
                    .map(|snapshot| snapshot.published_modsets.clone());
                (saved.clone(), modsets)
            })
            .collect()
    }

    fn working_on(&self, id: &str) -> bool {
        self.job.as_ref().is_some_and(|job| job.repository == id)
    }

    fn update_count(&self) -> usize {
        self.details
            .values()
            .filter(|detail| detail.updates().is_some())
            .count()
    }

    fn pending_bytes(&self) -> u64 {
        self.details
            .values()
            .filter_map(Detail::updates)
            .map(|plan| plan.download_bytes)
            .sum()
    }
}

impl App {
    /// Pill text for an addon: its sync state if a repository manages it.
    pub(super) fn addon_status(&self, addon: &DiscoveredAddon) -> (&'static str, Color32) {
        if addon.source_kind == SourceKind::Workshop {
            return ("Workshop", kit::MUTED);
        }
        if !addon.is_repository {
            return ("Local", kit::MUTED);
        }
        let folder = Path::new(&addon.path);
        let plan = self
            .repositories
            .saved
            .iter()
            .find(|saved| {
                saved.destination == addon.path
                    || folder.parent() == Some(Path::new(&saved.destination))
            })
            .and_then(|saved| self.repositories.details.get(&saved.id))
            .and_then(|detail| detail.plan.as_ref());
        match plan {
            None => ("Not checked", kit::MUTED),
            Some(plan)
                if plan
                    .operations
                    .iter()
                    .any(|item| item.addon.eq_ignore_ascii_case(&addon.folder)) =>
            {
                ("Update", kit::ACCENT)
            }
            Some(plan)
                if plan
                    .resolved_addons
                    .iter()
                    .any(|name| name.eq_ignore_ascii_case(addon_name(addon))) =>
            {
                ("Synced", kit::MUTED)
            }
            Some(_) => ("Not in repo", kit::MUTED),
        }
    }

    pub(super) fn repository_summary(&self) -> String {
        let state = &self.repositories;
        let configured = format!("Repositories: {} configured", state.saved.len());
        match state.update_count() {
            0 => configured,
            updates => format!(
                "{configured}  ·  {} available ({})",
                kit::count(updates, "update"),
                kit::bytes(state.pending_bytes())
            ),
        }
    }

    pub(super) fn check_all(&mut self) {
        for saved in self.repositories.saved.clone() {
            self.enqueue(saved.id, Task::Check { full: false });
        }
    }

    fn enqueue(&mut self, id: String, task: Task) {
        let state = &mut self.repositories;
        let queued = state.queue.iter().any(|item| *item == (id.clone(), task));
        if !queued && !state.working_on(&id) {
            state.queue.push_back((id, task));
        }
        self.start_next();
    }

    fn start_next(&mut self) {
        while self.repositories.job.is_none() {
            let Some((id, task)) = self.repositories.queue.pop_front() else {
                return;
            };
            let state = &mut self.repositories;
            let Some(saved) = state.saved.iter().find(|item| item.id == id).cloned() else {
                continue;
            };
            let control = match state.coordinator.begin(id.clone()) {
                Ok(control) => control,
                Err(error) => {
                    self.report(Err(error));
                    return;
                }
            };
            let detail = state.details.entry(id.clone()).or_default();
            detail.error = None;
            // Update installs exactly what the shown plan covers.
            let planned = detail
                .plan
                .as_ref()
                .map(|plan| plan.requested_addons.clone())
                .unwrap_or_default();
            state.job = Some(Job {
                repository: id.clone(),
                task,
                control: control.clone(),
                paused: false,
                progress: Progress::Starting,
            });
            let worker = self.worker.clone();
            std::thread::spawn(move || {
                let event = match task {
                    Task::Check { full } => Event::Checked(
                        id.clone(),
                        check(&saved, full, control, {
                            let worker = worker.clone();
                            move |event| worker.send(super::Event::Repository(event))
                        }),
                    ),
                    Task::Update => {
                        let progress = worker.clone();
                        let progress_id = id.clone();
                        Event::Synced(
                            id,
                            block_on(repository::execute_sync(
                                &saved.autoconfig_url,
                                planned,
                                PathBuf::from(&saved.destination),
                                control,
                                move |item| {
                                    progress.send(super::Event::Repository(Event::Syncing(
                                        progress_id.clone(),
                                        item,
                                    )));
                                },
                            )),
                        )
                    }
                };
                worker.send(super::Event::Repository(event));
            });
        }
    }

    /// Fetches the published modsets without touching local files.
    pub(super) fn connect_all(&mut self) {
        for saved in &self.repositories.saved {
            let connected = self
                .repositories
                .details
                .get(&saved.id)
                .is_some_and(|detail| detail.snapshot.is_some());
            if connected {
                continue;
            }
            let worker = self.worker.clone();
            let (id, url) = (saved.id.clone(), saved.autoconfig_url.clone());
            std::thread::spawn(move || {
                let result = block_on(repository::inspect(&url)).map(Box::new);
                worker.send(super::Event::Repository(Event::Inspected(id, result)));
            });
        }
    }

    pub(super) fn preview_repository(&self, url: String, destination: String) {
        let worker = self.worker.clone();
        std::thread::spawn(move || {
            let result = block_on(repository::inspect(&url)).map(Box::new);
            worker.send(super::Event::Repository(Event::Previewed(
                url,
                destination,
                result,
            )));
        });
    }

    pub(super) fn repository_event(&mut self, event: Event) {
        match event {
            Event::Previewed(url, destination, result) => {
                // Ignore the answer if the dialog was closed in the meantime.
                let Some(Dialog::Repository(form)) = &mut self.dialog else {
                    return;
                };
                form.busy = false;
                let added = result.and_then(|snapshot| {
                    let name = snapshot.repository.name.clone();
                    let saved = repository_store::add(name, url.clone(), destination)?;
                    Ok((saved, snapshot))
                });
                match added {
                    Ok((saved, snapshot)) => {
                        self.dialog = None;
                        self.repositories.saved = saved;
                        if let Some(item) = self
                            .repositories
                            .saved
                            .iter()
                            .find(|item| item.autoconfig_url == url)
                        {
                            self.repositories
                                .details
                                .entry(item.id.clone())
                                .or_default()
                                .snapshot = Some(*snapshot);
                        }
                        self.scan();
                    }
                    Err(error) => form.error = Some(error),
                }
            }
            Event::Inspected(id, result) => {
                let detail = self.repositories.details.entry(id).or_default();
                match result {
                    Ok(snapshot) => detail.snapshot = Some(*snapshot),
                    Err(error) => detail.error = Some(error),
                }
            }
            Event::Checking(id, progress) => self.job_progress(&id, Progress::Check(progress)),
            Event::Syncing(id, progress) => self.job_progress(&id, Progress::Sync(progress)),
            Event::Checked(id, result) => {
                self.finish_job(&id);
                let detail = self.repositories.details.entry(id).or_default();
                match result {
                    Ok(plan) => {
                        detail.plan = Some(plan);
                        detail.checked = Some(Instant::now());
                    }
                    Err(error) => {
                        detail.plan = None;
                        detail.error = Some(error);
                    }
                }
                self.start_next();
            }
            Event::Synced(id, result) => {
                self.finish_job(&id);
                match result {
                    Ok(result) => {
                        self.report(Ok(format!(
                            "{} installed, {} downloaded",
                            kit::count(result.installed_files, "file"),
                            kit::bytes(result.downloaded_bytes)
                        )));
                    }
                    Err(error) => {
                        self.repositories
                            .details
                            .entry(id.clone())
                            .or_default()
                            .error = Some(error);
                    }
                }
                // Files may have changed even when the sync stopped halfway,
                // so the old plan no longer describes the folder.
                self.scan();
                let failure = self
                    .repositories
                    .details
                    .get_mut(&id)
                    .and_then(|detail| detail.error.take());
                self.enqueue(id.clone(), Task::Check { full: false });
                if let Some(error) = failure {
                    self.report(Err(error));
                }
            }
        }
    }

    fn job_progress(&mut self, id: &str, progress: Progress) {
        if let Some(job) = &mut self.repositories.job
            && job.repository == id
        {
            job.progress = progress;
        }
    }

    fn finish_job(&mut self, id: &str) {
        self.repositories.coordinator.finish(id);
        self.repositories.job = None;
    }

    pub(super) fn remove_repository(&mut self, id: &str) {
        match repository_store::remove(id) {
            Ok(saved) => {
                self.repositories.saved = saved;
                self.repositories.details.remove(id);
                self.repositories.queue.retain(|(item, _)| item != id);
                self.scan();
            }
            Err(error) => self.report(Err(error)),
        }
    }

    /// Copies a published modset into its addon group, creating it if needed.
    pub(super) fn apply_modset(&mut self, saved: &SavedRepository, modset: &PublishedModset) {
        let mut ids: Vec<String> = Vec::new();
        for name in &modset.addons {
            let lower = name.to_ascii_lowercase();
            let id = if self.dlc.dlcs.iter().any(|dlc| dlc.handle == lower) {
                format!("dlc:{lower}")
            } else {
                // The name comes from the server and must stay one folder name.
                if name.is_empty() || name.contains(['/', '\\']) || matches!(&**name, "." | "..") {
                    continue;
                }
                let folder = Path::new(&saved.destination).join(name);
                let canonical = folder.canonicalize().unwrap_or(folder);
                format!("path:{}", canonical.display())
            };
            if !ids.contains(&id) {
                ids.push(id);
            }
        }
        let source = GroupSource {
            repository_id: saved.id.clone(),
            modset_name: modset.name.clone(),
        };
        let mut groups = self.groups.clone();
        let existing = groups.iter_mut().find(|group| {
            group.source.as_ref().is_some_and(|item| {
                item.repository_id == source.repository_id && item.modset_name == source.modset_name
            })
        });
        let id = if let Some(group) = existing {
            group.addon_ids = ids;
            group.id.clone()
        } else {
            let base = match modset.name.trim() {
                "" => "Repository modset",
                name => name,
            };
            let mut name = base.to_owned();
            let mut suffix = 2;
            while groups
                .iter()
                .any(|group| group.name.eq_ignore_ascii_case(&name))
            {
                name = format!("{base} {suffix}");
                suffix += 1;
            }
            let id = new_id("group");
            groups.push(AddonGroup {
                id: id.clone(),
                name,
                addon_ids: ids,
                source: Some(source),
            });
            id
        };
        self.save_groups(groups);
        self.addons.open_groups.insert(id);
        self.report(Ok(format!("Addon group updated from {}", modset.name)));
    }

    pub(super) fn repositories_screen(&mut self, ui: &mut Ui, body: Rect) {
        let (top, shift) = (body.top(), body.right() - 1260.0);
        kit::fill(ui, rect(20.0, top, 344.0, 36.0), kit::SURFACE);
        let updates = format!("Updates ({})", self.repositories.update_count());
        for (x, width, label, filter) in [
            (20.0, 126.0, "All Repositories", Filter::All),
            (147.0, 84.0, "Synced", Filter::Synced),
            (232.0, 132.0, updates.as_str(), Filter::Updates),
        ] {
            if kit::tab(
                ui,
                rect(x, top, width, 36.0),
                label,
                None,
                self.repositories.filter == filter,
            ) {
                self.repositories.filter = filter;
            }
        }
        if kit::button("Check All")
            .icon("refresh")
            .enabled(!self.repositories.saved.is_empty())
            .show(ui, rect(1020.0 + shift, top, 112.0, 36.0))
            .clicked()
        {
            self.check_all();
        }
        if kit::button("Add Repo")
            .icon("plus")
            .show(ui, rect(1140.0 + shift, top, 120.0, 36.0))
            .clicked()
        {
            self.dialog = Some(Dialog::Repository(RepositoryForm::default()));
        }

        let activity = Rect::from_min_max(pos2(body.left(), body.bottom() - 168.0), body.max);
        let list = Rect::from_min_max(
            pos2(body.left(), top + 56.0),
            pos2(body.right(), activity.top() - 16.0),
        );
        let shown = self
            .repositories
            .saved
            .iter()
            .filter(|saved| {
                let detail = self.repositories.details.get(&saved.id);
                let updates = detail.is_some_and(|detail| detail.updates().is_some());
                match self.repositories.filter {
                    Filter::All => true,
                    Filter::Synced => {
                        detail.is_some_and(|detail| detail.plan.is_some()) && !updates
                    }
                    Filter::Updates => updates,
                }
            })
            .cloned()
            .collect::<Vec<_>>();
        if shown.is_empty() {
            kit::fill(ui, list, kit::SURFACE);
            if self.repositories.saved.is_empty() {
                empty(
                    ui,
                    list,
                    "No repositories yet",
                    "Add one with the autoconfig URL your unit gave you.",
                );
            } else {
                empty(
                    ui,
                    list,
                    "Nothing here",
                    "Use Check All to compare your files with the repositories.",
                );
            }
        }
        kit::scroll(ui, list, "repositories", |ui| {
            for pair in shown.chunks(2) {
                let (row, _) = kit::row(ui, 222.0, Sense::hover());
                let width = (row.width() - 16.0) / 2.0;
                for (index, saved) in pair.iter().enumerate() {
                    let x = row.left() + index as f32 * (width + 16.0);
                    self.repository_card(ui, rect(x, row.top(), width, 206.0), saved);
                }
            }
        });
        self.activity_pane(ui, activity);
    }

    fn repository_card(&mut self, ui: &mut Ui, card: Rect, saved: &SavedRepository) {
        let empty_detail = Detail::default();
        let detail = self
            .repositories
            .details
            .get(&saved.id)
            .unwrap_or(&empty_detail);
        let updates = detail.updates().map(|plan| plan.download_bytes);
        let working = self.repositories.working_on(&saved.id);
        let queued = self
            .repositories
            .queue
            .iter()
            .any(|(id, _)| *id == saved.id);
        let highlight = updates.is_some();
        kit::fill(ui, card, if highlight { kit::INPUT } else { kit::SURFACE });
        if highlight {
            kit::fill(
                ui,
                rect(card.left(), card.top(), card.width(), 2.0),
                kit::ACCENT,
            );
        }
        let (left, top) = (card.left() + 20.0, card.top());
        let badge = rect(left, top + 20.0, 64.0, 64.0);
        ui.painter().rect_filled(badge, 14.0, kit::INPUT);
        kit::icon(ui, badge.shrink(12.0), badge_icon(&saved.id), kit::TEXT);
        let text_width = card.width() - 176.0;
        kit::text(
            ui,
            rect(left + 80.0, top + 20.0, text_width, 22.0),
            &saved.name,
            Font::Bold.id(18.0),
            kit::TEXT,
            Align::Min,
        );
        kit::text(
            ui,
            rect(left + 80.0, top + 46.0, text_width, 18.0),
            &saved.autoconfig_url,
            Font::Regular.id(11.5),
            kit::SECONDARY,
            Align::Min,
        );
        let contents = detail.snapshot.as_ref().map_or_else(
            || "Not connected yet".to_owned(),
            |snapshot| {
                format!(
                    "{}  ·  {}",
                    kit::count(snapshot.addons.len(), "addon"),
                    kit::bytes(snapshot.manifest.total_bytes)
                )
            },
        );
        let checked = detail
            .checked
            .map(|at| match at.elapsed().as_secs() / 60 {
                0 => "  ·  Checked just now".to_owned(),
                minutes => format!("  ·  Checked {minutes} min ago"),
            })
            .unwrap_or_default();
        kit::text(
            ui,
            rect(left + 80.0, top + 68.0, text_width, 16.0),
            &format!("{contents}{checked}"),
            Font::Regular.id(10.5),
            kit::MUTED,
            Align::Min,
        );

        let (state, color) = if working {
            ("WORKING", kit::ACCENT)
        } else if queued {
            ("QUEUED", kit::MUTED)
        } else if detail.error.is_some() {
            ("ERROR", kit::DANGER)
        } else if highlight {
            ("UPDATE AVAILABLE", kit::ACCENT)
        } else if detail.plan.is_some() {
            ("SYNCED", kit::MUTED)
        } else {
            ("NOT CHECKED", kit::MUTED)
        };
        let status = rect(left, top + 108.0, card.width() - 40.0, 20.0);
        kit::tracked(
            ui,
            status,
            state,
            Font::Semi.id(10.0),
            color,
            Align::Min,
            0.4,
        );
        let info = Rect::from_min_max(pos2(left + 130.0, status.top()), status.max);
        if let Some(error) = &detail.error {
            kit::text(
                ui,
                info,
                error,
                Font::Regular.id(11.5),
                kit::DANGER,
                Align::Max,
            );
            ui.interact(info, ui.id().with(("error", &saved.id)), Sense::hover())
                .on_hover_text(error);
        } else {
            let skipped = detail.plan.as_ref().map_or(0, |plan| {
                plan.missing_addons.len() + plan.ambiguous_addons.len()
            });
            let mut content = format!(
                "Content: {}",
                saved.modset.as_deref().unwrap_or("All addons")
            );
            if skipped > 0 {
                content += &format!("  ·  {} not found", kit::count(skipped, "addon"));
            }
            kit::text(
                ui,
                info,
                &content,
                Font::Regular.id(11.5),
                kit::SECONDARY,
                Align::Max,
            );
        }

        let modsets = detail
            .snapshot
            .as_ref()
            .map(|snapshot| {
                snapshot
                    .published_modsets
                    .iter()
                    .map(|modset| modset.name.clone())
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let more = kit::icon_button("more-dots", "Repository actions")
            .salt(&saved.id)
            .show(ui, rect(card.right() - 56.0, top + 20.0, 36.0, 32.0));
        egui::Popup::menu(&more).show(|ui| self.repository_menu(ui, saved, &modsets, working));

        let area = rect(left, top + 146.0, card.width() - 40.0, 40.0);
        let idle = !working && !queued;
        if let Some(size) = updates {
            if kit::button(&format!("Download Update ({})", kit::bytes(size)))
                .primary()
                .enabled(idle)
                .salt(&saved.id)
                .show(ui, area)
                .clicked()
            {
                self.enqueue(saved.id.clone(), Task::Update);
            }
        } else if kit::button("Check for Updates")
            .enabled(idle)
            .salt(&saved.id)
            .show(ui, area)
            .clicked()
        {
            self.enqueue(saved.id.clone(), Task::Check { full: false });
        }
    }

    fn repository_menu(
        &mut self,
        ui: &mut Ui,
        saved: &SavedRepository,
        modsets: &[String],
        working: bool,
    ) {
        if ui
            .button("Verify all files")
            .on_hover_text("Hashes every file again, also unchanged ones")
            .clicked()
        {
            self.enqueue(saved.id.clone(), Task::Check { full: true });
        }
        ui.add_enabled_ui(!working, |ui| {
            ui.menu_button("Content to sync", |ui| {
                let mut picked = None;
                if ui
                    .selectable_label(saved.modset.is_none(), "All addons")
                    .clicked()
                {
                    picked = Some(None);
                }
                for modset in modsets {
                    if ui
                        .selectable_label(saved.modset.as_ref() == Some(modset), modset)
                        .clicked()
                    {
                        picked = Some(Some(modset.clone()));
                    }
                }
                if modsets.is_empty() {
                    ui.weak("Check the repository to load its modsets");
                }
                if let Some(modset) = picked {
                    match repository_store::set_modset(&saved.id, modset) {
                        Ok(list) => {
                            self.repositories.saved = list;
                            if let Some(detail) = self.repositories.details.get_mut(&saved.id) {
                                detail.plan = None;
                            }
                            self.enqueue(saved.id.clone(), Task::Check { full: false });
                        }
                        Err(error) => self.report(Err(error)),
                    }
                }
            });
        });
        if ui.button("Open folder").clicked() {
            self.open_path(Path::new(&saved.destination));
        }
        ui.separator();
        if ui
            .add_enabled(!working, egui::Button::new("Remove"))
            .clicked()
        {
            self.dialog = Some(Dialog::Confirm(Confirm::Repository(saved.id.clone())));
        }
    }

    fn activity_pane(&mut self, ui: &mut Ui, pane: Rect) {
        kit::fill(ui, pane, kit::SURFACE);
        let (left, top, width) = (pane.left() + 20.0, pane.top(), pane.width() - 40.0);
        let header = rect(left, top, width, 44.0);
        kit::heading(ui, header, "SYNC ACTIVITY & QUEUE");
        kit::caption(
            ui,
            header,
            &format!(
                "{}  ·  {} queued",
                kit::count(self.repositories.saved.len(), "repository"),
                self.repositories.queue.len()
            ),
            Align::Max,
        );
        let line = rect(left, top + 58.0, width, 24.0);
        let Some(job) = &mut self.repositories.job else {
            kit::text(
                ui,
                line,
                "Nothing running",
                Font::Medium.id(12.5),
                kit::MUTED,
                Align::Min,
            );
            kit::progress(ui, rect(left, top + 96.0, width, 6.0), Some(0.0));
            return;
        };
        let name = self
            .repositories
            .saved
            .iter()
            .find(|saved| saved.id == job.repository)
            .map(|saved| saved.name.as_str())
            .unwrap_or_default();
        let (title, amount, fraction, note) = describe(&job.progress, job.task);
        kit::icon(
            ui,
            kit::inset(line, 0.0, 22.0, 22.0),
            badge_icon(&job.repository),
            kit::TEXT,
        );
        kit::text(
            ui,
            Rect::from_min_max(
                pos2(line.left() + 34.0, line.top()),
                pos2(line.right() - 260.0, line.bottom()),
            ),
            &format!("{name}  —  {title}"),
            Font::Medium.id(12.5),
            kit::TEXT,
            Align::Min,
        );
        kit::text(
            ui,
            line,
            &amount,
            Font::Regular.id(11.5),
            kit::SECONDARY,
            Align::Max,
        );
        kit::progress(ui, rect(left, top + 96.0, width, 6.0), fraction);
        kit::text(
            ui,
            rect(left, top + 118.0, width - 220.0, 24.0),
            if job.paused { "Paused" } else { &note },
            Font::Regular.id(11.0),
            kit::MUTED,
            Align::Min,
        );
        let label = if job.paused { "Resume" } else { "Pause" };
        if kit::button(label)
            .size(11.5)
            .show(ui, rect(pane.right() - 212.0, top + 114.0, 92.0, 32.0))
            .clicked()
        {
            job.paused = !job.paused;
            if job.paused {
                job.control.pause();
            } else {
                job.control.resume();
            }
        }
        if kit::button("Stop")
            .size(11.5)
            .show(ui, rect(pane.right() - 112.0, top + 114.0, 92.0, 32.0))
            .clicked()
        {
            job.control.cancel();
            self.repositories.queue.clear();
        }
    }
}

/// Title, right-hand amount, completed fraction and detail line of a job.
fn describe(progress: &Progress, task: Task) -> (String, String, Option<f32>, String) {
    let fraction = |done: u64, total: u64| (total > 0).then_some(done as f32 / total as f32);
    match progress {
        Progress::Starting => {
            let title = match task {
                Task::Check { .. } => "Connecting",
                Task::Update => "Preparing update",
            };
            (title.into(), String::new(), None, String::new())
        }
        Progress::Check(item) if matches!(item.phase, CheckPhase::Metadata) => (
            "Fetching file list".into(),
            String::new(),
            None,
            String::new(),
        ),
        Progress::Check(item) => (
            "Checking files".into(),
            format!(
                "{} of {}",
                kit::bytes(item.checked_bytes),
                kit::bytes(item.total_bytes)
            ),
            fraction(item.checked_bytes, item.total_bytes),
            format!(
                "{} / {} files  {}",
                item.checked_files,
                item.total_files,
                item.addon.as_deref().unwrap_or_default()
            ),
        ),
        Progress::Sync(item) => (
            match item.phase {
                SyncPhase::Preparing => "Preparing update",
                SyncPhase::Downloading => "Downloading",
                SyncPhase::Installing => "Installing",
            }
            .into(),
            format!(
                "{} of {}",
                kit::bytes(item.downloaded_bytes),
                kit::bytes(item.total_bytes)
            ),
            fraction(item.downloaded_bytes, item.total_bytes),
            format!(
                "{} / {} files  {}",
                item.completed_files,
                item.total_files,
                item.current_file.as_deref().unwrap_or_default()
            ),
        ),
    }
}

/// Resolves the chosen content against the server, then compares local files.
fn check(
    saved: &SavedRepository,
    full: bool,
    control: Arc<SyncControl>,
    send: impl Fn(Event) + Clone + Send + 'static,
) -> Result<SyncPlan, String> {
    let snapshot = block_on(repository::inspect(&saved.autoconfig_url))?;
    let addons = content(&snapshot, saved.modset.as_deref())?;
    send(Event::Inspected(saved.id.clone(), Ok(Box::new(snapshot))));
    let id = saved.id.clone();
    block_on(repository::plan_sync(
        &saved.autoconfig_url,
        addons,
        PathBuf::from(&saved.destination),
        full,
        control,
        move |progress| send(Event::Checking(id.clone(), progress)),
    ))
}

/// Addon folders to sync. DLC entries in a modset are not repository files.
fn content(snapshot: &RepositorySnapshot, modset: Option<&str>) -> Result<Vec<String>, String> {
    let names = match modset {
        Some(name) => snapshot
            .published_modsets
            .iter()
            .find(|modset| modset.name == name)
            .ok_or_else(|| format!("the repository no longer publishes the modset {name}"))?
            .addons
            .clone(),
        None => snapshot
            .addons
            .iter()
            .filter(|addon| !addon.duplicate_name)
            .map(|addon| addon.name.clone())
            .collect(),
    };
    let mut seen = HashSet::new();
    Ok(names
        .into_iter()
        .filter(|name| name.starts_with('@') && seen.insert(name.to_ascii_lowercase()))
        .collect())
}

fn block_on<T>(
    task: impl Future<Output = Result<T, repository::RepositoryError>>,
) -> Result<T, String> {
    tokio::runtime::Runtime::new()
        .map_err(|error| error.to_string())?
        .block_on(task)
        .map_err(|error| error.to_string())
}

/// A stable badge per repository; arma3sync publishes no artwork.
fn badge_icon(id: &str) -> &'static str {
    const BADGES: [&str; 4] = [
        "repo-badge-main",
        "repo-badge-staging",
        "repo-badge-dev",
        "repo-badge-terrains",
    ];
    let sum = id.bytes().map(usize::from).sum::<usize>();
    BADGES[sum % BADGES.len()]
}
