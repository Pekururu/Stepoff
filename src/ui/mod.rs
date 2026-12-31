mod addons;
mod dialogs;
mod external_apps;
mod flags;
mod import;
mod kit;
mod launcher;
mod online;
mod options;
mod presets;
mod profiles;
mod repositories;
mod settings;
#[cfg(windows)]
pub mod setup;
mod trail;
mod welcome;

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver, Sender},
    time::{Duration, Instant},
};

use eframe::egui::{self, Align, Key, Modifiers, Rect, Sense, Ui, ViewportCommand, pos2};

use crate::{
    addon_groups::{self, AddonGroup},
    dlc::{self, DlcDetection},
    game_launch,
    launch_selection::{self, LaunchSelection},
    launcher_options::{self, SavedServer},
    launcher_profiles::{self, LauncherProfiles},
    look::Look,
    missions::{self, LocalMission},
    model::{LaunchAddonInput, LaunchAddonKind, LauncherEnvironment, LauncherOptionsView},
    server_query::{self, CompatibilityReport, ServerStatus},
    sources::{self, AddonSource, DiscoveredAddon},
    steam::ArmaInstallation,
    updates::{self, PreparedUpdate, Update},
};
use kit::{Font, rect};

#[cfg(target_os = "linux")]
const EXTERNAL_APPS: &str = "TeamSpeak, radio plugins, and system checks";
#[cfg(not(target_os = "linux"))]
const EXTERNAL_APPS: &str = "TeamSpeak and TFAR / ACRE2 / TRE radio plugin guards";

#[derive(Clone, Copy, PartialEq)]
enum Screen {
    Addons,
    AddonOptions,
    LauncherOptions,
    Online,
    ExternalApps,
    Repositories,
}

impl Screen {
    /// Label, tab width in the design, search icon and description.
    const ALL: &'static [(Self, &'static str, f32, &'static str, &'static str)] = &[
        (
            Self::Addons,
            "Addons",
            70.0,
            "tree-view",
            "Manage available addons, DLCs, and active mod groups",
        ),
        (
            Self::AddonOptions,
            "Addon Options",
            108.0,
            "settings",
            "Configure search directories and -mod= load order priority",
        ),
        (
            Self::LauncherOptions,
            "Launcher Options",
            124.0,
            "terminal",
            "Startup flags and command preview",
        ),
        (
            Self::Online,
            "Online",
            66.0,
            "server",
            "Favorite servers and direct join",
        ),
        (
            Self::ExternalApps,
            "External Apps",
            106.0,
            "external-link",
            EXTERNAL_APPS,
        ),
        (
            Self::Repositories,
            "Repositories",
            98.0,
            "repo-cloud",
            "Sync mods and check for updates",
        ),
    ];
}

/// Size and version of an addon or DLC folder, measured in the background.
#[derive(Clone, Default)]
struct Measure {
    size: u64,
    version: Option<String>,
}

struct Scan {
    catalog: Vec<DiscoveredAddon>,
    sources: Vec<AddonSource>,
    dlc: DlcDetection,
    blocker: Option<String>,
    /// Where Arma 3 is, also when something else keeps it from starting.
    game: Option<String>,
    installation: Option<ArmaInstallation>,
    missions: Vec<LocalMission>,
}

enum FolderTarget {
    Game,
    Source,
    /// For the form that adds a repository.
    Repository,
    /// For a saved repository, by ID.
    Destination(String),
    Arma3Sync,
}

enum Event {
    Scanned(u64, Box<Result<Scan, String>>),
    Environment(Box<LauncherEnvironment>, Vec<String>),
    Missions(u64, Vec<LocalMission>),
    Arma3Sync(PathBuf),
    MeasuredBatch(u64, Vec<(String, Measure)>),
    MeasureDone(u64),
    Launching(game_launch::LaunchStep),
    LaunchChecked(CompatibilityReport),
    Launched(Result<(), String>),
    Update(Update),
    /// The staged update, ready to apply and launch.
    Updated(Result<PreparedUpdate, String>),
    Folder(FolderTarget, Option<PathBuf>),
    Repository(repositories::Event),
    Preset(presets::Event),
    WorkshopCollection(Result<crate::preset::Preset, String>),
    BundleImported(Result<String, String>),
    ConfigRestored(Result<usize, String>),
    Server(String, Result<ServerStatus, String>),
    ServerPlayers(String, Result<Vec<server_query::ServerPlayer>, String>),
    ServerCompatibility(String, CompatibilityReport),
    ExternalApps(external_apps::Event),
    ExternalAppsRunning(bool),
    Notice(Result<String, String>),
}

#[derive(Clone)]
struct Worker {
    sender: Sender<Event>,
    context: egui::Context,
}

