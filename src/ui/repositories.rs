//! Repositories: arma3sync checks and downloads.

use std::{
    collections::{HashMap, HashSet, VecDeque},
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

use eframe::egui::{self, Align, Color32, Rect, Sense, Ui, pos2, vec2};

use super::{
    App, FolderTarget, addon_name,
    addons::{empty, plain_path},
    dialogs::{Answer, Confirm, Dialog, RepositoryForm, buttons, title_row},
    kit::{self, Font, rect},
    new_id,
};
use crate::{
    addon_groups::{AddonGroup, GroupSource},
    model::{
        CheckPhase, CheckProgress, PublishedModset, PublishedServer, RepositorySnapshot, SyncPhase,
        SyncPlan, SyncProgress, SyncResult,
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
    Cleaned(String, Result<usize, String>),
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
    speed: Option<Speed>,
}

/// Download speed, sampled twice a second.
struct Speed {
    at: Instant,
    bytes: u64,
    /// Bytes per second, oldest first.
    samples: VecDeque<f32>,
}

impl Speed {
    const INTERVAL: Duration = Duration::from_millis(500);

    fn new(bytes: u64) -> Self {
        Self {
            at: Instant::now(),
            bytes,
            samples: VecDeque::new(),
        }
    }

    fn sample(&mut self, bytes: u64) {
        let elapsed = self.at.elapsed();
        if elapsed < Self::INTERVAL {
            return;
        }
        // A failed file is taken back out of the count, hence saturating.
        let speed = bytes.saturating_sub(self.bytes) as f32 / elapsed.as_secs_f32();
        self.samples.push_back(speed);
        if self.samples.len() > 120 {
            self.samples.pop_front();
        }
        (self.at, self.bytes) = (Instant::now(), bytes);
    }

    /// Average over the last `count` samples.
    fn average(&self, count: usize) -> f32 {
        let recent = self.samples.iter().rev().take(count);
        recent.clone().sum::<f32>() / recent.len().max(1) as f32
    }

    fn label(&self) -> String {
        format!("{}/s", kit::bytes(self.average(4) as u64))
    }

    fn time_left(&self, bytes: u64) -> Option<String> {
        let speed = self.average(20);
        if speed < 1.0 {
            return None;
        }
        Some(match (bytes as f32 / speed) as u64 {
            seconds @ ..60 => format!("{seconds} s left"),
            seconds @ ..3600 => format!("{} min left", seconds.div_ceil(60)),
            seconds => format!("{} h {} min left", seconds / 3600, seconds % 3600 / 60),
        })
    }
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

    /// What the footer says while a job runs.
    pub fn activity(&self) -> String {
        match self.job.as_ref().and_then(|job| job.speed.as_ref()) {
            Some(speed) => format!("Syncing  ·  {}", speed.label()),
            None => "Syncing".into(),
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

    pub fn servers(&self) -> impl Iterator<Item = &PublishedServer> {
        self.details
            .values()
            .filter_map(|detail| detail.snapshot.as_ref())
            .flat_map(|snapshot| &snapshot.published_servers)
    }

    fn working_on(&self, id: &str) -> bool {
        self.job.as_ref().is_some_and(|job| job.repository == id)
    }

    pub fn update_count(&self) -> usize {
        self.details
            .values()
            .filter(|detail| detail.updates().is_some())
            .count()
    }

    pub fn pending_update_names(&self) -> Vec<String> {
        self.saved
            .iter()
            .filter(|saved| {
                self.details
                    .get(&saved.id)
                    .is_some_and(|detail| detail.updates().is_some())
            })
            .map(|saved| saved.name.clone())
            .collect()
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
            return ("Workshop", kit::colors().muted);
        }
        if !addon.is_repository {
            return ("Local", kit::colors().muted);
        }
        let folder = Path::new(&addon.path);
        // Several repositories may share one folder.
        let mut plans = self
            .repositories
            .saved
            .iter()
            .filter(|saved| folder.starts_with(&saved.destination))
            .filter_map(|saved| self.repositories.details.get(&saved.id)?.plan.as_ref());
        let first = plans.clone().next();
        let plan = plans
            .find(|plan| {
                plan.resolved_addons
                    .iter()
                    .any(|name| name.eq_ignore_ascii_case(addon_name(addon)))
            })
            .or(first);
        match plan {
            None => ("Not checked", kit::colors().muted),
            Some(plan)
                if plan
                    .operations
                    .iter()
                    .any(|item| item.addon.eq_ignore_ascii_case(&addon.folder)) =>
            {
                ("Update", kit::colors().accent)
            }
            Some(plan)
                if plan
                    .resolved_addons
                    .iter()
                    .any(|name| name.eq_ignore_ascii_case(addon_name(addon))) =>
            {
                ("Synced", kit::colors().muted)
            }
            Some(_) => ("Not in repo", kit::colors().muted),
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

    /// Mods go into the Arma 3 folder unless the user picks another one.
    pub(super) fn open_repository_form(&mut self) {
        self.dialog = Some(Dialog::Repository(RepositoryForm {
            destination: self.game.clone().unwrap_or_default(),
            ..RepositoryForm::default()
        }));
    }

    /// Downloads to another folder from now on. What is in the old one stays
    /// there, but addon groups follow to the new one, so that the game does not
    /// go on loading copies that are no longer updated.
    pub(super) fn move_repository(&mut self, id: &str, folder: String) {
        if !self.may_save() {
            return;
        }
        if self.repositories.working_on(id) {
            self.report(Err(
                "Wait until this repository is done, then try again".into()
            ));
            return;
        }
        let find = |list: &[SavedRepository]| list.iter().find(|item| item.id == id).cloned();
        let Some(old) = find(&self.repositories.saved) else {
            return;
        };
        match repository_store::update(id, folder) {
            Ok(list) => self.repositories.saved = list,
            Err(error) => return self.report(Err(error)),
        }
        let Some(new) = find(&self.repositories.saved) else {
            return;
        };
        if new.destination == old.destination {
            return;
        }
        // With another repository in the old folder, only the groups made from
        // this one's modsets certainly mean this one.
        let shared = self
            .repositories
            .saved
            .iter()
            .any(|item| item.destination == old.destination);
        let detail = self.repositories.details.entry(id.to_owned()).or_default();
        detail.plan = None;
        let names = detail.snapshot.as_ref().map(|snapshot| {
            let names = snapshot
                .addons
                .iter()
                .map(|addon| addon.name.to_lowercase());
            names.collect::<HashSet<_>>()
        });
        let mut groups = self.groups.clone();
        let (moved, changed) = move_groups(&mut groups, &old, &new.destination, names, shared);
        self.follow_addons(groups, &moved, &changed);
        self.scan();
        self.enqueue(id.to_owned(), Task::Check { full: false });
    }

    /// Saves groups whose addons got new IDs, with everything that refers to them.
    fn follow_addons(
        &mut self,
        groups: Vec<AddonGroup>,
        moved: &HashMap<String, String>,
        changed: &HashSet<String>,
    ) {
        if moved.is_empty() {
            return;
        }
        let kept = groups
            .iter()
            .flat_map(|group| &group.addon_ids)
            .filter(|addon| moved.contains_key(*addon))
            .cloned()
            .collect::<HashSet<_>>();
        let mut profiles = self.current_profiles();
        for profile in &mut profiles.profiles {
            profile.selection.move_addons(moved, changed, &kept);
        }
        let mut selection = self.selection.clone();
        selection.move_addons(moved, changed, &kept);
        self.save_groups(groups);
        self.save_profiles(profiles);
        self.save_selection(selection);
    }

    /// Finds addons that groups expect right in a download folder, but that the
    /// repository has in a subfolder: added before they were downloaded.
    pub(super) fn relink_addons(&mut self) {
        if self.config_error.is_some() {
            return;
        }
        let mut found = HashMap::new();
        for saved in &self.repositories.saved {
            let destination = Path::new(&saved.destination);
            let detail = self.repositories.details.get(&saved.id);
            let Some(snapshot) = detail.and_then(|detail| detail.snapshot.as_ref()) else {
                continue;
            };
            for addon in snapshot.addons.iter().filter(|addon| !addon.duplicate_name) {
                let expected = destination.join(&addon.name);
                let remote = Path::new(&addon.remote_path);
                let folder = repository::addon_folder(destination, &addon.name, remote);
                if folder != expected
                    && let Ok(folder) = folder.canonicalize()
                {
                    let key = expected.to_string_lossy().to_lowercase();
                    found.entry(key).or_insert(folder);
                }
            }
        }
        let (mut moved, mut changed) = (HashMap::new(), HashSet::new());
        let mut groups = self.groups.clone();
        for group in &mut groups {
            for addon in &mut group.addon_ids {
                let folder = addon
                    .strip_prefix("path:")
                    .and_then(|path| found.get(&path.to_lowercase()));
                if let Some(folder) = folder {
                    let target = format!("path:{}", folder.display());
                    moved.insert(std::mem::replace(addon, target.clone()), target);
                    changed.insert(group.id.clone());
                }
            }
        }
        self.follow_addons(groups, &moved, &changed);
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
                speed: None,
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
            Event::Cleaned(id, result) => {
                self.report(
                    result.map(|count| format!("{} deleted", kit::count(count, "leftover file"))),
                );
                self.scan_fresh();
                self.enqueue(id, Task::Check { full: false });
            }
            Event::Synced(id, result) => {
                self.finish_job(&id);
                let repo_name = self
                    .repositories
                    .saved
                    .iter()
                    .find(|saved| saved.id == id)
                    .map(|saved| saved.name.clone())
                    .unwrap_or_else(|| "Repository".into());
                let notify = self.options.settings.notify_on_sync_complete;
                match result {
                    Ok(result) => {
                        let mut done = format!(
                            "{} installed, {} downloaded",
                            kit::count(result.installed_files, "file"),
                            kit::bytes(result.downloaded_bytes)
                        );
                        if result.deleted_files > 0 {
                            let files = kit::count(result.deleted_files, "leftover file");
                            done += &format!(", {files} deleted");
                        }
                        if let Some(uc_count) = self.sync_repo_userconfig(&id)
                            && uc_count > 0
                        {
                            done +=
                                &format!(", {} userconfig updated", kit::count(uc_count, "file"));
                        }
                        if notify {
                            crate::notifications::send(&format!("{repo_name} synced"), &done);
                        }
                        self.report(Ok(done));
                    }
                    Err(error) => {
                        if notify {
                            crate::notifications::send(&format!("{repo_name} sync failed"), &error);
                        }
                        self.repositories
                            .details
                            .entry(id.clone())
                            .or_default()
                            .error = Some(error);
                    }
                }
                // Files may have changed even when the sync stopped halfway,
                // so the old plan no longer describes the folder.
                self.scan_fresh();
                let failure = self
                    .repositories
                    .details
                    .get_mut(&id)
                    .and_then(|detail| detail.error.take());
                self.enqueue(id.clone(), Task::Check { full: false });
                if let Some(error) = failure {
                    let name = self
                        .repositories
                        .saved
                        .iter()
                        .find(|saved| saved.id == id)
                        .map_or("Repository", |saved| saved.name.as_str());
                    let error = format!("{name}: {error}");
                    self.report(Err(error));
                }
            }
        }
    }

    fn job_progress(&mut self, id: &str, progress: Progress) {
        if let Some(job) = &mut self.repositories.job
            && job.repository == id
        {
            if let Progress::Sync(item) = &progress {
                if matches!(item.phase, SyncPhase::Downloading) {
                    job.speed
                        .get_or_insert_with(|| Speed::new(item.downloaded_bytes))
                        .sample(item.downloaded_bytes);
                } else {
                    job.speed = None;
                }
            }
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
            let id = if crate::dlc::is_handle(name) {
                format!("dlc:{}", name.to_ascii_lowercase())
            } else {
                // The name comes from the server and must stay one folder name.
                if name.is_empty() || name.contains(['/', '\\']) || matches!(&**name, "." | "..") {
                    continue;
                }
                // Arma3Sync may have put it into a subfolder.
                let destination = Path::new(&saved.destination);
                let folder = Some(destination.join(name))
                    .filter(|folder| folder.is_dir())
                    .or_else(|| {
                        let installed = self.catalog.iter().find(|addon| {
                            addon.folder.eq_ignore_ascii_case(name)
                                && Path::new(&addon.path).starts_with(destination)
                        });
                        Some(PathBuf::from(&installed?.path))
                    })
                    .unwrap_or_else(|| destination.join(name));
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
            let name = self.free_group_name(&modset.name, "Repository modset");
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
        let mut msg = format!("Addon group updated from {}", modset.name);
        if !modset.userconfig_folders.is_empty()
            && let Some(game) = self.game.as_deref()
            && let Ok(copied) = repository::sync_userconfig_folders(
                Path::new(&saved.destination),
                Path::new(game),
                &modset.userconfig_folders,
            )
            && copied > 0
        {
            msg += &format!(" ({} userconfig updated)", kit::count(copied, "file"));
        }
        self.report(Ok(msg));
    }

    fn sync_repo_userconfig(&self, id: &str) -> Option<usize> {
        let game = self.game.as_deref()?;
        let saved = self.repositories.saved.iter().find(|item| item.id == id)?;
        let snapshot = self.repositories.details.get(id)?.snapshot.as_ref()?;
        let folders: Vec<String> = match saved.modset.as_deref() {
            Some(name) => snapshot
                .published_modsets
                .iter()
                .find(|m| m.name == name)
                .map(|m| m.userconfig_folders.clone())
                .unwrap_or_default(),
            None => snapshot
                .published_modsets
                .iter()
                .flat_map(|m| m.userconfig_folders.iter().cloned())
                .collect(),
        };
        repository::sync_userconfig_folders(
            Path::new(&saved.destination),
            Path::new(game),
            &folders,
        )
        .ok()
    }

    pub(super) fn repositories_screen(&mut self, ui: &mut Ui, body: Rect) {
        let (top, shift) = (body.top(), body.right() - 1260.0);
        kit::fill(ui, rect(20.0, top, 344.0, 36.0), kit::colors().surface);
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
        let limits_label = match (
            self.options.settings.max_download_kbps.filter(|v| *v > 0),
            self.options.settings.max_parallel_downloads,
        ) {
            (Some(kbps), Some(p)) => format!("{} MB/s · {}×", kbps / 1024, p),
            (Some(kbps), None) => format!("{} MB/s", kbps / 1024),
            (None, Some(p)) if p < 16 => format!("Limits ({p}×)"),
            _ => "Limits".into(),
        };
        let limits_btn = kit::button(&limits_label)
            .icon("settings")
            .show(ui, rect(886.0 + shift, top, 126.0, 36.0))
            .on_hover_text("Configure download speed cap and parallel connections");
        egui::Popup::menu(&limits_btn).show(|ui| {
            kit::style_menu(ui);
            self.transfer_limits_menu(ui);
        });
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
            self.open_repository_form();
        }

        let height = if self.repositories.busy() {
            168.0
        } else {
            44.0
        };
        let activity = Rect::from_min_max(pos2(body.left(), body.bottom() - height), body.max);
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
            kit::fill(ui, list, kit::colors().surface);
            if self.repositories.saved.is_empty() {
                empty(
                    ui,
                    list,
                    "No repositories yet",
                    "Add one with the Arma3Sync or Swifty URL your unit gave you.",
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
        let extras = detail
            .plan
            .as_ref()
            .map_or(0, |plan| plan.extra_files.len());
        let working = self.repositories.working_on(&saved.id);
        let queued = self
            .repositories
            .queue
            .iter()
            .any(|(id, _)| *id == saved.id);
        let highlight = updates.is_some();
        kit::fill(
            ui,
            card,
            if highlight {
                kit::colors().input
            } else {
                kit::colors().surface
            },
        );
        if highlight {
            kit::fill(
                ui,
                rect(card.left(), card.top(), card.width(), 2.0),
                kit::colors().accent,
            );
        }
        let (left, top) = (card.left() + 20.0, card.top());
        let badge = rect(left, top + 20.0, 64.0, 64.0);
        ui.painter().rect_filled(badge, 14.0, kit::colors().input);
        let is_swifty = is_swifty_repo(saved, detail.snapshot.as_ref());
        kit::icon(
            ui,
            badge.shrink(14.0),
            if is_swifty { "swifty" } else { "arma3sync" },
            if highlight {
                kit::colors().accent
            } else {
                kit::colors().text
            },
        );
        let text_width = card.width() - 176.0;
        kit::text(
            ui,
            rect(left + 80.0, top + 20.0, text_width, 22.0),
            &saved.name,
            Font::Bold.id(18.0),
            kit::colors().text,
            Align::Min,
        );
        kit::text(
            ui,
            rect(left + 80.0, top + 46.0, text_width, 18.0),
            &repository_store::shown_address(&saved.autoconfig_url),
            Font::Regular.id(11.5),
            kit::colors().secondary,
            Align::Min,
        );
        let contents = detail.snapshot.as_ref().map_or_else(
            || "Not connected yet".to_owned(),
            |snapshot| {
                let kind = if snapshot.repository.protocol.starts_with("SWIFTY") {
                    "Swifty"
                } else {
                    "Arma3Sync"
                };
                format!(
                    "{kind}  ·  {}  ·  {}",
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
            kit::colors().muted,
            Align::Min,
        );
        let folder = plain_path(&saved.destination);
        let place = rect(left + 80.0, top + 86.0, card.width() - 120.0, 16.0);
        let font = Font::Regular.id(10.5);
        kit::text(ui, place, &folder, font, kit::colors().muted, Align::Min);

        let (state, color) = if working {
            ("WORKING", kit::colors().accent)
        } else if queued {
            ("QUEUED", kit::colors().muted)
        } else if detail.error.is_some() {
            ("ERROR", kit::colors().danger)
        } else if highlight {
            ("UPDATE AVAILABLE", kit::colors().accent)
        } else if detail.plan.is_some() {
            ("SYNCED", kit::colors().muted)
        } else {
            ("NOT CHECKED", kit::colors().muted)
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
                kit::colors().danger,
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
                kit::colors().secondary,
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
        let optional_addons = detail
            .snapshot
            .as_ref()
            .map(|snapshot| snapshot.optional_addons.clone())
            .unwrap_or_default();
        let more = kit::icon_button("more-dots", "Repository actions")
            .salt(&saved.id)
            .show(ui, rect(card.right() - 56.0, top + 20.0, 36.0, 32.0));
        egui::Popup::menu(&more).show(|ui| {
            kit::style_menu(ui);
            self.repository_menu(ui, saved, &modsets, &optional_addons, working);
        });

        let mut area = rect(left, top + 146.0, card.width() - 40.0, 40.0);
        if let Some(job) = self.repositories.job.as_ref().filter(|_| working) {
            let (title, amount, fraction, _) = describe(&job.progress, job.task);
            let title = if job.paused { "Paused".into() } else { title };
            let line = rect(area.left(), area.top(), area.width(), 20.0);
            let font = Font::Medium.id(12.0);
            kit::text(ui, line, &title, font, kit::colors().text, Align::Min);
            let amount = match fraction {
                Some(done) => format!("{amount}  ·  {:.0}%", done * 100.0),
                None => amount,
            };
            let font = Font::Regular.id(11.5);
            kit::text(ui, line, &amount, font, kit::colors().secondary, Align::Max);
            let bar = rect(area.left(), area.top() + 28.0, area.width(), 6.0);
            kit::progress(ui, bar, fraction);
            return;
        }
        let idle = !working && !queued;
        if extras > 0 {
            let button = kit::inset_right(area, 0.0, 170.0, 40.0);
            area.set_right(button.left() - 8.0);
            if kit::button(&format!("Leftover Files ({extras})"))
                .enabled(idle)
                .salt((&saved.id, "extras"))
                .show(ui, button)
                .on_hover_text("Files your unit removed from its mods, still on this computer")
                .clicked()
            {
                self.dialog = Some(Dialog::Leftovers(saved.id.clone()));
            }
        }
        if let Some(size) = updates {
            let preview_btn = kit::inset_right(area, 0.0, 112.0, 40.0);
            let mut download_area = area;
            if download_area.width() > 260.0 {
                download_area.set_right(preview_btn.left() - 8.0);
                if kit::button("View Changes")
                    .enabled(idle)
                    .salt((&saved.id, "diff"))
                    .show(ui, preview_btn)
                    .on_hover_text("Inspect added, updated, and removed files before syncing")
                    .clicked()
                {
                    self.dialog = Some(Dialog::SyncPlan(saved.id.clone()));
                }
            }
            if kit::button(&format!("Download Update ({})", kit::bytes(size)))
                .primary()
                .enabled(idle)
                .salt(&saved.id)
                .show(ui, download_area)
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

    fn transfer_limits_menu(&mut self, ui: &mut Ui) {
        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
        kit::menu_section(ui, "Download speed limit");
        let current_kbps = self.options.settings.max_download_kbps.filter(|v| *v > 0);
        for (label, kbps) in [
            ("Unlimited", None),
            ("2 MB/s", Some(2 * 1024)),
            ("5 MB/s", Some(5 * 1024)),
            ("10 MB/s", Some(10 * 1024)),
            ("25 MB/s", Some(25 * 1024)),
            ("50 MB/s", Some(50 * 1024)),
        ] {
            if ui.selectable_label(current_kbps == kbps, label).clicked() {
                let mut settings = self.options.settings.clone();
                settings.max_download_kbps = kbps;
                self.save_settings(settings);
            }
        }
        ui.separator();
        kit::menu_section(ui, "Parallel connections");
        let current_parallel = self.options.settings.max_parallel_downloads.unwrap_or(16);
        for count in [1u8, 2, 4, 8, 16] {
            let label = if count == 16 {
                "16 (Default)".to_owned()
            } else {
                format!("{count}")
            };
            if ui
                .selectable_label(current_parallel == count, label)
                .clicked()
            {
                let mut settings = self.options.settings.clone();
                settings.max_parallel_downloads = (count != 16).then_some(count);
                self.save_settings(settings);
            }
        }
    }

    pub(super) fn sync_plan_dialog(&mut self, ctx: &egui::Context, id: String) -> Option<Dialog> {
        let saved = self
            .repositories
            .saved
            .iter()
            .find(|item| item.id == id)?
            .clone();
        let plan = self.repositories.details.get(&id)?.plan.as_ref()?.clone();
        let mut by_addon: std::collections::BTreeMap<String, (usize, usize, u64)> =
            std::collections::BTreeMap::new();
        for op in &plan.operations {
            let entry = by_addon.entry(op.addon.clone()).or_default();
            match op.action {
                crate::model::SyncAction::Download => entry.0 += 1,
                crate::model::SyncAction::Replace => entry.1 += 1,
            }
            entry.2 = entry.2.saturating_add(op.transfer_bytes);
        }

        let mut answer = Answer::Open;
        let rows = by_addon.len() + plan.operations.len().min(60) + plan.extra_files.len().min(20);
        let height = kit::dialog_height(172.0, 26.0 * rows as f32, 560.0);
        let closed = kit::modal(ctx, "sync-plan", vec2(700.0, height), |ui, area| {
            let title = format!("{}  ·  Changes to sync", saved.name);
            let y = title_row(ui, area, &title);
            let summary = format!(
                "{} new  ·  {} updated  ·  {} leftover  ·  {} download",
                plan.download_files,
                plan.replacement_files,
                plan.extra_files.len(),
                kit::bytes(plan.download_bytes),
            );
            kit::text(
                ui,
                rect(area.left() + 24.0, y - 10.0, area.width() - 48.0, 20.0),
                &summary,
                Font::Medium.id(12.0),
                kit::colors().secondary,
                Align::Min,
            );
            let list = Rect::from_min_max(
                pos2(area.left(), y + 18.0),
                pos2(area.right(), area.bottom() - 60.0),
            );
            kit::scroll(ui, list, "sync-plan-list", |ui| {
                for (addon, (added, updated, bytes)) in &by_addon {
                    let (row, _) = kit::row(ui, 28.0, Sense::hover());
                    if ui.is_rect_visible(row) {
                        kit::fill(ui, row.shrink2(vec2(16.0, 1.0)), kit::colors().input);
                        kit::text(
                            ui,
                            rect(row.left() + 24.0, row.top(), row.width() - 220.0, 28.0),
                            addon,
                            Font::Semi.id(12.0),
                            kit::colors().text,
                            Align::Min,
                        );
                        kit::text(
                            ui,
                            kit::inset_right(row, 24.0, 190.0, 28.0),
                            &format!("+{added}  ~{updated}  ·  {}", kit::bytes(*bytes)),
                            Font::Mono.id(11.0),
                            kit::colors().accent,
                            Align::Max,
                        );
                    }
                    for op in plan
                        .operations
                        .iter()
                        .filter(|item| item.addon == *addon)
                        .take(40)
                    {
                        let (frow, _) = kit::row(ui, 22.0, Sense::hover());
                        if !ui.is_rect_visible(frow) {
                            continue;
                        }
                        let tag = match op.action {
                            crate::model::SyncAction::Download => "+",
                            crate::model::SyncAction::Replace => "~",
                        };
                        kit::text(
                            ui,
                            rect(frow.left() + 34.0, frow.top(), frow.width() - 130.0, 22.0),
                            &format!("{tag} {}", op.relative_path),
                            Font::Mono.id(10.5),
                            kit::colors().secondary,
                            Align::Min,
                        );
                        kit::text(
                            ui,
                            kit::inset_right(frow, 24.0, 88.0, 22.0),
                            &kit::bytes(op.transfer_bytes),
                            Font::Regular.id(10.5),
                            kit::colors().muted,
                            Align::Max,
                        );
                    }
                }
                if !plan.extra_files.is_empty() {
                    let (hrow, _) = kit::row(ui, 28.0, Sense::hover());
                    kit::text(
                        ui,
                        rect(hrow.left() + 24.0, hrow.top(), hrow.width() - 48.0, 28.0),
                        &format!("Leftover files to remove ({})", plan.extra_files.len()),
                        Font::Semi.id(12.0),
                        kit::colors().danger,
                        Align::Min,
                    );
                    for extra in plan.extra_files.iter().take(40) {
                        let (frow, _) = kit::row(ui, 22.0, Sense::hover());
                        if !ui.is_rect_visible(frow) {
                            continue;
                        }
                        kit::text(
                            ui,
                            rect(frow.left() + 34.0, frow.top(), frow.width() - 130.0, 22.0),
                            &format!("- {}", extra.relative_path),
                            Font::Mono.id(10.5),
                            kit::colors().danger,
                            Align::Min,
                        );
                        kit::text(
                            ui,
                            kit::inset_right(frow, 24.0, 88.0, 22.0),
                            &kit::bytes(extra.size),
                            Font::Regular.id(10.5),
                            kit::colors().muted,
                            Align::Max,
                        );
                    }
                }
            });
            answer = buttons(
                ui,
                area,
                kit::button(&format!(
                    "Download Update ({})",
                    kit::bytes(plan.download_bytes)
                ))
                .primary(),
                !plan.operations.is_empty() && !self.repositories.working_on(&id),
                None,
            );
        });
        match answer {
            Answer::Accept => {
                self.enqueue(id, Task::Update);
                None
            }
            Answer::Cancel => None,
            Answer::Open => (!closed).then_some(Dialog::SyncPlan(id)),
        }
    }

    pub(super) fn leftovers_dialog(&mut self, ctx: &egui::Context, id: String) -> Option<Dialog> {
        let saved = self.repositories.saved.iter().find(|item| item.id == id)?;
        let files = &self
            .repositories
            .details
            .get(&id)?
            .plan
            .as_ref()?
            .extra_files;
        let mut answer = Answer::Open;
        let height = kit::dialog_height(158.0, 30.0 * files.len() as f32, 460.0);
        let closed = kit::modal(ctx, "leftovers", vec2(640.0, height), |ui, area| {
            let total = files.iter().map(|file| file.size).sum();
            let title = format!(
                "{}  ·  {}",
                kit::count(files.len(), "leftover file"),
                kit::bytes(total)
            );
            let y = title_row(ui, area, &title);
            kit::paragraph(
                ui,
                rect(area.left() + 24.0, y - 10.0, area.width() - 48.0, 34.0),
                &format!(
                    "{} does not have these. Updates normally delete them, so first move any you added yourself to another folder. Deleting can't be undone.",
                    saved.name
                ),
                kit::colors().secondary,
            );
            let list = Rect::from_min_max(
                pos2(area.left(), y + 34.0),
                pos2(area.right(), area.bottom() - 60.0),
            );
            kit::scroll(ui, list, "leftover-list", |ui| {
                for file in files {
                    let (row, _) = kit::row(ui, 30.0, Sense::hover());
                    if !ui.is_rect_visible(row) {
                        continue;
                    }
                    kit::text(
                        ui,
                        Rect::from_min_max(
                            pos2(row.left() + 24.0, row.top()),
                            pos2(row.right() - 110.0, row.bottom()),
                        ),
                        &file.relative_path,
                        Font::Mono.id(11.0),
                        kit::colors().text,
                        Align::Min,
                    );
                    kit::text(
                        ui,
                        kit::inset_right(row, 24.0, 80.0, 30.0),
                        &kit::bytes(file.size),
                        Font::Regular.id(11.0),
                        kit::colors().muted,
                        Align::Max,
                    );
                }
            });
            answer = buttons(
                ui,
                area,
                kit::button("Delete All").danger(),
                !files.is_empty(),
                None,
            );
        });
        match answer {
            Answer::Accept => {
                let (worker, files) = (self.worker.clone(), files.clone());
                let destination = PathBuf::from(&saved.destination);
                std::thread::spawn(move || {
                    let result = repository::remove_extra_files(&destination, &files)
                        .map_err(|error| error.to_string());
                    worker.send(super::Event::Repository(Event::Cleaned(id, result)));
                });
                None
            }
            Answer::Cancel => None,
            Answer::Open => (!closed).then_some(Dialog::Leftovers(id)),
        }
    }

    fn repository_menu(
        &mut self,
        ui: &mut Ui,
        saved: &SavedRepository,
        modsets: &[String],
        optional_addons: &[String],
        working: bool,
    ) {
        if ui
            .button("Verify all files")
            .on_hover_text("Hashes every file again, also unchanged ones")
            .clicked()
        {
            self.enqueue(saved.id.clone(), Task::Check { full: true });
        }
        if !optional_addons.is_empty() {
            ui.add_enabled_ui(!working, |ui| {
                let enabled_count = optional_addons
                    .iter()
                    .filter(|opt| {
                        saved
                            .swifty_optionals
                            .iter()
                            .any(|item| item.eq_ignore_ascii_case(opt))
                    })
                    .count();
                ui.menu_button(
                    format!("Optional mods ({enabled_count}/{})", optional_addons.len()),
                    |ui| {
                        kit::style_menu(ui);
                        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
                        for opt in optional_addons {
                            let mut enabled = saved
                                .swifty_optionals
                                .iter()
                                .any(|item| item.eq_ignore_ascii_case(opt));
                            if ui.checkbox(&mut enabled, opt).changed() {
                                let mut next = saved.swifty_optionals.clone();
                                next.retain(|item| !item.eq_ignore_ascii_case(opt));
                                if enabled {
                                    next.push(opt.clone());
                                }
                                match repository_store::set_swifty_optionals(&saved.id, next) {
                                    Ok(list) => {
                                        self.repositories.saved = list;
                                        if let Some(detail) =
                                            self.repositories.details.get_mut(&saved.id)
                                        {
                                            detail.plan = None;
                                        }
                                        self.enqueue(saved.id.clone(), Task::Check { full: false });
                                    }
                                    Err(error) => self.report(Err(error)),
                                }
                            }
                        }
                    },
                );
            });
        }
        ui.add_enabled_ui(!working, |ui| {
            ui.menu_button("Content to sync", |ui| {
                kit::style_menu(ui);
                ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
                let labels = std::iter::once("All addons")
                    .chain(modsets.iter().map(String::as_str))
                    .chain(
                        modsets
                            .is_empty()
                            .then_some("Check the repository to load its modsets"),
                    );
                ui.set_min_width(super::addons::submenu_width(ui, labels));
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
        if ui
            .add_enabled(!working, egui::Button::new("Change download folder"))
            .on_hover_text("Downloaded mods stay in the old folder")
            .clicked()
        {
            let target = FolderTarget::Destination(saved.id.clone());
            self.pick_folder(target, "Select the download folder");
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
        kit::fill(ui, pane, kit::colors().surface);
        let (left, top, width) = (pane.left() + 20.0, pane.top(), pane.width() - 40.0);
        let header = rect(left, top, width, 44.0);
        kit::heading(ui, header, "SYNC ACTIVITY & QUEUE");
        kit::caption(
            ui,
            header,
            &format!(
                "{}  ·  {}",
                kit::count(self.repositories.saved.len(), "repository"),
                if self.repositories.busy() {
                    format!("{} queued", self.repositories.queue.len())
                } else {
                    "Nothing running".into()
                }
            ),
            Align::Max,
        );
        let Some(job) = &mut self.repositories.job else {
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
        let mut width = width;
        if let (Some(speed), Progress::Sync(item)) = (&mut job.speed, &job.progress) {
            // Also when nothing arrives, so a stall shows as one.
            speed.sample(item.downloaded_bytes);
            ui.ctx().request_repaint_after(Speed::INTERVAL);
            let chart = rect(pane.right() - 300.0, top + 48.0, 280.0, 58.0);
            width -= 304.0;
            let line = rect(chart.left(), chart.top(), chart.width(), 20.0);
            let label = speed.label();
            ui.interact(line, ui.id().with("speed"), Sense::hover())
                .on_hover_text("Download speed")
                .widget_info(|| {
                    egui::WidgetInfo::labeled(egui::WidgetType::Label, true, "Download speed")
                });
            kit::text(
                ui,
                line,
                &label,
                Font::Bold.id(15.0),
                kit::colors().accent,
                Align::Min,
            );
            let rest = item.total_bytes.saturating_sub(item.downloaded_bytes);
            if let Some(left) = speed.time_left(rest).filter(|_| !job.paused) {
                kit::text(
                    ui,
                    line,
                    &left,
                    Font::Medium.id(11.5),
                    kit::colors().secondary,
                    Align::Max,
                );
            }
            let bars = Rect::from_min_max(pos2(chart.left(), chart.top() + 24.0), chart.max);
            kit::bars(ui, bars, speed.samples.iter().copied());
        }
        let line = rect(left, top + 58.0, width, 24.0);
        let is_swifty = self
            .repositories
            .saved
            .iter()
            .find(|saved| saved.id == job.repository)
            .is_some_and(|saved| {
                is_swifty_repo(
                    saved,
                    self.repositories
                        .details
                        .get(&saved.id)
                        .and_then(|detail| detail.snapshot.as_ref()),
                )
            });
        kit::icon(
            ui,
            kit::inset(line, 0.0, 22.0, 22.0),
            if is_swifty { "swifty" } else { "arma3sync" },
            kit::colors().accent,
        );
        kit::text(
            ui,
            Rect::from_min_max(
                pos2(line.left() + 34.0, line.top()),
                pos2(line.right() - 260.0, line.bottom()),
            ),
            &format!("{name}  —  {title}"),
            Font::Medium.id(12.5),
            kit::colors().text,
            Align::Min,
        );
        kit::text(
            ui,
            line,
            &amount,
            Font::Regular.id(11.5),
            kit::colors().secondary,
            Align::Max,
        );
        kit::progress(ui, rect(left, top + 96.0, width, 6.0), fraction);
        kit::text(
            ui,
            rect(left, top + 118.0, pane.width() - 260.0, 24.0),
            if job.paused { "Paused" } else { &note },
            Font::Regular.id(11.0),
            kit::colors().muted,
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

/// Resolves the chosen content against the server and compares local files
/// from a single metadata fetch.
fn check(
    saved: &SavedRepository,
    full: bool,
    control: Arc<SyncControl>,
    send: impl Fn(Event) + Clone + Send + 'static,
) -> Result<SyncPlan, String> {
    let id = saved.id.clone();
    let modset = saved.modset.clone();
    let optionals = saved.swifty_optionals.clone();
    let progress_send = send.clone();
    let progress_id = id.clone();
    let (snapshot, plan) = block_on(repository::inspect_and_plan(
        &saved.autoconfig_url,
        PathBuf::from(&saved.destination),
        full,
        control,
        move |snapshot| content(snapshot, modset.as_deref(), &optionals),
        move |progress| progress_send(Event::Checking(progress_id.clone(), progress)),
    ))?;
    send(Event::Inspected(id, Ok(Box::new(snapshot))));
    Ok(plan)
}

/// Addon folders to sync. DLC entries in a modset are not repository files.
fn content(
    snapshot: &RepositorySnapshot,
    modset: Option<&str>,
    swifty_optionals: &[String],
) -> Result<Vec<String>, String> {
    let names = match modset {
        Some(name) => snapshot
            .published_modsets
            .iter()
            .find(|modset| modset.name == name)
            .ok_or_else(|| format!("the repository no longer publishes the modset {name}"))?
            .addons
            .clone(),
        None if !snapshot.optional_addons.is_empty() => snapshot
            .addons
            .iter()
            .filter(|addon| !addon.duplicate_name)
            .filter(|addon| {
                let is_optional = snapshot
                    .optional_addons
                    .iter()
                    .any(|opt| opt.eq_ignore_ascii_case(&addon.name));
                !is_optional
                    || swifty_optionals
                        .iter()
                        .any(|picked| picked.eq_ignore_ascii_case(&addon.name))
            })
            .map(|addon| addon.name.clone())
            .collect(),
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
    crate::runtime()
        .block_on(task)
        .map_err(|error| error.to_string())
}

/// A stable badge per repository; arma3sync publishes no artwork.
fn is_swifty_repo(saved: &SavedRepository, snapshot: Option<&RepositorySnapshot>) -> bool {
    if let Some(snapshot) = snapshot {
        return snapshot.repository.protocol.starts_with("SWIFTY");
    }
    let lower = saved.autoconfig_url.to_ascii_lowercase();
    lower.ends_with("/repo.json") || lower.contains("swifty")
}
/// Points addon groups at `destination` where they mean addons of `old`, which
/// has the addons in `names`, if that is known. Returns the new addon IDs by
/// their old ones, and the groups that changed.
fn move_groups(
    groups: &mut [AddonGroup],
    old: &SavedRepository,
    destination: &str,
    names: Option<HashSet<String>>,
    shared: bool,
) -> (HashMap<String, String>, HashSet<String>) {
    let target = |addon: &str| {
        let path = Path::new(addon.strip_prefix("path:")?);
        let name = path.file_name()?;
        let ours = names
            .as_ref()
            .is_none_or(|names| names.contains(&name.to_string_lossy().to_lowercase()));
        (ours && path.starts_with(&old.destination))
            .then(|| format!("path:{}", Path::new(destination).join(name).display()))
    };
    let (mut moved, mut changed) = (HashMap::new(), HashSet::new());
    for group in groups {
        let linked = group
            .source
            .as_ref()
            .is_some_and(|source| source.repository_id == old.id);
        if !linked && (shared || names.is_none()) {
            continue;
        }
        for addon in &mut group.addon_ids {
            if let Some(target) = target(addon) {
                moved.insert(std::mem::replace(addon, target.clone()), target);
                changed.insert(group.id.clone());
            }
        }
    }
    (moved, changed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn groups_follow_a_repository_to_another_folder() {
        use crate::launch_selection::LaunchSelection;

        let root = std::env::temp_dir();
        let id =
            |folder: &str, addon: &str| format!("path:{}", root.join(folder).join(addon).display());
        let old = SavedRepository {
            id: "unit".into(),
            name: "Unit".into(),
            autoconfig_url: String::new(),
            destination: root.join("old").display().to_string(),
            modset: None,
            swifty_optionals: Vec::new(),
        };
        let group = |name: &str, linked: bool, addon_ids: Vec<String>| AddonGroup {
            id: name.into(),
            name: name.into(),
            addon_ids,
            source: linked.then(|| GroupSource {
                repository_id: "unit".into(),
                modset_name: "Main".into(),
            }),
        };
        let before = vec![
            group(
                "linked",
                true,
                vec![id("old", "Core/@ACE"), "dlc:gm".into()],
            ),
            group(
                "own",
                false,
                vec![id("old", "Core/@ACE"), id("old", "@mine")],
            ),
        ];
        let new = root.join("new").display().to_string();
        let names = || Some(HashSet::from(["@ace".to_owned()]));

        let mut groups = before.clone();
        move_groups(&mut groups, &old, &new, names(), false);
        assert_eq!(groups[0].addon_ids, [id("new", "@ACE"), "dlc:gm".into()]);
        assert_eq!(groups[1].addon_ids, [id("new", "@ACE"), id("old", "@mine")]);

        let mut groups = before.clone();
        let (moved, changed) = move_groups(&mut groups, &old, &new, names(), true);
        assert_eq!(groups[0].addon_ids[0], id("new", "@ACE"));
        assert_eq!(
            groups[1].addon_ids, before[1].addon_ids,
            "may be the other's"
        );

        let old_id = before[0].addon_ids[0].clone();
        let mut selection = LaunchSelection {
            load_order: vec![id("old", "@mine"), old_id.clone()],
            disabled: ["linked", "own"]
                .map(|group| (group.to_owned(), vec![old_id.clone()]))
                .into(),
            ..LaunchSelection::default()
        };
        selection.move_addons(&moved, &changed, &HashSet::from([old_id.clone()]));
        assert_eq!(
            selection.load_order,
            [id("old", "@mine"), id("new", "@ACE"), old_id.clone()]
        );
        assert_eq!(selection.disabled["linked"], [id("new", "@ACE")]);
        assert_eq!(selection.disabled["own"], [old_id]);
    }
}