impl Worker {
    fn send(&self, event: Event) {
        let _ = self.sender.send(event);
        self.context.request_repaint();
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum NoticeKind {
    Info,
    Warning,
    Error,
}

struct Notice {
    message: String,
    kind: NoticeKind,
    since: Instant,
}

pub struct App {
    worker: Worker,
    receiver: Receiver<Event>,
    screen: Screen,
    notice: Option<Notice>,
    /// Set when saved settings could not be read. Writing then would replace
    /// the user's file with defaults, so saving stays off.
    config_error: Option<String>,

    groups: Vec<AddonGroup>,
    selection: LaunchSelection,
    profiles: LauncherProfiles,
    /// Effective load order, rebuilt whenever groups or selection change.
    modline: Vec<String>,
    options: LauncherOptionsView,
    extra_arguments: String,
    allocators: Vec<String>,

    generation: u64,
    mission_generation: u64,
    catalog_version: u64,
    measures_version: u64,
    scanning: bool,
    measuring: bool,
    blocker: Option<String>,
    /// Where Arma 3 is, also when something else keeps it from starting.
    game: Option<String>,
    installation: Option<ArmaInstallation>,
    missions: Vec<LocalMission>,
    catalog: Vec<DiscoveredAddon>,
    by_id: HashMap<String, usize>,
    sources: Vec<AddonSource>,
    dlc: DlcDetection,
    measures: HashMap<String, Measure>,
    cached_preview: Option<String>,

    addons: addons::State,
    addon_options: options::State,
    online: online::State,
    repositories: repositories::State,
    external_apps: external_apps::State,
    dialog: Option<dialogs::Dialog>,
    palette: Option<dialogs::Palette>,
    launch: Option<dialogs::Launch>,
    trail: Option<trail::Trail>,
    #[cfg(any(windows, target_os = "linux"))]
    painted: Instant,
    /// First start, and its explanation was not skipped.
    welcome: bool,
    /// Where Arma3Sync keeps its settings, once found.
    arma3sync: Option<PathBuf>,
    look: Look,
    /// A newer Stepoff, and whether it is being downloaded.
    update: Option<Update>,
    updating: bool,
    instance: Option<crate::single_instance::PrimaryInstance>,
    pending_open_file: Option<PathBuf>,
    pending_auto_launch: bool,
    window_geometry: crate::window_state::WindowState,
    window_dirty_since: Option<Instant>,
}

impl App {
    pub fn new(ctx: &egui::Context) -> Self {
        Self::new_with_startup(ctx, None, crate::cli::StartupRequest::default())
    }

    pub fn new_with_startup(
        ctx: &egui::Context,
        instance: Option<crate::single_instance::PrimaryInstance>,
        startup: crate::cli::StartupRequest,
    ) -> Self {
        kit::install(ctx);
        let mut errors = Vec::new();
        let groups = load(addon_groups::list(), &mut errors);
        let selection = load(launch_selection::load(), &mut errors);
        let profiles = load(launcher_profiles::load(), &mut errors);
        let settings = load(launcher_options::load(), &mut errors);
        let saved_repositories = load(crate::repository_store::list(), &mut errors);
        let look = load(crate::look::load(), &mut errors);
        crate::i18n::set_language(&settings.language);
        kit::apply_look(ctx, &look);
        let window_geometry = crate::window_state::load();
        let (sender, receiver) = mpsc::channel();
        let config_error = (!errors.is_empty()).then(|| errors.join(" · "));
        let check_on_start = settings.check_repositories_on_start;
        let mut app = Self {
            worker: Worker {
                sender,
                context: ctx.clone(),
            },
            receiver,
            screen: Screen::Addons,
            notice: None,
            modline: selection.modline(&groups),
            groups,
            selection,
            profiles,
            extra_arguments: launcher::join_arguments(&settings.extra_arguments),
            options: LauncherOptionsView {
                settings,
                environment: LauncherEnvironment {
                    game_directory: None,
                    executable: None,
                    prefix_directory: None,
                    selected_proton: None,
                    profiles: Vec::new(),
                },
                arguments: Vec::new(),
                command_preview: String::new(),
            },
            allocators: Vec::new(),
            generation: 0,
            mission_generation: 0,
            catalog_version: 0,
            measures_version: 0,
            scanning: false,
            measuring: false,
            blocker: None,
            game: None,
            installation: None,
            missions: Vec::new(),
            catalog: Vec::new(),
            by_id: HashMap::new(),
            sources: Vec::new(),
            dlc: DlcDetection {
                game_directory: None,
                manifest_path: None,
                dlcs: Vec::new(),
            },
            measures: HashMap::new(),
            cached_preview: None,
            addons: Default::default(),
            addon_options: Default::default(),
            online: Default::default(),
            repositories: repositories::State::new(saved_repositories),
            external_apps: Default::default(),
            dialog: None,
            palette: None,
            launch: None,
            trail: None,
            #[cfg(any(windows, target_os = "linux"))]
            painted: Instant::now(),
            welcome: false,
            arma3sync: None,
            look,
            update: None,
            updating: false,
            instance,
            pending_open_file: startup.open_file,
            pending_auto_launch: startup.auto_launch,
            window_geometry,
            window_dirty_since: None,
            config_error,
        };
        for group in &app.groups {
            if app.selection.is_active(group) {
                app.addons.open_groups.insert(group.id.clone());
            }
        }
        if let Some(error) = app.config_error.clone() {
            app.report(Err(format!("Settings not loaded, saving is off: {error}")));
        }
        match welcome::start() {
            welcome::Start::First => {
                app.welcome = true;
                if let Err(error) = sources::plan_workshop() {
                    app.report(Err(error));
                }
                // Looks at every drive, and one may have to spin up first.
                let worker = app.worker.clone();
                std::thread::spawn(move || {
                    if let Some(folder) = crate::arma3sync::find() {
                        worker.send(Event::Arma3Sync(folder));
                    }
                });
            }
            welcome::Start::Updated => app.dialog = Some(dialogs::Dialog::News),
            welcome::Start::Usual => {}
        }
        if let Some(profile_name) = startup.profile {
            if let Some(found) = app
                .profiles
                .profiles
                .iter()
                .find(|p| p.name.eq_ignore_ascii_case(&profile_name))
                .map(|p| p.id.clone())
            {
                app.switch_profile(&found);
            } else {
                app.report(Err(format!("Launcher profile '{profile_name}' not found")));
            }
        }
        app.scan();
        if check_on_start || startup.sync_all {
            app.check_all();
        }
        if app.options.settings.check_for_updates
            && let Some(address) = updates::address()
        {
            let worker = app.worker.clone();
            std::thread::spawn(move || {
                // Without a connection there is simply nothing to offer.
                if let Ok(Some(update)) = updates::find(&address) {
                    worker.send(Event::Update(update));
                }
            });
        }
        app
    }

    fn report(&mut self, result: Result<String, String>) {
        let kind = if result.is_err() {
            NoticeKind::Error
        } else {
            NoticeKind::Info
        };
        self.notice = Some(Notice {
            message: result.unwrap_or_else(|error| error),
            kind,
            since: Instant::now(),
        });
    }

    fn report_warning(&mut self, message: String) {
        self.notice = Some(Notice {
            message,
            kind: NoticeKind::Warning,
            since: Instant::now(),
        });
    }

    fn may_save(&mut self) -> bool {
        if let Some(error) = self.config_error.clone() {
            self.report(Err(format!("Not saved, fix this first: {error}")));
            return false;
        }
        true
    }

    fn save_groups(&mut self, groups: Vec<AddonGroup>) {
        if !self.may_save() {
            return;
        }
        match addon_groups::save(groups) {
            Ok(groups) => {
                self.groups = groups;
                self.modline = self.selection.modline(&self.groups);
                self.online.clear_compatibility();
                self.invalidate_command_preview();
            }
            Err(error) => self.report(Err(error)),
        }
    }

    fn save_selection(&mut self, selection: LaunchSelection) {
        if !self.may_save() {
            return;
        }
        match launch_selection::save(selection) {
            Ok(selection) => {
                self.selection = selection;
                self.modline = self.selection.modline(&self.groups);
                self.online.clear_compatibility();
                self.invalidate_command_preview();
            }
            Err(error) => self.report(Err(error)),
        }
    }

    fn save_settings(&mut self, settings: launcher_options::LauncherSettings) {
        if !self.may_save() {
            return;
        }
        match launcher_options::store(&settings) {
            Ok(()) => {
                self.options.settings = settings;
                self.invalidate_command_preview();
            }
            Err(error) => self.report(Err(error)),
        }
    }

    pub(super) fn invalidate_command_preview(&mut self) {
        self.cached_preview = None;
    }

    pub(super) fn cached_command_preview(&mut self) -> &str {
        if self.cached_preview.is_none() {
            self.cached_preview = Some(self.command_preview());
        }
        self.cached_preview.as_deref().unwrap_or_default()
    }

    /// Rescans sources, DLC and the game install, reusing cached folder sizes
    /// for unchanged mods.
    fn scan(&mut self) {
        self.scan_with(true);
    }

    /// Rescans and re-measures every addon folder from disk, refreshing the cache.
    pub(super) fn scan_fresh(&mut self) {
        self.scan_with(false);
    }

    fn scan_with(&mut self, use_cache: bool) {
        self.generation += 1;
        self.mission_generation += 1;
        self.scanning = true;
        self.measuring = true;
        let generation = self.generation;
        let settings = self.options.settings.clone();
        let player_profile = self.selection.player_profile.clone();
        let include_mp = settings.include_mp_missions;
        let worker = self.worker.clone();
        std::thread::spawn(move || {
            // Discover Arma/Steam once and reuse across environment, Workshop,
            // DLC, missions, and readiness checks instead of repeating registry/VDF scans.
            let installation = crate::steam::discover_arma();
            // Finding player profiles walks Arma's profile folders; run it in
            // parallel so the addon lists do not wait for it.
            let env_worker = worker.clone();
            let env_installation = installation.clone();
            std::thread::spawn(move || {
                if let Ok(view) =
                    launcher_options::preview_with(settings, env_installation.as_ref())
                {
                    let allocators = view
                        .environment
                        .game_directory
                        .as_deref()
                        .map(launcher_options::allocators)
                        .unwrap_or_default();
                    env_worker.send(Event::Environment(Box::new(view.environment), allocators));
                }
            });

            let result = (|| {
                // The lists should not wait for this to work.
                let _ = sources::connect_workshop_with(installation.as_ref());
                let (catalog, sources) = sources::scan()?;
                let missions = missions::discover(
                    installation.as_ref(),
                    player_profile.as_deref(),
                    include_mp,
                );
                Ok(Scan {
                    catalog,
                    sources,
                    dlc: dlc::detect_in(installation.as_ref()),
                    blocker: game_launch::ready_for(installation.as_ref()).err(),
                    game: installation
                        .as_ref()
                        .map(|arma| &arma.game_directory)
                        .filter(|folder| folder.join(game_launch::GAME).is_file())
                        .map(|folder| folder.to_string_lossy().into_owned()),
                    installation,
                    missions,
                })
            })();
            let folders = result
                .as_ref()
                .map(|scan: &Scan| {
                    scan.catalog
                        .iter()
                        .map(|addon| (addon.id.clone(), addon.path.clone()))
                        .chain(
                            scan.dlc
                                .dlcs
                                .iter()
                                .filter_map(|dlc| Some((dlc.id(), dlc.directory.clone()?))),
                        )
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            worker.send(Event::Scanned(generation, Box::new(result)));

            let mut cache = sources::MeasureCache::load();
            let mut cached_batch = Vec::new();
            let mut uncached = Vec::new();
            for (id, path) in folders {
                let stamp = sources::folder_stamp(Path::new(&path));
                if use_cache && let Some(found) = cache.lookup(&path, stamp.as_ref()) {
                    cached_batch.push((
                        id,
                        Measure {
                            size: found.size,
                            version: found.version,
                        },
                    ));
                } else {
                    uncached.push((id, path, stamp));
                }
            }
            if !cached_batch.is_empty() {
                worker.send(Event::MeasuredBatch(generation, cached_batch));
            }
            if !uncached.is_empty() {
                let cursor = std::sync::atomic::AtomicUsize::new(0);
                let pending = std::sync::Mutex::new((Vec::new(), Instant::now()));
                let measured_cache = std::sync::Mutex::new(Vec::with_capacity(uncached.len()));
                let workers = std::thread::available_parallelism()
                    .map(|count| count.get())
                    .unwrap_or(2)
                    .min(4)
                    .min(uncached.len());
                std::thread::scope(|scope| {
                    for _ in 0..workers {
                        scope.spawn(|| {
                            loop {
                                let index =
                                    cursor.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                                let Some((id, path, stamp)) = uncached.get(index) else {
                                    break;
                                };
                                let folder = Path::new(path);
                                let measured = sources::FolderMeasure {
                                    size: sources::folder_size(folder),
                                    version: sources::addon_version(folder),
                                };
                                let ui_measure = Measure {
                                    size: measured.size,
                                    version: measured.version.clone(),
                                };
                                if let Ok(mut entries) = measured_cache.lock() {
                                    entries.push((path.clone(), stamp.clone(), measured));
                                }
                                let flush = if let Ok(mut batch) = pending.lock() {
                                    batch.0.push((id.clone(), ui_measure));
                                    if batch.1.elapsed() >= Duration::from_millis(80) {
                                        batch.1 = Instant::now();
                                        Some(std::mem::take(&mut batch.0))
                                    } else {
                                        None
                                    }
                                } else {
                                    None
                                };
                                if let Some(batch) = flush {
                                    worker.send(Event::MeasuredBatch(generation, batch));
                                }
                            }
                        });
                    }
                });
                if let Ok(mut batch) = pending.lock()
                    && !batch.0.is_empty()
                {
                    worker.send(Event::MeasuredBatch(
                        generation,
                        std::mem::take(&mut batch.0),
                    ));
                }
                if let Ok(entries) = measured_cache.into_inner() {
                    for (path, stamp, measured) in entries {
                        cache.remember(&path, stamp, measured);
                    }
                }
                cache.save();
            }
            worker.send(Event::MeasureDone(generation));
        });
    }

    fn receive(&mut self) {
        while let Ok(event) = self.receiver.try_recv() {
            match event {
                Event::Scanned(generation, result) if generation == self.generation => {
                    self.scanning = false;
                    match *result {
                        Ok(scan) => {
                            self.by_id = scan
                                .catalog
                                .iter()
                                .enumerate()
                                .map(|(index, addon)| (addon.id.clone(), index))
                                .collect();
                            if self.catalog.is_empty() {
                                // First scan: start with the folders open.
                                self.addons.open_sources =
                                    scan.sources.iter().map(|item| item.id.clone()).collect();
                            }
                            self.catalog = scan.catalog;
                            self.sources = scan.sources;
                            self.dlc = scan.dlc;
                            self.blocker = scan.blocker;
                            self.game = scan.game;
                            self.installation = scan.installation;
                            self.missions = scan.missions;
                            self.catalog_version += 1;
                            self.relink_addons();
                            self.invalidate_command_preview();
                        }
                        Err(error) => self.report(Err(error)),
                    }
                }
                Event::Missions(generation, missions) if generation == self.mission_generation => {
                    self.missions = missions;
                }
                Event::Missions(..) => {}
                Event::MeasuredBatch(generation, batch) if generation == self.generation => {
                    for (id, measure) in batch {
                        self.measures.insert(id, measure);
                    }
                    self.measures_version += 1;
                }
                Event::MeasureDone(generation) if generation == self.generation => {
                    self.measuring = false;
                }
                Event::Scanned(..) | Event::MeasuredBatch(..) | Event::MeasureDone(_) => {}
                Event::Environment(environment, allocators) => {
                    self.options.environment = *environment;
                    self.allocators = allocators;
                    self.invalidate_command_preview();
                }
                Event::Arma3Sync(folder) => self.arma3sync = Some(folder),
                Event::Launching(step) => {
                    if let Some(launch) = &mut self.launch {
                        launch.step = step;
                    }
                }
                Event::LaunchChecked(report) => {
                    if let Some(server) = self.server() {
                        self.online
                            .set_compatibility(server.id.clone(), report.clone());
                    }
                    if report.has_issues() {
                        if let Some(launch) = &mut self.launch {
                            launch.checking_server = false;
                            launch.warning = Some(report);
                        }
                    } else if self.launch.is_some() {
                        self.launch_game(false);
                    }
                }
                Event::Launched(result) => {
                    let started = result.is_ok();
                    if let Some(launch) = &mut self.launch {
                        launch.finish(result);
                    } else if let Err(error) = result {
                        self.report(Err(error));
                    }
                    if started && self.options.settings.close_on_launch {
                        self.worker
                            .context
                            .send_viewport_cmd(ViewportCommand::Close);
                    }
                }
                Event::Update(update) => self.update = Some(update),
                Event::Updated(result) => {
                    self.updating = false;
                    if let Err(error) = result.and_then(|mut setup| self.run_setup(&mut setup)) {
                        self.report(Err(format!("Stepoff was not updated: {error}")));
                    }
                }
                Event::Folder(target, Some(path)) => {
                    let path = path.to_string_lossy().into_owned();
                    match target {
                        FolderTarget::Game => self.set_game_folder(Some(path)),
                        FolderTarget::Destination(id) => self.move_repository(&id, path),
                        FolderTarget::Arma3Sync => self.open_import(Some(Path::new(&path))),
                        FolderTarget::Source => self.change_sources(sources::add(&path)),
                        FolderTarget::Repository => {
                            if let Some(dialogs::Dialog::Repository(form)) = &mut self.dialog {
                                form.destination = path;
                            }
                        }
                    }
                }
                Event::Folder(_, None) => {}
                Event::Repository(event) => self.repository_event(event),
                Event::Preset(event) => self.preset_event(event),
                Event::WorkshopCollection(result) => {
                    if let Some(dialogs::Dialog::WorkshopCollection(form)) = &mut self.dialog {
                        form.busy = false;
                        match result {
                            Ok(preset) => {
                                self.dialog = None;
                                self.preset_event(presets::Event::Opened(Ok(preset)));
                            }
                            Err(error) => form.error = Some(error),
                        }
                    } else if let Ok(preset) = result {
                        self.preset_event(presets::Event::Opened(Ok(preset)));
                    }
                }
                Event::BundleImported(result) => {
                    self.reload_saved_state();
                    self.report(result);
                }
                Event::ConfigRestored(result) => match result {
                    Ok(count) => {
                        self.reload_saved_state();
                        self.report(Ok(format!(
                            "Restored {} from backup",
                            kit::count(count, "config file")
                        )));
                    }
                    Err(error) => self.report(Err(error)),
                },
                Event::Server(server, result) => self.online.set_status(server, result),
                Event::ServerPlayers(server, result) => self.online.set_players(server, result),
                Event::ServerCompatibility(server_id, report) => {
                    let message = report.summary();
                    let has_issues = report.has_issues();
                    self.online.set_compatibility(server_id, report);
                    if has_issues {
                        self.report_warning(message);
                    } else {
                        self.report(Ok(message));
                    }
                }
                Event::ExternalApps(event) => {
                    self.external_apps_event(event);
                    self.invalidate_command_preview();
                }
                Event::ExternalAppsRunning(running) => self.external_apps_running_event(running),
                Event::Notice(result) => self.report(result),
            }
        }
    }

    /// Why Stepoff cannot be closed for an update right now.
    fn update_blocker(&self) -> Option<&'static str> {
        if self.repositories.busy() {
            Some("Wait until the repositories are done")
        } else if self.launch.as_ref().is_some_and(dialogs::Launch::running) {
            Some("Wait until Arma 3 has started")
        } else {
            None
        }
    }

    fn start_update(&mut self, update: Update) {
        if !update.can_install_in_app() {
            let page = egui::OpenUrl::new_tab(update.page);
            self.worker.context.open_url(page);
            return;
        }
        self.updating = true;
        let worker = self.worker.clone();
        std::thread::spawn(move || {
            // Tests should not depend on what else is running.
            let playing =
                !cfg!(debug_assertions) && game_launch::process_running(game_launch::GAME);
            let result = if playing {
                Err("close Arma 3 first".into())
            } else {
                updates::download(&update, &std::env::temp_dir().join("stepoff-update"))
            };
            worker.send(Event::Updated(result));
        });
    }

    /// Applies the staged update, starts the installer or updated binary, and closes this window.
    fn run_setup(&self, setup: &mut PreparedUpdate) -> Result<(), String> {
        // Something may have started during the download.
        if let Some(blocker) = self.update_blocker() {
            return Err(blocker.to_lowercase());
        }
        setup.launch()?;
        self.worker
            .context
            .send_viewport_cmd(ViewportCommand::Close);
        Ok(())
    }

    /// `None` goes back to the installation Steam reports.
    fn set_game_folder(&mut self, folder: Option<String>) {
        if let Some(folder) = &folder
            && !Path::new(folder).join(game_launch::GAME).is_file()
        {
            let error = format!("That folder has no {}", game_launch::GAME);
            self.report(Err(error));
            return;
        }
        let mut settings = self.options.settings.clone();
        settings.game_directory = folder;
        self.save_settings(settings);
        self.scan();
    }

    fn pick_folder(&self, target: FolderTarget, title: &'static str) {
        let worker = self.worker.clone();
        std::thread::spawn(move || {
            let folder = rfd::FileDialog::new().set_title(title).pick_folder();
            worker.send(Event::Folder(target, folder));
        });
    }

    pub(super) fn open_path(&mut self, path: &Path) {
        if !path.exists() {
            self.report(Err(format!("Not found: {}", path.display())));
            return;
        }
        #[cfg(windows)]
        let program = "explorer.exe";
        #[cfg(not(windows))]
        let program = "xdg-open";
        match std::process::Command::new(program).arg(path).spawn() {
            Ok(mut child) => {
                std::thread::spawn(move || {
                    let _ = child.wait();
                });
            }
            Err(error) => self.report(Err(error.to_string())),
        }
    }

    fn addon(&self, id: &str) -> Option<&DiscoveredAddon> {
        self.by_id.get(id).map(|index| &self.catalog[*index])
    }

    fn dlc(&self, id: &str) -> Option<&dlc::DetectedDlc> {
        let handle = id.strip_prefix("dlc:")?;
        self.dlc.dlcs.iter().find(|dlc| dlc.handle == handle)
    }

    /// Display name for a catalog ID, also when the addon is gone.
    fn addon_label(&self, id: &str) -> String {
        if let Some(addon) = self.addon(id) {
            return addon_name(addon).to_owned();
        }
        if let Some(handle) = id.strip_prefix("dlc:") {
            return self
                .dlc(id)
                .map_or_else(|| handle.to_owned(), |dlc| dlc.name.clone());
        }
        let path = id.strip_prefix("path:").unwrap_or(id);
        path.rsplit(['/', '\\']).next().unwrap_or(path).to_owned()
    }

    fn is_missing(&self, id: &str) -> bool {
        !self.scanning
            && if id.starts_with("dlc:") {
                !self
                    .dlc(id)
                    .is_some_and(|dlc| matches!(dlc.status, dlc::DlcStatus::Installed))
            } else {
                !self.by_id.contains_key(id)
            }
    }

    fn size_label(&self, id: &str) -> String {
        match self.measures.get(id) {
            Some(measure) => kit::bytes(measure.size),
            None if self.measuring && !self.is_missing(id) => "…".into(),
            None => "—".into(),
        }
    }

    fn total_size<'a>(&self, ids: impl IntoIterator<Item = &'a String>) -> u64 {
        ids.into_iter()
            .filter_map(|id| self.measures.get(id))
            .map(|measure| measure.size)
            .sum()
    }

    /// Problems that would stop or degrade this load order.
    pub(super) fn conflicts(&self) -> Option<String> {
        self.conflicts_detail().map(|(label, _)| label)
    }

    pub(super) fn conflicts_detail(&self) -> Option<(String, String)> {
        let missing: Vec<&str> = self
            .modline
            .iter()
            .filter(|id| self.is_missing(id))
            .map(String::as_str)
            .collect();
        if !missing.is_empty() {
            let detail = format!(
                "Missing from disk ({}):\n{}",
                missing.len(),
                missing
                    .iter()
                    .take(10)
                    .map(|id| format!("• {}", id.strip_prefix("path:").unwrap_or(id)))
                    .collect::<Vec<_>>()
                    .join("\n")
            );
            return Some((format!("{} missing", missing.len()), detail));
        }

        let active: Vec<&DiscoveredAddon> = self
            .modline
            .iter()
            .filter_map(|id| self.addon(id))
            .collect();
        conflict_report(&active)
    }

    /// Creates or updates a `Server: <name>` addon group matching all locally
    /// installed mods/DLCs from a server's `A2S_RULES` report, activates it,
    /// and opens the Missing dialog for any non-ignored server mods not installed locally.
    pub(super) fn match_server_mods(
        &mut self,
        server_name: &str,
        report: &CompatibilityReport,
        ignored_mods: &[String],
    ) {
        if !self.may_save() || report.server_mods.is_empty() {
            return;
        }
        let mut ids: Vec<String> = Vec::new();
        let mut missing_items: Vec<(String, Option<String>)> = Vec::new();
        let mut ignored_count = 0usize;
        for server_mod in &report.server_mods {
            if server_mod.matches_ignored(ignored_mods) {
                ignored_count += 1;
                continue;
            }
            if server_mod.dlc {
                let installed = u32::try_from(server_mod.steam_id).ok().and_then(|app_id| {
                    self.dlc.dlcs.iter().find(|dlc| {
                        dlc.app_id == app_id && matches!(dlc.status, dlc::DlcStatus::Installed)
                    })
                });
                match installed {
                    Some(dlc) => {
                        let id = format!("dlc:{}", dlc.handle);
                        if !ids.contains(&id) {
                            ids.push(id);
                        }
                    }
                    None => {
                        let label = if server_mod.name.trim().is_empty() {
                            format!("Creator DLC ({})", server_mod.steam_id)
                        } else {
                            server_mod.name.trim().to_owned()
                        };
                        missing_items.push((label, server_mod.web_url()));
                    }
                }
            } else {
                let norm = server_mod
                    .name
                    .trim()
                    .trim_start_matches('@')
                    .to_ascii_lowercase();
                let found = self
                    .catalog
                    .iter()
                    .find(|addon| {
                        server_mod.steam_id > 0 && addon.workshop_id == Some(server_mod.steam_id)
                    })
                    .or_else(|| {
                        (!norm.is_empty()).then(|| {
                            self.catalog.iter().find(|addon| {
                                addon
                                    .name
                                    .trim()
                                    .trim_start_matches('@')
                                    .to_ascii_lowercase()
                                    == norm
                                    || addon
                                        .folder
                                        .trim()
                                        .trim_start_matches('@')
                                        .to_ascii_lowercase()
                                        == norm
                            })
                        })?
                    });
                match found {
                    Some(addon) => {
                        if !ids.contains(&addon.id) {
                            ids.push(addon.id.clone());
                        }
                    }
                    None => {
                        let label = if server_mod.name.trim().is_empty() {
                            format!("Workshop Mod {}", server_mod.steam_id)
                        } else {
                            server_mod.name.trim().to_owned()
                        };
                        missing_items.push((label, server_mod.web_url()));
                    }
                }
            }
        }
        if ids.is_empty() {
            self.report(Err(
                "None of the server's required mods are installed locally".into(),
            ));
        } else {
            let group_name = format!("Server: {server_name}");
            let mut groups = self.groups.clone();
            let group_id = if let Some(existing) = groups
                .iter_mut()
                .find(|g| g.name.eq_ignore_ascii_case(&group_name))
            {
                existing.addon_ids = ids;
                existing.id.clone()
            } else {
                let id = new_id("group");
                groups.push(AddonGroup {
                    id: id.clone(),
                    name: group_name.clone(),
                    addon_ids: ids,
                    source: None,
                });
                id
            };
            self.save_groups(groups);
            let mut selection = self.selection.clone();
            selection.active_group_ids = vec![group_id.clone()];
            selection.disabled.remove(&group_id);
            self.save_selection(selection);
            self.addons.open_groups.insert(group_id);
            self.report(Ok(format!(
                "Activated {group_name} ({} matched, {} missing)",
                report
                    .server_mods
                    .len()
                    .saturating_sub(ignored_count)
                    .saturating_sub(missing_items.len()),
                missing_items.len()
            )));
        }
        if !missing_items.is_empty() {
            self.dialog = Some(dialogs::Dialog::Missing(presets::Missing {
                group: server_name.to_owned(),
                items: missing_items,
            }));
        }
    }

    pub(super) fn launch_direct_connect(&mut self, direct: game_launch::DirectConnect) {
        self.launch = Some(dialogs::Launch::new(false));
        let addons = self.launch_inputs();
        let profile = self.selection.player_profile.clone();
        let worker = self.worker.clone();
        std::thread::spawn(move || {
            for (name, error) in crate::custom_apps::launch_auto_apps() {
                worker.send(Event::Notice(Err(format!(
                    "Could not start {name}: {error}"
                ))));
            }
            let on_step = |step| worker.send(Event::Launching(step));
            let result =
                game_launch::launch_with_direct(addons, None, Some(direct), None, profile, on_step)
                    .map(|_| ());
            worker.send(Event::Launched(result));
        });
    }

    /// Re-scans local Eden Editor missions for the active player profile off the UI thread.
    pub(super) fn refresh_missions(&mut self) {
        self.mission_generation += 1;
        let generation = self.mission_generation;
        let installation = self.installation.clone();
        let player_profile = self.selection.player_profile.clone();
        let include_mp = self.options.settings.include_mp_missions;
        let worker = self.worker.clone();
        std::thread::spawn(move || {
            let installation = installation.or_else(crate::steam::discover_arma);
            let found =
                missions::discover(installation.as_ref(), player_profile.as_deref(), include_mp);
            worker.send(Event::Missions(generation, found));
        });
    }

    fn server(&self) -> Option<&SavedServer> {
        let id = self.selection.selected_server_id.as_ref()?;
        self.options
            .settings
            .servers
            .iter()
            .find(|server| &server.id == id)
    }

    fn selected_mission(&self) -> Option<&LocalMission> {
        let path = self.selection.selected_mission.as_deref()?;
        self.missions
            .iter()
            .find(|mission| mission.path_string() == path)
    }

    pub(super) fn launch_target_subtitle(&self) -> String {
        if let Some(server) = self.server() {
            return server_label(server);
        }
        if let Some(mission) = self.selected_mission() {
            return mission.target_label();
        }
        if let Some(path) = self.selection.selected_mission.as_deref() {
            return missions::label_from_path(Path::new(path));
        }
        "To the main menu".into()
    }

    fn launch_inputs(&self) -> Vec<LaunchAddonInput> {
        self.modline
            .iter()
            .map(|id| match id.strip_prefix("dlc:") {
                Some(handle) => LaunchAddonInput {
                    kind: LaunchAddonKind::Dlc,
                    value: handle.into(),
                },
                None => LaunchAddonInput {
                    kind: LaunchAddonKind::Mod,
                    value: id.strip_prefix("path:").unwrap_or(id).into(),
                },
            })
            .collect()
    }

    fn command_preview(&self) -> String {
        let mut selection = self.selection.clone();
        selection.selected_server_id = self.server().map(|server| server.id.clone());
        game_launch::command_preview(&self.options, &self.launch_inputs(), &selection)
            .unwrap_or_else(|error| error)
    }

    fn active_dlc_app_ids(&self) -> Vec<u32> {
        self.modline
            .iter()
            .filter_map(|id| self.dlc(id).map(|dlc| dlc.app_id))
            .collect()
    }

    pub(super) fn check_server_compatibility(&mut self, server: &SavedServer) {
        self.online.start_compatibility(server.id.clone());
        let server_id = server.id.clone();
        let address = server.address.clone();
        let port = server.port;
        let ignored_mods = server.ignored_mods.clone();
        let active_addons: Vec<DiscoveredAddon> = self
            .modline
            .iter()
            .filter_map(|id| self.addon(id).cloned())
            .collect();
        let active_dlcs = self.active_dlc_app_ids();
        let pending_repos = self.repositories.pending_update_names();
        let worker = self.worker.clone();
        std::thread::spawn(move || {
            let refs: Vec<&DiscoveredAddon> = active_addons.iter().collect();
            let queried = server_query::query_rules(&address, port);
            let report = server_query::compare_mods_with_ignored(
                queried.as_ref().map_err(String::as_str),
                &refs,
                &active_dlcs,
                pending_repos,
                &ignored_mods,
            );
            worker.send(Event::ServerCompatibility(server_id, report));
        });
    }

    /// Re-evaluates a cached server compatibility report against the server's
    /// current `ignored_mods` without re-querying UDP.
    pub(super) fn recompute_server_compatibility(&mut self, server_id: &str) {
        let Some(Some(existing)) = self.online.compatibility(server_id).cloned() else {
            return;
        };
        if existing.query_error.is_some() {
            return;
        }
        let ignored_mods = self
            .options
            .settings
            .servers
            .iter()
            .find(|server| server.id == server_id)
            .map(|server| server.ignored_mods.clone())
            .unwrap_or_default();
        let rules = server_query::ServerRules {
            mods: existing.server_mods,
            truncated: existing.truncated,
        };
        let active_addons: Vec<&DiscoveredAddon> = self
            .modline
            .iter()
            .filter_map(|id| self.addon(id))
            .collect();
        let active_dlcs = self.active_dlc_app_ids();
        let refreshed = server_query::compare_mods_with_ignored(
            Ok(&rules),
            &active_addons,
            &active_dlcs,
            existing.pending_repo_updates,
            &ignored_mods,
        );
        self.online
            .set_compatibility(server_id.to_owned(), refreshed);
    }

    /// Adds a mod to a server's ignore list, persists settings, and refreshes
    /// its cached compatibility state immediately.
    pub(super) fn ignore_server_mod(&mut self, server_id: &str, mod_key: &str) {
        let mut settings = self.options.settings.clone();
        let Some(server) = settings
            .servers
            .iter_mut()
            .find(|server| server.id == server_id)
        else {
            return;
        };
        let server_name = server.name.clone();
        if !server.ignore_mod(mod_key) {
            return;
        }
        self.save_settings(settings);
        self.recompute_server_compatibility(server_id);
        self.report(Ok(format!("Ignored {mod_key} for {server_name}")));
    }

    fn start_game(&mut self) {
        // Record non-empty Additional Parameters into recent history on launch (#24).
        let joined_extra = launcher::join_arguments(&self.options.settings.extra_arguments);
        if !joined_extra.trim().is_empty()
            && self
                .options
                .settings
                .recent_extra_arguments
                .first()
                .map(String::as_str)
                != Some(joined_extra.trim())
        {
            let mut settings = self.options.settings.clone();
            settings.record_extra_arguments(&joined_extra);
            self.save_settings(settings);
        }
        self.launch_game(true);
    }

    pub(super) fn launch_game(&mut self, check_server: bool) {
        if check_server
            && self
                .launch
                .as_ref()
                .is_some_and(|launch| launch.running() || launch.warning.is_some())
        {
            return;
        }
        let selected_server = self.server().cloned();
        if check_server && let Some(server) = selected_server {
            self.launch = Some(dialogs::Launch::new(true));
            let address = server.address;
            let port = server.port;
            let ignored_mods = server.ignored_mods;
            let active_addons: Vec<DiscoveredAddon> = self
                .modline
                .iter()
                .filter_map(|id| self.addon(id).cloned())
                .collect();
            let active_dlcs = self.active_dlc_app_ids();
            let pending_repos = self.repositories.pending_update_names();
            let worker = self.worker.clone();
            std::thread::spawn(move || {
                let refs: Vec<&DiscoveredAddon> = active_addons.iter().collect();
                let queried = server_query::query_rules(&address, port);
                let report = server_query::compare_mods_with_ignored(
                    queried.as_ref().map_err(String::as_str),
                    &refs,
                    &active_dlcs,
                    pending_repos,
                    &ignored_mods,
                );
                worker.send(Event::LaunchChecked(report));
            });
            return;
        }

        self.launch = Some(dialogs::Launch::new(false));
        let addons = self.launch_inputs();
        let ts_url = selected_server
            .as_ref()
            .and_then(|server| server.teamspeak_url.clone());
        let server = selected_server.map(|server| server.id);
        let mission = server
            .is_none()
            .then(|| self.selection.selected_mission.clone())
            .flatten();
        let profile = self.selection.player_profile.clone();
        let launch_teamspeak = self.options.settings.launch_teamspeak_with_arma;
        let active_modline = self.modline.clone();
        let catalog = self.catalog.clone();
        let worker = self.worker.clone();
        std::thread::spawn(move || {
            let plugin_issues =
                crate::voice_plugins::active_plugin_issues(&active_modline, &catalog);
            if !plugin_issues.is_empty() {
                let names = plugin_issues
                    .iter()
                    .map(|plugin| plugin.kind.label())
                    .collect::<Vec<_>>()
                    .join(", ");
                worker.send(Event::Notice(Err(format!(
                    "{names} TeamSpeak plugin is missing or out of date — open External Apps to install it"
                ))));
            } else if launch_teamspeak {
                if let Err(error) = crate::voice_plugins::launch_if_installed_and_stopped_with_url(
                    ts_url.as_deref(),
                ) {
                    worker.send(Event::Notice(Err(format!(
                        "Could not start TeamSpeak: {error}"
                    ))));
                }
            } else {
                let voice_mods = crate::voice_plugins::active_voice_mods(&active_modline, &catalog);
                if !voice_mods.is_empty() && !crate::voice_plugins::teamspeak_running() {
                    let names = voice_mods
                        .iter()
                        .map(|kind| kind.label())
                        .collect::<Vec<_>>()
                        .join(", ");
                    let hint = if cfg!(target_os = "linux") {
                        format!(
                            "{names} active — start TeamSpeak from External Apps so it shares Arma's prefix"
                        )
                    } else {
                        format!("{names} active — start TeamSpeak from External Apps")
                    };
                    worker.send(Event::Notice(Ok(hint)));
                }
            }
            for (name, error) in crate::custom_apps::launch_auto_apps() {
                worker.send(Event::Notice(Err(format!(
                    "Could not start {name}: {error}"
                ))));
            }
            let on_step = |step| worker.send(Event::Launching(step));
            let result = game_launch::launch(addons, server, mission, profile, on_step).map(|_| ());
            worker.send(Event::Launched(result));
        });
    }

    fn top_bar(&mut self, ui: &mut Ui) {
        let full = ui.max_rect();
        let title_bar = rect(0.0, 0.0, full.width(), 52.0);
        let tab_bar = rect(0.0, 53.0, full.width(), 40.0);
        ui.painter()
            .rect_filled(title_bar, 0.0, kit::colors().surface);
        ui.painter()
            .rect_filled(tab_bar, 0.0, kit::colors().surface);
        let maximized = ui.input(|input| input.viewport().maximized.unwrap_or(false));
        let window_drag = |ui: &Ui, area, id: &str| {
            let drag = ui.interact(area, ui.id().with(id), Sense::click_and_drag());
            if drag.double_clicked() {
                ui.ctx()
                    .send_viewport_cmd(ViewportCommand::Maximized(!maximized));
            } else if drag.drag_started_by(egui::PointerButton::Primary) {
                ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag);
            }
        };
        window_drag(ui, title_bar, "titlebar");
        kit::icon(
            ui,
            rect(18.0, 10.0, 32.0, 32.0),
            "stepoff",
            kit::colors().text,
        );
        kit::tracked(
            ui,
            rect(58.0, 0.0, 140.0, 52.0),
            "STEPOFF",
            Font::Bold.id(12.5),
            kit::colors().text,
            Align::Min,
            1.4,
        );

        let right = full.width() - 1280.0;
        let min_left = 176.0;
        let max_right = (876.0 + right).max(min_left + 160.0);
        let search_width = 460.0_f32.min(max_right - min_left);
        let search_left =
            ((full.width() - search_width) * 0.5).clamp(min_left, max_right - search_width);
        let search = rect(search_left, 8.0, search_width, 36.0);
        kit::fill(ui, search, kit::colors().input);
        let response = ui
            .interact(search, ui.id().with("search"), Sense::click())
            .on_hover_cursor(egui::CursorIcon::Text);
        response.widget_info(|| {
            egui::WidgetInfo::labeled(egui::WidgetType::Button, true, "Open search")
        });
        kit::icon(
            ui,
            kit::inset(search, 10.0, 14.0, 14.0),
            "search",
            kit::colors().muted,
        );
        kit::text(
            ui,
            Rect::from_min_max(
                pos2(search.left() + 30.0, 8.0),
                pos2((search.right() - 54.0).max(search.left() + 30.0), 44.0),
            ),
            "Search addons, groups, servers, missions...",
            Font::Regular.id(11.5),
            kit::colors().muted,
            Align::Min,
        );
        kit::text(
            ui,
            kit::inset_right(search, 10.0, 38.0, 36.0),
            "Ctrl+K",
            Font::Medium.id(10.0),
            kit::colors().muted,
            Align::Max,
        );
        if response.clicked() {
            self.palette = Some(Default::default());
        }

        self.profile_menu(ui, rect(890.0 + right, 8.0, 150.0, 36.0));
        let tools = kit::icon_button("tools-wrench", "Tools")
            .show(ui, rect(1048.0 + right, 8.0, 34.0, 36.0));
        egui::Popup::menu(&tools).show(|ui| {
            kit::style_menu(ui);
            self.tools_menu(ui);
        });
        if kit::icon_button("settings", "Settings")
            .show(ui, rect(1086.0 + right, 8.0, 34.0, 36.0))
            .clicked()
        {
            self.open_settings(settings::SettingsTab::General);
        }
        let help =
            kit::icon_button("help-circle", "Help").show(ui, rect(1124.0 + right, 8.0, 34.0, 36.0));
        egui::Popup::menu(&help).show(|ui| {
            kit::style_menu(ui);
            ui.label(format!("Stepoff {}", env!("CARGO_PKG_VERSION")));
            if ui.button("What's new").clicked() {
                self.dialog = Some(dialogs::Dialog::News);
            }
            ui.separator();
            for (keys, action) in [
                ("Ctrl+K", "Search and jump"),
                ("Ctrl+,", "Settings"),
                ("F5", "Rescan addons"),
                ("Esc", "Close dialog"),
            ] {
                ui.label(format!("{keys}   {action}"));
            }
        });

        for (offset, name, label, command) in [
            (
                1180.0,
                "win-min",
                "Minimize",
                ViewportCommand::Minimized(true),
            ),
            (
                1214.0,
                "win-max",
                "Maximize",
                ViewportCommand::Maximized(!maximized),
            ),
            (1246.0, "win-close", "Close window", ViewportCommand::Close),
        ] {
            let area = rect(offset + right, 12.0, 28.0, 28.0);
            let response = ui.interact(area, ui.id().with(label), Sense::click());
            response
                .widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, label));
            if response.hovered() {
                let color = if label == "Close window" {
                    kit::colors().danger
                } else {
                    kit::colors().input
                };
                kit::fill(ui, area, color);
            }
            kit::icon(ui, area.shrink(8.0), name, kit::colors().secondary);
            if response.clicked() {
                ui.ctx().send_viewport_cmd(command);
            }
        }

        // Row 2: dedicated navigation tabs aligned with the content panels below.
        let updates = self.repositories.update_count();
        let mut x = 20.0;
        for &(screen, label, width, ..) in Screen::ALL {
            if kit::tab(
                ui,
                rect(x, 55.0, width, 36.0),
                label,
                None,
                self.screen == screen,
            ) {
                self.screen = screen;
            }
            if screen == Screen::Repositories && updates > 0 {
                let at = pos2(x + width - 7.0, 64.0);
                kit::dot(ui, at, 15.0, kit::colors().accent);
                kit::text(
                    ui,
                    Rect::from_center_size(at, egui::vec2(15.0, 15.0)),
                    &updates.min(9).to_string(),
                    Font::Bold.id(10.0),
                    kit::colors().on_accent,
                    Align::Center,
                );
            }
            x += width + 4.0;
        }
        let mut empty = tab_bar;
        empty.min.x = x;
        empty.max.x -= RESIZE_GRIP;
        window_drag(ui, empty, "tabbar_drag");
    }

    /// Arma player profile (`-name=`): saved ones plus those found on disk.
    fn profile_menu(&mut self, ui: &mut Ui, area: Rect) {
        let current = self.selection.player_profile.clone();
        let response = ui
            .interact(area, ui.id().with("profile"), Sense::click())
            .on_hover_text("Arma player profile used at launch");
        response.widget_info(|| {
            egui::WidgetInfo::labeled(egui::WidgetType::ComboBox, true, "Player profile")
        });
        kit::fill(ui, area, kit::colors().input);
        kit::icon(
            ui,
            kit::inset(area, 10.0, 14.0, 14.0),
            "user-profile",
            kit::colors().secondary,
        );
        kit::text(
            ui,
            kit::inset(area, 29.0, 96.0, 36.0),
            &format!("Player: {}", current.as_deref().unwrap_or("Default")),
            Font::Medium.id(11.5),
            kit::colors().text,
            Align::Min,
        );
        kit::icon(
            ui,
            kit::inset(area, 128.0, 12.0, 12.0),
            "chevron-down",
            kit::colors().secondary,
        );
        let mut picked = None;
        egui::Popup::menu(&response).show(|ui| {
            kit::style_menu(ui);
            ui.set_min_width(160.0);
            if ui
                .selectable_label(current.is_none(), "Default")
                .on_hover_text("Let Arma use its last profile")
                .clicked()
            {
                picked = Some(None);
            }
            for profile in self.players() {
                if ui
                    .selectable_label(current.as_ref() == Some(&profile), &profile)
                    .clicked()
                {
                    picked = Some(Some(profile));
                }
            }
        });
        if let Some(profile) = picked {
            self.remember_player(profile.as_deref());
            let mut selection = self.selection.clone();
            selection.player_profile = profile;
            self.save_selection(selection);
            self.refresh_missions();
        }
    }

    /// Known Arma player profiles: saved ones, then those found on disk.
    fn players(&self) -> Vec<String> {
        let mut players = self.options.settings.player_profiles.clone();
        for found in &self.options.environment.profiles {
            if !players
                .iter()
                .any(|saved| saved.eq_ignore_ascii_case(found))
            {
                players.push(found.clone());
            }
        }
        players
    }

    /// Launching only accepts players that are in the settings.
    fn remember_player(&mut self, name: Option<&str>) {
        if let Some(name) = name
            && !self
                .options
                .settings
                .player_profiles
                .iter()
                .any(|saved| saved == name)
        {
            let mut settings = self.options.settings.clone();
            settings.player_profiles.push(name.to_owned());
            self.save_settings(settings);
        }
    }

    fn tools_menu(&mut self, ui: &mut Ui) {
        let t = crate::i18n::tr;
        let game = self
            .options
            .environment
            .game_directory
            .clone()
            .map(PathBuf::from);
        if ui
            .add_enabled(
                game.is_some(),
                egui::Button::new(t("Open Arma 3 folder").as_ref()),
            )
            .clicked()
            && let Some(game) = game
        {
            self.open_path(&game);
        }
        if ui.button(t("Open settings folder").as_ref()).clicked()
            && let Ok(path) = crate::persistence::config_path("")
        {
            self.open_path(&path);
        }
        if ui.button(t("Rescan addons").as_ref()).clicked() {
            self.scan_fresh();
        }
        if ui.button(t("Import from Arma3Sync").as_ref()).clicked() {
            self.open_import(None);
        }
        ui.separator();
        if ui.button(t("RPT Log Viewer").as_ref()).clicked() {
            self.open_rpt_viewer();
        }
        if ui.button(t("Custom External Apps").as_ref()).clicked() {
            self.open_custom_apps();
        }
        ui.separator();
        if ui.button(t("Import Steam Collection…").as_ref()).clicked() {
            self.dialog = Some(dialogs::Dialog::WorkshopCollection(Default::default()));
        }
        if ui
            .button(t("Export Unit Bundle (.stepoff)…").as_ref())
            .clicked()
        {
            self.export_unit_bundle();
        }
        if ui
            .button(t("Import Unit Bundle (.stepoff)…").as_ref())
            .clicked()
        {
            self.import_unit_bundle_dialog();
        }
        ui.separator();
        if ui.button(t("Backup Config…").as_ref()).clicked() {
            self.export_config_backup();
        }
        if ui.button(t("Restore Config…").as_ref()).clicked() {
            self.restore_config_backup_dialog();
        }
    }

    fn reload_saved_state(&mut self) {
        if let Ok(groups) = addon_groups::list() {
            self.groups = groups;
        }
        if let Ok(selection) = launch_selection::load() {
            self.modline = selection.modline(&self.groups);
            self.selection = selection;
        }
        if let Ok(profiles) = launcher_profiles::load() {
            self.profiles = profiles;
        }
        if let Ok(settings) = launcher_options::load() {
            crate::i18n::set_language(&settings.language);
            self.extra_arguments = launcher::join_arguments(&settings.extra_arguments);
            self.options.settings = settings;
        }
        if let Ok(repos) = crate::repository_store::list() {
            self.repositories.saved = repos;
        }
        if let Ok(look) = crate::look::load() {
            self.look = look;
        }
        self.invalidate_command_preview();
        self.scan_fresh();
    }

    pub(super) fn fetch_workshop_collection(&self, input: String) {
        let worker = self.worker.clone();
        std::thread::spawn(move || {
            let result = crate::workshop_collection::fetch(&input);
            worker.send(Event::WorkshopCollection(result));
        });
    }

    fn export_unit_bundle(&self) {
        let worker = self.worker.clone();
        std::thread::spawn(move || {
            let picked = rfd::FileDialog::new()
                .set_title("Export Stepoff unit bundle")
                .add_filter("Stepoff bundle", &["stepoff", "json"])
                .set_file_name("unit-setup.stepoff")
                .save_file();
            if let Some(path) = picked {
                let result = crate::bundles::build_unit_bundle("Stepoff Unit Setup".into())
                    .and_then(|bundle| crate::bundles::write_unit_bundle(&path, &bundle))
                    .map(|()| format!("Exported unit bundle to {}", path.display()));
                worker.send(Event::Notice(result));
            }
        });
    }

    fn import_unit_bundle_dialog(&self) {
        let default_dest = self
            .game
            .clone()
            .map(PathBuf::from)
            .or_else(|| crate::persistence::config_path("mods").ok())
            .unwrap_or_else(|| PathBuf::from("."));
        let worker = self.worker.clone();
        std::thread::spawn(move || {
            let picked = rfd::FileDialog::new()
                .set_title("Import Stepoff unit bundle")
                .add_filter("Stepoff bundle", &["stepoff", "json"])
                .pick_file();
            if let Some(path) = picked {
                let result = import_bundle_file(&path, &default_dest);
                worker.send(Event::BundleImported(result));
            }
        });
    }

    fn open_dropped_file(&mut self, path: &Path) {
        if path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("stepoff"))
        {
            let default_dest = self
                .game
                .clone()
                .map(PathBuf::from)
                .or_else(|| crate::persistence::config_path("mods").ok())
                .unwrap_or_else(|| PathBuf::from("."));
            let result = import_bundle_file(path, &default_dest);
            self.reload_saved_state();
            self.report(result);
        } else {
            self.screen = Screen::Addons;
            self.drop_preset(path);
        }
    }

    fn export_config_backup(&self) {
        let worker = self.worker.clone();
        std::thread::spawn(move || {
            let picked = rfd::FileDialog::new()
                .set_title("Backup Stepoff configuration")
                .add_filter("Stepoff backup", &["json"])
                .set_file_name("stepoff-backup.json")
                .save_file();
            if let Some(path) = picked {
                let result = crate::bundles::export_config_backup(&path).map(|count| {
                    format!(
                        "Backed up {} to {} (passwords omitted)",
                        kit::count(count, "config file"),
                        path.display()
                    )
                });
                worker.send(Event::Notice(result));
            }
        });
    }

    fn restore_config_backup_dialog(&self) {
        let worker = self.worker.clone();
        std::thread::spawn(move || {
            let picked = rfd::FileDialog::new()
                .set_title("Restore Stepoff configuration backup")
                .add_filter("Stepoff backup", &["json"])
                .pick_file();
            if let Some(path) = picked {
                let result = crate::bundles::restore_config_backup(&path);
                worker.send(Event::ConfigRestored(result));
            }
        });
    }

    fn launch_teamspeak_from_bar(&mut self) {
        let ts_url = self
            .server()
            .and_then(|server| server.teamspeak_url.clone());
        let worker = self.worker.clone();
        std::thread::spawn(move || {
            let result = if ts_url.is_none() && crate::voice_plugins::teamspeak_running() {
                Ok("TeamSpeak 3 is already running".into())
            } else {
                crate::voice_plugins::launch_teamspeak_with_url(ts_url.as_deref()).map(|()| {
                    if ts_url.is_some() {
                        "Opening TeamSpeak server…".into()
                    } else {
                        "TeamSpeak 3 is starting".into()
                    }
                })
            };
            worker.send(Event::Notice(result));
        });
    }

    fn launch_bar(&mut self, ui: &mut Ui) {
        let full = ui.max_rect();
        let (top, right) = (full.bottom() - 88.0, full.width() - 1280.0);
        ui.painter().rect_filled(
            rect(0.0, top, full.width(), 56.0),
            0.0,
            kit::colors().surface,
        );
        let label = |ui: &Ui, x: f32, value: &str| {
            kit::text(
                ui,
                rect(x, top, 100.0, 56.0),
                value,
                Font::Medium.id(12.0),
                kit::colors().secondary,
                Align::Min,
            );
        };
        let has_server_target = self.server().is_some();
        let ts_rect = rect(1112.0 + right, top + 11.0, 148.0, 34.0);
        let start_rect = rect(ts_rect.left() - 8.0 - 134.0, top + 11.0, 134.0, 34.0);
        let check_rect = rect(start_rect.left() - 8.0 - 34.0, top + 11.0, 34.0, 34.0);
        let controls_left = if has_server_target {
            check_rect.left()
        } else {
            start_rect.left()
        };
        #[cfg(windows)]
        let version_rect = rect(controls_left - 14.0 - 164.0, top + 11.0, 164.0, 34.0);
        #[cfg(windows)]
        let version_label_x = version_rect.left() - 90.0;

        label(ui, 20.0, "Launcher Profile");
        label(ui, 332.0, "Launch Target");
        #[cfg(windows)]
        label(ui, version_label_x, "Game Version");

        let profile_rect = rect(126.0, top + 11.0, 186.0, 34.0);
        let profile_response = kit::dropdown(
            ui,
            profile_rect,
            "Launcher profile",
            self.profiles.active_name(),
            None,
        );
        enum PickedProfile {
            Use(String),
            Manage,
        }
        let mut picked_profile = None;
        let active_profile_id = self.profiles.active.clone();
        let profile_menu_width = (profile_rect.width() - 18.0).max(220.0);
        egui::Popup::menu(&profile_response)
            .align(egui::RectAlign::TOP_START)
            .width(profile_menu_width)
            .show(|ui| {
                kit::style_menu(ui);
                ui.set_min_width(profile_menu_width);
                let mut draw_profiles = |ui: &mut Ui| {
                    for profile in &self.profiles.profiles {
                        let active = profile.id == active_profile_id;
                        if ui.selectable_label(active, &profile.name).clicked() {
                            picked_profile = Some(PickedProfile::Use(profile.id.clone()));
                        }
                    }
                };
                if self.profiles.profiles.len() > 14 {
                    egui::ScrollArea::vertical()
                        .min_scrolled_height(340.0)
                        .max_height(340.0)
                        .show(ui, |ui| {
                            ui.set_min_width(profile_menu_width);
                            draw_profiles(ui);
                        });
                } else {
                    draw_profiles(ui);
                }
                ui.separator();
                if ui
                    .selectable_label(false, crate::i18n::tr("Manage profiles…").as_ref())
                    .clicked()
                {
                    picked_profile = Some(PickedProfile::Manage);
                }
            });
        match picked_profile {
            Some(PickedProfile::Use(id)) => self.switch_profile(&id),
            Some(PickedProfile::Manage) => self.dialog = Some(dialogs::Dialog::Profiles),
            None => {}
        }

        let current_target = if let Some(server) = self.server() {
            server_label(server)
        } else if let Some(mission) = self.selected_mission() {
            mission.target_label()
        } else if let Some(path) = self.selection.selected_mission.as_deref() {
            missions::label_from_path(Path::new(path))
        } else {
            "Main menu".to_owned()
        };
        let status = if self.server().is_some() {
            kit::colors().text
        } else if self.selection.selected_mission.is_some() {
            kit::colors().accent
        } else {
            kit::colors().muted
        };
        #[cfg(windows)]
        let target_right = version_label_x - 14.0;
        #[cfg(not(windows))]
        let target_right = controls_left - 14.0;
        let target_width = (target_right - 426.0).max(100.0);
        let target_rect = rect(426.0, top + 11.0, target_width, 34.0);
        let response = kit::dropdown(
            ui,
            target_rect,
            "Launch target",
            &current_target,
            Some(status),
        );
        enum PickedTarget {
            MainMenu,
            Server(String),
            Mission(String),
        }
        let mut picked_target = None;
        let mut toggle_mp = None;
        let mut toggle_eden_dev = None;
        let mut open_mission_dir = None;
        let include_mp = self.options.settings.include_mp_missions;
        let auto_dev_eden = self.options.settings.auto_dev_flags_for_eden;
        let selected_server = self.selection.selected_server_id.clone();
        let selected_mission = self.selection.selected_mission.clone();
        let target_menu_width = (target_rect.width() - 18.0).max(260.0);
        egui::Popup::menu(&response)
            .align(egui::RectAlign::TOP_START)
            .width(target_menu_width)
            .show(|ui| {
                kit::style_menu(ui);
                egui::ScrollArea::vertical()
                    .auto_shrink([false, true])
                    .max_height(380.0)
                    .show(ui, |ui| {
                        ui.set_min_width(target_menu_width);
                        let is_main = selected_server.is_none() && selected_mission.is_none();
                        if ui
                            .selectable_label(is_main, crate::i18n::tr("Main menu").as_ref())
                            .clicked()
                        {
                            picked_target = Some(PickedTarget::MainMenu);
                        }
                        if !self.options.settings.servers.is_empty() {
                            ui.separator();
                            kit::menu_section(ui, "SERVERS");
                            for server in &self.options.settings.servers {
                                let active = selected_server.as_deref() == Some(&server.id);
                                if ui.selectable_label(active, server_label(server)).clicked() {
                                    picked_target = Some(PickedTarget::Server(server.id.clone()));
                                }
                            }
                        }
                        ui.separator();
                        kit::menu_section(ui, "LOCAL MISSIONS (EDEN EDITOR)");
                        if self.missions.is_empty() {
                            ui.weak("No local missions found for this profile");
                        } else {
                            for mission in &self.missions {
                                let path = mission.path_string();
                                let active = selected_mission.as_deref() == Some(path.as_str());
                                if ui.selectable_label(active, mission.menu_label()).clicked() {
                                    picked_target = Some(PickedTarget::Mission(path));
                                }
                            }
                        }
                        if let Some(mission_path) = selected_mission.as_deref()
                            && selected_server.is_none()
                            && let Some(parent) = Path::new(mission_path).parent()
                            && ui
                                .button(crate::i18n::tr("Open selected mission folder").as_ref())
                                .clicked()
                        {
                            open_mission_dir = Some(parent.to_path_buf());
                        }
                        ui.separator();
                        let mut mp = include_mp;
                        if ui
                            .checkbox(
                                &mut mp,
                                crate::i18n::tr("Include multiplayer missions (mpmissions)")
                                    .as_ref(),
                            )
                            .changed()
                        {
                            toggle_mp = Some(mp);
                        }
                        let mut dev = auto_dev_eden;
                        if ui
                            .checkbox(
                                &mut dev,
                                crate::i18n::tr(
                                    "Auto-enable dev flags for Eden (-showScriptErrors, -filePatching)",
                                )
                                .as_ref(),
                            )
                            .changed()
                        {
                            toggle_eden_dev = Some(dev);
                        }
                        ui.add_space(4.0);
                    });
            });
        match picked_target {
            Some(PickedTarget::MainMenu) => self.select_server(None),
            Some(PickedTarget::Server(id)) => self.select_server(Some(id)),
            Some(PickedTarget::Mission(path)) => self.select_mission(Some(path)),
            None => {}
        }
        if let Some(dir) = open_mission_dir {
            self.open_path(&dir);
        }
        if let Some(mp) = toggle_mp {
            let mut settings = self.options.settings.clone();
            settings.include_mp_missions = mp;
            self.save_settings(settings);
            self.refresh_missions();
        }
        if let Some(dev) = toggle_eden_dev {
            let mut settings = self.options.settings.clone();
            settings.auto_dev_flags_for_eden = dev;
            self.save_settings(settings);
        }
        #[cfg(windows)]
        {
            let versions = vec!["Arma 3  (x64)".to_owned(), "Arma 3  (BattlEye)".to_owned()];
            let current = usize::from(self.options.settings.battleye);
            if let Some(index) = kit::select(
                ui,
                version_rect,
                "Game version",
                &versions[current],
                None,
                &versions,
            ) {
                let mut settings = self.options.settings.clone();
                settings.battleye = index == 1;
                self.save_settings(settings);
            }
        }
        if let Some(active_server) = self.server().cloned() {
            let state = self.online.compatibility(&active_server.id).cloned();
            let checking = matches!(state, Some(None));
            let button = kit::icon_button("modsets-check", "Check server mods")
                .enabled(!checking)
                .show(ui, check_rect);
            let tooltip = match &state {
                Some(None) => "Checking server mod compatibility…".to_owned(),
                Some(Some(report)) => {
                    let details = report.details_text();
                    if details.is_empty() {
                        report.summary()
                    } else {
                        format!("{}\n\n{details}", report.summary())
                    }
                }
                None => "Check active load order against this server's required mods".to_owned(),
            };
            if let Some(Some(report)) = &state {
                let dot_color = if report.has_issues() {
                    kit::colors().warning
                } else if report.query_error.is_some() {
                    kit::colors().muted
                } else {
                    kit::colors().success
                };
                kit::dot(
                    ui,
                    pos2(check_rect.right() - 6.0, check_rect.top() + 6.0),
                    6.0,
                    dot_color,
                );
            }
            if button.on_hover_text(tooltip).clicked() {
                self.check_server_compatibility(&active_server);
            }
        }
        let ready = self.blocker.is_none() && !self.scanning;
        let start = kit::button("Start Game")
            .icon("play")
            .primary()
            .enabled(ready)
            .show(ui, start_rect);
        if start.clicked() {
            self.start_game();
        }
        if let Some(blocker) = &self.blocker {
            start.on_hover_text(blocker);
        }
        let ts_tip = if let Some(url) = self
            .server()
            .and_then(|server| server.teamspeak_url.as_deref())
        {
            format!("Launch TeamSpeak 3 and connect to {url}")
        } else if cfg!(target_os = "linux") {
            "Launch TeamSpeak 3 inside Arma's Proton prefix".to_owned()
        } else {
            "Launch TeamSpeak 3".to_owned()
        };
        if kit::button("Launch TeamSpeak")
            .icon("external-link")
            .show(ui, ts_rect)
            .on_hover_text(ts_tip)
            .clicked()
        {
            self.launch_teamspeak_from_bar();
        }
    }

    fn select_server(&mut self, id: Option<String>) {
        let mut selection = self.selection.clone();
        selection.selected_server_id = id;
        selection.selected_mission = None;
        self.save_selection(selection);
    }

    fn select_mission(&mut self, path: Option<String>) {
        let mut selection = self.selection.clone();
        selection.selected_server_id = None;
        selection.selected_mission = path;
        self.save_selection(selection);
    }

    fn footer(&mut self, ui: &mut Ui) {
        let full = ui.max_rect();
        let area = rect(20.0, full.bottom() - 32.0, full.width() - 40.0, 32.0);
        let mut left = Rect::from_min_max(area.min, pos2(area.right() - 230.0, area.bottom()));
        if let Some(update) = self.update.clone() {
            left.max.x -= 160.0;
            let label = if self.updating {
                "Downloading update…".to_owned()
            } else {
                format!("Update to {}", update.version)
            };
            let can_install = update.can_install_in_app();
            let blocker = self.update_blocker();
            let button = kit::button(&label)
                .primary()
                .size(11.0)
                .enabled(!self.updating && blocker.is_none())
                .show(ui, rect(left.right() + 10.0, area.top() + 5.0, 140.0, 22.0));
            if button.clicked() {
                self.start_update(update);
            }
            if let Some(blocker) = blocker {
                button.on_hover_text(blocker);
            } else if !can_install {
                button.on_hover_text("Opens the GitHub release page (install folder is read-only)");
            }
        }
        if let Some(notice) = &self.notice {
            let lifetime = Duration::from_secs(match notice.kind {
                NoticeKind::Error => 20,
                NoticeKind::Warning => 10,
                NoticeKind::Info => 6,
            });
            match lifetime.checked_sub(notice.since.elapsed()) {
                Some(rest) => ui.ctx().request_repaint_after(rest),
                None => self.notice = None,
            }
        }
        if let Some(notice) = &self.notice {
            let color = match notice.kind {
                NoticeKind::Error => kit::colors().danger,
                NoticeKind::Warning => kit::colors().warning,
                NoticeKind::Info => kit::colors().accent,
            };
            kit::text(
                ui,
                left,
                &notice.message,
                Font::Medium.id(11.0),
                color,
                Align::Min,
            );
            let response = ui
                .interact(left, ui.id().with("notice"), Sense::click())
                .on_hover_text(&notice.message);
            response.widget_info(|| {
                egui::WidgetInfo::labeled(egui::WidgetType::Label, true, &notice.message)
            });
            if response.clicked() {
                self.notice = None;
            }
        } else {
            kit::caption(ui, left, &self.summary(), Align::Min);
        }
        let (state, color) = if self.scanning {
            ("Scanning".to_owned(), kit::colors().accent)
        } else if self.repositories.busy() {
            (self.repositories.activity(), kit::colors().accent)
        } else if self.blocker.is_some() {
            ("Arma 3 not ready".to_owned(), kit::colors().danger)
        } else {
            ("Ready".to_owned(), kit::colors().text)
        };
        let label = format!("{state}  ·  Stepoff {}", env!("CARGO_PKG_VERSION")).to_uppercase();
        let width = kit::tracked(
            ui,
            area,
            &label,
            Font::Medium.id(10.0),
            kit::colors().muted,
            Align::Max,
            0.6,
        );
        kit::dot(
            ui,
            pos2(area.right() - width - 12.0, area.center().y),
            6.0,
            color,
        );
    }

    fn summary(&self) -> String {
        let profile = format!(
            "Player: {}",
            self.selection
                .player_profile
                .as_deref()
                .unwrap_or("Default")
        );
        let addons = kit::count(self.modline.len(), "addon");
        match self.screen {
            Screen::Addons => format!(
                "{profile}  ·  {} active ({addons} · {})",
                kit::count(self.active_groups(), "group"),
                kit::bytes(self.total_size(&self.modline)),
            ),
            Screen::AddonOptions => format!(
                "{profile}  ·  {}  ·  {} set  ·  {}",
                kit::count(self.sources.len(), "search directory"),
                kit::count(self.selection.load_order.len(), "priority"),
                self.conflicts().unwrap_or_else(|| "No conflicts".into()),
            ),
            Screen::LauncherOptions => format!(
                "{profile}  ·  Arma 3 x64  ·  {} active  ·  {addons} in modline",
                kit::count(
                    launcher_options::arguments(&self.options.settings).len(),
                    "startup flag"
                ),
            ),
            Screen::Online => format!(
                "Online: {}",
                kit::count(self.options.settings.servers.len(), "favorite server")
            ),
            Screen::ExternalApps => self.external_apps_summary(),
            Screen::Repositories => self.repository_summary(),
        }
    }

    fn active_groups(&self) -> usize {
        self.groups
            .iter()
            .filter(|group| self.selection.is_active(group))
            .count()
    }

    fn shortcuts(&mut self, ctx: &egui::Context) {
        if ctx.input_mut(|input| input.consume_key(Modifiers::COMMAND, Key::K)) {
            self.palette = match self.palette {
                Some(_) => None,
                None => Some(Default::default()),
            };
        }
        if ctx.input_mut(|input| input.consume_key(Modifiers::COMMAND, Key::Comma))
            && self.dialog.is_none()
        {
            self.open_settings(settings::SettingsTab::General);
        }
        if ctx.input_mut(|input| input.consume_key(Modifiers::NONE, Key::F5)) {
            self.scan_fresh();
        }
        let dropped = ctx.input(|input| {
            let files = &input.raw.dropped_files;
            files.iter().find_map(|file| file.path.clone())
        });
        if let Some(path) = dropped
            && !self.scanning
            && self.dialog.is_none()
        {
            self.open_dropped_file(&path);
        }
    }
}

/// Shortest time between two frames (~120 FPS cap during active interaction).
#[cfg(any(windows, target_os = "linux"))]
const FRAME: Duration = Duration::from_millis(8);

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // Without VSync (AutoNoVsync on Windows; `vsync: false` on Linux so
        // Wayland/NVIDIA hidden workspaces never block `eglSwapBuffers`), a
        // fast mouse or progress spinner would keep a whole core busy.
        #[cfg(any(windows, target_os = "linux"))]
        {
            std::thread::sleep(FRAME.saturating_sub(self.painted.elapsed()));
            self.painted = Instant::now();
        }
        self.receive();
        self.poll_instance(ctx);
        self.track_window_geometry(ctx);
        self.shortcuts(ctx);
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(kit::colors().canvas))
            .show(ctx, |ui| {
                self.top_bar(ui);
                let full = ui.max_rect();
                // The area between the title/tab header and the launch bar.
                let body = Rect::from_min_max(
                    pos2(20.0, 107.0),
                    pos2(full.right() - 20.0, full.bottom() - 104.0),
                );
                match self.screen {
                    Screen::Addons => self.addons_screen(ui, body),
                    Screen::AddonOptions => self.addon_options_screen(ui, body),
                    Screen::LauncherOptions => self.launcher_options_screen(ui, body),
                    Screen::Online => self.online_screen(ui, body),
                    Screen::ExternalApps => self.external_apps_screen(ui, body),
                    Screen::Repositories => self.repositories_screen(ui, body),
                }
                self.launch_bar(ui);
                self.footer(ui);
            });
        self.dialogs(ctx);
        resize_edges(ctx);
    }

    #[cfg(target_os = "linux")]
    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        if self.config_error.is_none() && self.window_dirty_since.take().is_some() {
            let _ = crate::window_state::save(self.window_geometry);
        }
    }

    #[cfg(not(target_os = "linux"))]
    fn on_exit(&mut self) {
        if self.config_error.is_none() && self.window_dirty_since.take().is_some() {
            let _ = crate::window_state::save(self.window_geometry);
        }
    }
}

impl App {
    fn poll_instance(&mut self, ctx: &egui::Context) {
        let mut messages = Vec::new();
        if let Some(instance) = &self.instance {
            while let Some(msg) = instance.try_recv() {
                messages.push(msg);
            }
        }
        for msg in messages {
            match msg {
                crate::single_instance::InstanceMessage::Focus => {
                    ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
                    ctx.send_viewport_cmd(ViewportCommand::Focus);
                }
                crate::single_instance::InstanceMessage::OpenFile(path) => {
                    ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
                    ctx.send_viewport_cmd(ViewportCommand::Focus);
                    self.pending_open_file = Some(path);
                }
            }
        }
        if !self.scanning
            && self.dialog.is_none()
            && let Some(path) = self.pending_open_file.take()
        {
            self.open_dropped_file(&path);
        }
        if self.pending_auto_launch
            && !self.scanning
            && !self.welcome
            && self.dialog.is_none()
            && self.blocker.is_none()
        {
            self.pending_auto_launch = false;
            self.start_game();
        }
    }

    fn track_window_geometry(&mut self, ctx: &egui::Context) {
        if self.instance.is_none() {
            return;
        }
        let current = ctx.input(|input| {
            let vp = input.viewport();
            let maximized = vp.maximized.unwrap_or(false);
            let inner = vp.inner_rect?;
            let outer = vp.outer_rect;
            Some(crate::window_state::WindowState {
                width: if maximized {
                    self.window_geometry.width
                } else {
                    inner.width()
                },
                height: if maximized {
                    self.window_geometry.height
                } else {
                    inner.height()
                },
                x: if maximized {
                    self.window_geometry.x
                } else {
                    outer.map(|r| r.left())
                },
                y: if maximized {
                    self.window_geometry.y
                } else {
                    outer.map(|r| r.top())
                },
                maximized,
            })
        });
        if let Some(next) = current {
            let next = next.sanitized();
            if !next.roughly_equal(&self.window_geometry) {
                self.window_geometry = next;
                self.window_dirty_since = Some(Instant::now());
            }
        }
        if let Some(since) = self.window_dirty_since
            && since.elapsed() >= Duration::from_millis(600)
            && self.config_error.is_none()
        {
            let _ = crate::window_state::save(self.window_geometry);
            self.window_dirty_since = None;
        }
    }
}

const RESIZE_GRIP: f32 = 5.0;

/// The window has no system frame, so its borders have to resize it here.
fn resize_edges(ctx: &egui::Context) {
    use egui::{CursorIcon, ResizeDirection as Edge};
    let (pointer, screen, pressed, fixed) = ctx.input(|input| {
        let viewport = input.viewport();
        (
            input.pointer.hover_pos(),
            input.screen_rect(),
            input.pointer.primary_pressed(),
            viewport.maximized.unwrap_or(false) || viewport.fullscreen.unwrap_or(false),
        )
    });
    let Some(at) = pointer.filter(|_| !fixed) else {
        return;
    };
    let (west, east) = (
        at.x < screen.left() + RESIZE_GRIP,
        at.x > screen.right() - RESIZE_GRIP,
    );
    let (north, south) = (
        at.y < screen.top() + RESIZE_GRIP,
        at.y > screen.bottom() - RESIZE_GRIP,
    );
    let (edge, cursor) = match (north, south, west, east) {
        (true, _, true, _) => (Edge::NorthWest, CursorIcon::ResizeNwSe),
        (true, _, _, true) => (Edge::NorthEast, CursorIcon::ResizeNeSw),
        (_, true, true, _) => (Edge::SouthWest, CursorIcon::ResizeNeSw),
        (_, true, _, true) => (Edge::SouthEast, CursorIcon::ResizeNwSe),
        (true, ..) => (Edge::North, CursorIcon::ResizeVertical),
        (_, true, ..) => (Edge::South, CursorIcon::ResizeVertical),
        (_, _, true, _) => (Edge::West, CursorIcon::ResizeHorizontal),
        (_, _, _, true) => (Edge::East, CursorIcon::ResizeHorizontal),
        _ => return,
    };
    ctx.set_cursor_icon(cursor);
    if pressed {
        ctx.send_viewport_cmd(ViewportCommand::BeginResize(edge));
    }
}

/// Unit mods are known by their `@folder`; Workshop folders are bare numbers.
fn addon_name(addon: &DiscoveredAddon) -> &str {
    if addon.folder.starts_with('@') {
        &addon.folder
    } else {
        &addon.name
    }
}

fn server_label(server: &SavedServer) -> String {
    format!("{}  ·  {}:{}", server.name, server.address, server.port)
}

fn load<T: Default>(result: Result<T, String>, errors: &mut Vec<String>) -> T {
    result.unwrap_or_else(|error| {
        errors.push(error);
        T::default()
    })
}

fn new_id(prefix: &str) -> String {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    format!("{prefix}-{stamp:x}")
}

fn import_bundle_file(path: &Path, default_dest: &Path) -> Result<String, String> {
    let bundle = crate::bundles::read_unit_bundle(path)?;
    let report = crate::bundles::import_unit_bundle(&bundle, default_dest)?;
    Ok(format!(
        "Imported {}: {} added, {} added",
        bundle.name,
        kit::count(report.added_repos, "repository"),
        kit::count(report.added_servers, "server"),
    ))
}

/// Checks active addons for duplicate folder names, Workshop-vs-local/repo
/// duplicates, and missing CBA_A3 dependency. Repacked mods inside custom/repo
/// folders often reuse a template `meta.cpp` `publishedid`, so shared Workshop
/// IDs are only flagged when a Steam Workshop mod actually collides with
/// another source.
fn conflict_report(active: &[&DiscoveredAddon]) -> Option<(String, String)> {
    let mut seen_folders: HashMap<String, &DiscoveredAddon> = HashMap::new();
    let mut duplicates: Vec<String> = Vec::new();
    let mut has_cba = false;
    let mut needs_cba = false;

    for &addon in active {
        let folder_lower = addon.folder.to_lowercase();
        let name_lower = addon.name.to_lowercase();
        if let Some(first) = seen_folders.get(&folder_lower) {
            duplicates.push(format!(
                "• {} (folder loaded twice: {} and {})",
                addon_name(addon),
                first.path,
                addon.path
            ));
        } else {
            seen_folders.insert(folder_lower.clone(), addon);
        }

        if addon.workshop_id == Some(450_814_997)
            || folder_lower.contains("cba")
            || name_lower.contains("cba_a3")
            || name_lower.contains("community base addons")
        {
            has_cba = true;
        }
        if matches!(
            addon.workshop_id,
            Some(463_939_057 | 751_965_892 | 894_678_801)
        ) || folder_lower == "@ace"
            || folder_lower == "@acre2"
            || folder_lower.contains("task_force_radio")
            || folder_lower.contains("tfar")
        {
            needs_cba = true;
        }
    }

    // Only flag Workshop ID collisions when a Steam Workshop copy is loaded
    // alongside another source carrying that same unique Workshop ID.
    let workshop_active: HashMap<u64, &DiscoveredAddon> = active
        .iter()
        .copied()
        .filter(|a| a.source_kind == sources::SourceKind::Workshop)
        .filter_map(|a| a.workshop_id.filter(|id| *id > 0).map(|id| (id, a)))
        .collect();
    if !workshop_active.is_empty() {
        let mut non_ws_id_counts: HashMap<u64, usize> = HashMap::new();
        for &addon in active {
            if addon.source_kind != sources::SourceKind::Workshop
                && let Some(id) = addon.workshop_id.filter(|id| *id > 0)
            {
                *non_ws_id_counts.entry(id).or_default() += 1;
            }
        }
        for &addon in active {
            if addon.source_kind != sources::SourceKind::Workshop
                && let Some(id) = addon.workshop_id.filter(|id| *id > 0)
                && non_ws_id_counts.get(&id).copied().unwrap_or(0) == 1
                && let Some(ws) = workshop_active.get(&id)
            {
                duplicates.push(format!(
                    "• {} and Workshop {} share Workshop ID {}",
                    addon_name(addon),
                    ws.name,
                    id
                ));
            }
        }
    }

    if !duplicates.is_empty() {
        let count = duplicates.len();
        return Some((
            kit::count(count, "duplicate"),
            format!("Duplicate addons active:\n{}", duplicates.join("\n")),
        ));
    }
    if needs_cba && !has_cba {
        return Some((
            "Missing CBA_A3 dependency".into(),
            "Active mods (such as ACE3, TFAR, or ACRE2) usually require CBA_A3.".into(),
        ));
    }
    None
}

#[cfg(test)]
mod conflict_tests {
    use super::*;
    use crate::sources::SourceKind;

    fn make_addon(
        folder: &str,
        name: &str,
        kind: SourceKind,
        ws_id: Option<u64>,
    ) -> DiscoveredAddon {
        DiscoveredAddon {
            id: format!("path:/mods/{folder}"),
            name: name.into(),
            folder: folder.into(),
            subfolder: String::new(),
            path: format!("/mods/{folder}"),
            source_kind: kind,
            source_id: "src".into(),
            workshop_id: ws_id,
            is_repository: kind == SourceKind::Custom,
        }
    }

    #[test]
    fn repacked_repo_mods_sharing_template_publishedid_are_not_duplicates() {
        let a = make_addon("@LT_Mods", "LT Mods", SourceKind::Custom, Some(424_190_840));
        let b = make_addon(
            "@LT_Mods_Core",
            "LT Core",
            SourceKind::Custom,
            Some(424_190_840),
        );
        let c = make_addon(
            "@LT_CBA_A3",
            "LT CBA",
            SourceKind::Custom,
            Some(450_814_997),
        );
        assert!(conflict_report(&[&a, &b, &c]).is_none());
    }

    #[test]
    fn workshop_and_repo_copy_of_same_mod_is_flagged_as_duplicate() {
        let repo_cba = make_addon("@CBA_A3", "CBA_A3", SourceKind::Custom, Some(450_814_997));
        let ws_cba = make_addon(
            "450814997",
            "CBA_A3",
            SourceKind::Workshop,
            Some(450_814_997),
        );
        let (label, detail) = conflict_report(&[&repo_cba, &ws_cba]).unwrap();
        assert_eq!(label, "1 duplicate");
        assert!(detail.contains("450814997"));
    }
}
