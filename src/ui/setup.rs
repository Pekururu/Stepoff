//! The installer and uninstaller windows, from the "Installer" page of
//! `stepoff.figcraft`. Inno Setup (`packaging/windows.iss`) does the actual
//! work, silently; this only asks, shows progress and reports the result.
use std::{
    ffi::{OsStr, OsString},
    fs, io,
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::Command,
    sync::{
        Arc,
        mpsc::{self, Receiver, Sender},
    },
    time::{Duration, Instant},
};

use eframe::egui::{
    self, Align, Color32, ColorImage, Rect, Sense, Stroke, StrokeKind, TextureHandle, Ui,
    ViewportCommand, WidgetInfo, WidgetType, pos2,
};

use super::kit::{self, Font, rect};

pub const SIZE: [f32; 2] = [640.0, 400.0];
const VERSION: &str = env!("CARGO_PKG_VERSION");
const WHATS_NEW: &str = include_str!("../../packaging/whats-new.txt");
const PANEL: f32 = 232.0;
const LEFT: f32 = 264.0;
const WIDTH: f32 = 344.0;
const RIGHT: f32 = LEFT + WIDTH;
const BUTTONS: f32 = 336.0;
const STEPS: usize = 5;
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// What the command line asks for. Anything else starts the launcher.
pub enum Request {
    /// `--setup <setup.exe> <installed folder> <installed version>`, from the
    /// Inno script. The last two are empty when Stepoff is not installed.
    Install {
        setup: PathBuf,
        installed: Option<(PathBuf, String)>,
    },
    /// `--uninstall`, from Windows' list of apps.
    Uninstall,
    /// `--remove <folder>`: the uninstaller, running from a temporary copy.
    Remove(PathBuf),
}

impl Request {
    pub fn parse(mut args: impl Iterator<Item = OsString>) -> Option<Self> {
        match args.next()?.to_str()? {
            "--setup" => {
                let setup = args.next()?.into();
                let folder = args.next().map(PathBuf::from).unwrap_or_default();
                let version = args.next().unwrap_or_default();
                let installed = (folder.is_absolute() && executable(&folder).is_file())
                    .then(|| (folder, version.to_string_lossy().into_owned()));
                Some(Self::Install { setup, installed })
            }
            "--uninstall" => Some(Self::Uninstall),
            "--remove" => Some(Self::Remove(args.next()?.into())),
            _ => None,
        }
    }
}

/// A running program cannot be deleted, so the uninstaller moves to a copy.
pub fn relocate() -> io::Result<()> {
    let current = std::env::current_exe()?;
    let folder = current.parent().ok_or(io::ErrorKind::NotFound)?;
    let temp = tempfile::Builder::new()
        .prefix("stepoff-uninstall-")
        .tempdir()?
        .keep();
    let copy = executable(&temp);
    fs::copy(&current, &copy)?;
    Command::new(copy)
        .arg("--remove")
        .arg(folder)
        .current_dir(std::env::temp_dir())
        .spawn()?;
    Ok(())
}

/// Deletes the temporary copy a moment after this process has ended.
pub fn discard_copy() {
    let Ok(current) = std::env::current_exe() else {
        return;
    };
    let Some(folder) = current.parent().filter(|folder| {
        folder
            .file_name()
            .is_some_and(|name| name.to_string_lossy().starts_with("stepoff-uninstall-"))
    }) else {
        return;
    };
    let _ = Command::new("cmd.exe")
        .raw_arg(format!(
            "/D /C \"ping -n 3 127.0.0.1 >nul & rmdir /S /Q \"{}\"\"",
            folder.display()
        ))
        .current_dir(std::env::temp_dir())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn();
}

fn executable(folder: &Path) -> PathBuf {
    folder.join("stepoff.exe")
}

/// Windows refuses to open a running program for writing.
fn is_running(folder: &Path) -> bool {
    const SHARING_VIOLATION: i32 = 32;
    fs::OpenOptions::new()
        .write(true)
        .open(executable(folder))
        .is_err_and(|error| error.raw_os_error() == Some(SHARING_VIOLATION))
}

fn default_folder() -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_default()
        .join(r"Programs\Stepoff")
}

/// The picked folder, with a Stepoff folder of its own inside it.
fn own_folder(picked: PathBuf) -> PathBuf {
    if picked
        .file_name()
        .is_some_and(|name| name.eq_ignore_ascii_case("stepoff"))
    {
        picked
    } else {
        picked.join("Stepoff")
    }
}

/// Shortens a path in the middle, keeping the drive and the last folders.
fn shorten(path: &Path, limit: usize) -> String {
    let full = path.display().to_string();
    let length = full.chars().count();
    if length <= limit {
        return full;
    }
    let start: String = full.chars().take(3).collect();
    let tail: String = full.chars().skip(length - (limit - 4)).collect();
    let tail = tail.find('\\').map_or(&tail[..], |at| &tail[at..]);
    format!("{start}…{tail}")
}

fn version_number(version: &str) -> Vec<u32> {
    version
        .split('.')
        .map(|part| part.parse().unwrap_or(0))
        .collect()
}

#[derive(Clone, Copy, PartialEq)]
enum Job {
    Install,
    Update,
    Repair,
    Uninstall,
}

struct Failure {
    title: String,
    detail: String,
    /// Refused before anything was touched, so another folder may help.
    folder: bool,
}

/// What the finished page says about this PC.
struct Found {
    arma: bool,
    settings: Option<(&'static str, &'static str)>,
}

enum Page {
    /// The first page; what it offers depends on the job.
    Ask,
    /// Stepoff has to be closed first.
    Open,
    Working,
    Installed(Found),
    Removed,
    Failed(Failure),
}

enum Event {
    Folder(Option<PathBuf>),
    Installed(Found),
    Removed,
    Failed(Failure),
}

pub struct Setup {
    /// The installer itself; none when started from Windows' list of apps.
    setup: Option<PathBuf>,
    job: Job,
    page: Page,
    folder: PathBuf,
    installed: Option<String>,
    shortcut: bool,
    delete_settings: bool,
    picking: bool,
    checked: Option<(Instant, bool)>,
    /// Holds the log and the progress file until the window closes.
    temp: tempfile::TempDir,
    sender: Sender<Event>,
    events: Receiver<Event>,
    backdrop: TextureHandle,
    steps: Vec<[Arc<[u8]>; 2]>,
    ctx: egui::Context,
}

impl Setup {
    pub fn install(
        ctx: &egui::Context,
        setup: PathBuf,
        installed: Option<(PathBuf, String)>,
    ) -> io::Result<Self> {
        let (job, folder, version) = match installed {
            None => (Job::Install, default_folder(), None),
            Some((folder, version)) if version == VERSION => (Job::Repair, folder, Some(version)),
            Some((folder, version)) => (Job::Update, folder, Some(version)),
        };
        Self::new(ctx, Some(setup), job, folder, version)
    }

    pub fn uninstall(ctx: &egui::Context, folder: PathBuf) -> io::Result<Self> {
        Self::new(ctx, None, Job::Uninstall, folder, None)
    }

    fn new(
        ctx: &egui::Context,
        setup: Option<PathBuf>,
        job: Job,
        folder: PathBuf,
        installed: Option<String>,
    ) -> io::Result<Self> {
        kit::install(ctx);
        let picture = eframe::icon_data::from_png_bytes(include_bytes!(
            "../../assets/logo/installer-backdrop.png"
        ))
        .expect("valid backdrop");
        let picture = ColorImage::from_rgba_unmultiplied(
            [picture.width as usize, picture.height as usize],
            &picture.rgba,
        );
        let (sender, events) = mpsc::channel();
        Ok(Self {
            setup,
            job,
            page: Page::Ask,
            folder,
            installed,
            shortcut: true,
            delete_settings: false,
            picking: false,
            checked: None,
            temp: tempfile::Builder::new()
                .prefix("stepoff-setup-")
                .tempdir()?,
            sender,
            events,
            backdrop: ctx.load_texture("backdrop", picture, egui::TextureOptions::LINEAR),
            steps: trail(),
            ctx: ctx.clone(),
        })
    }

    fn log(&self) -> PathBuf {
        self.temp.path().join("setup.log")
    }

    fn progress_file(&self) -> PathBuf {
        self.temp.path().join("progress")
    }

    /// How far Inno Setup is, 0 to 1. It has nothing to say while uninstalling.
    fn progress(&self) -> Option<f32> {
        let percent: f32 = fs::read_to_string(self.progress_file())
            .ok()?
            .trim()
            .parse()
            .ok()?;
        Some(percent / 100.0)
    }

    /// Checked about once a second, as it is asked for on every frame.
    fn running(&mut self) -> bool {
        match self.checked {
            Some((at, running)) if at.elapsed() < Duration::from_millis(800) => running,
            _ => {
                let running = is_running(&self.folder);
                self.checked = Some((Instant::now(), running));
                running
            }
        }
    }

    fn send(&self, work: impl FnOnce() -> Event + Send + 'static) {
        let (sender, ctx) = (self.sender.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let _ = sender.send(work());
            ctx.request_repaint();
        });
    }

    fn start(&mut self) {
        self.page = if is_running(&self.folder) {
            Page::Open
        } else {
            self.work();
            Page::Working
        };
    }

    fn work(&mut self) {
        let (folder, log, progress) = (self.folder.clone(), self.log(), self.progress_file());
        let _ = fs::remove_file(&progress);
        if self.job == Job::Uninstall {
            let delete_settings = self.delete_settings;
            self.send(move || match remove(&folder, &log, delete_settings) {
                Ok(()) => Event::Removed,
                Err(failure) => Event::Failed(failure),
            });
            return;
        }
        let setup = self.setup.clone().unwrap_or_default();
        // Updates and repairs keep whichever shortcuts are there.
        let shortcut = (self.job == Job::Install).then_some(self.shortcut);
        self.send(
            move || match install(&setup, &folder, &log, &progress, shortcut) {
                Ok(()) => Event::Installed(found()),
                Err(failure) => Event::Failed(failure),
            },
        );
    }

    fn pick_folder(&mut self) {
        self.picking = true;
        self.send(|| {
            Event::Folder(
                rfd::FileDialog::new()
                    .set_title("Choose where to install Stepoff")
                    .pick_folder(),
            )
        });
    }

    fn receive(&mut self) {
        while let Ok(event) = self.events.try_recv() {
            match event {
                Event::Folder(picked) => {
                    self.picking = false;
                    if let Some(picked) = picked {
                        self.folder = own_folder(picked);
                        self.checked = None;
                        self.page = Page::Ask;
                    }
                }
                Event::Installed(found) => self.page = Page::Installed(found),
                Event::Removed => self.page = Page::Removed,
                Event::Failed(failure) => self.page = Page::Failed(failure),
            }
        }
    }

    pub fn view(&mut self, ctx: &egui::Context) {
        self.receive();
        let working = matches!(self.page, Page::Working);
        if working {
            ctx.request_repaint_after(Duration::from_millis(50));
            if ctx.input(|input| input.viewport().close_requested()) {
                ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            }
        }
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(kit::CANVAS))
            .show(ctx, |ui| {
                let full = rect(0.0, 0.0, SIZE[0], SIZE[1]);
                let drag = ui.interact(
                    rect(0.0, 0.0, SIZE[0], 48.0),
                    ui.id().with("titlebar"),
                    Sense::drag(),
                );
                if drag.drag_started_by(egui::PointerButton::Primary) {
                    ctx.send_viewport_cmd(ViewportCommand::StartDrag);
                }
                self.trail(ui);
                window_buttons(ui, !working);
                match &self.page {
                    Page::Ask => self.ask(ui),
                    Page::Open => self.close_first(ui),
                    Page::Working => self.working(ui),
                    Page::Installed(_) => self.installed(ui),
                    Page::Removed => self.removed(ui),
                    Page::Failed(_) => self.failed(ui),
                }
                ui.painter().rect_stroke(
                    full,
                    0.0,
                    Stroke::new(1.0_f32, kit::BORDER),
                    StrokeKind::Inside,
                );
            });
    }

    /// The prints on the left double as progress: they light up while
    /// installing and go out while uninstalling.
    fn trail(&self, ui: &Ui) {
        let panel = rect(0.0, 0.0, PANEL, SIZE[1]);
        let whole = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        ui.painter()
            .image(self.backdrop.id(), panel, whole, Color32::WHITE);
        let uninstall = self.job == Job::Uninstall;
        let lit = match &self.page {
            Page::Installed(_) => STEPS,
            Page::Removed => 0,
            Page::Working if uninstall => 2,
            Page::Working => {
                1 + (self.progress().unwrap_or(0.0) * (STEPS - 1) as f32).floor() as usize
            }
            _ if uninstall => STEPS,
            _ => 1,
        };
        for (index, [on, off]) in self.steps.iter().enumerate() {
            let id = ui.id().with(("step", index));
            let light = ui.ctx().animate_bool_with_time(id, index < lit, 0.35);
            for (name, svg, tint) in [
                ("off", off, Color32::from_white_alpha(56)),
                ("on", on, Color32::WHITE),
            ] {
                let share = if name == "on" { light } else { 1.0 - light };
                if share > 0.0 {
                    egui::Image::from_bytes(
                        format!("bytes://trail/{index}-{name}.svg"),
                        svg.clone(),
                    )
                    .tint(tint.gamma_multiply(share))
                    .fit_to_exact_size(panel.size())
                    .paint_at(ui, panel);
                }
            }
        }
    }

    fn ask(&mut self, ui: &mut Ui) {
        match self.job {
            Job::Install => self.ask_install(ui),
            Job::Update => self.ask_update(ui),
            Job::Repair => self.ask_repair(ui),
            Job::Uninstall => self.ask_uninstall(ui),
        }
    }

    fn ask_install(&mut self, ui: &mut Ui) {
        title(ui, "Install Stepoff", "Arma 3 launcher and addon sync");
        kit::subheading(ui, rect(LEFT, 136.0, WIDTH, 14.0), "INSTALL FOLDER");
        let field = rect(LEFT, 156.0, WIDTH - 92.0, 36.0);
        kit::fill(ui, field, kit::INPUT);
        mono(ui, field.shrink2([12.0, 0.0].into()), &self.folder, 34);
        ui.interact(field, ui.id().with("folder"), Sense::hover())
            .on_hover_text(self.folder.display().to_string());
        if kit::button("Change")
            .enabled(!self.picking)
            .show(ui, rect(RIGHT - 84.0, 156.0, 84.0, 36.0))
            .clicked()
        {
            self.pick_folder();
        }
        note(ui, 200.0, "Needs 27 MB. No admin rights needed.");
        if checkbox(ui, 238.0, "Add a desktop shortcut", self.shortcut) {
            self.shortcut = !self.shortcut;
        }
        if primary(ui, "Install", !self.picking) {
            self.start();
        }
    }

    fn ask_update(&mut self, ui: &mut Ui) {
        let installed = self.installed.clone().unwrap_or_default();
        let older = version_number(VERSION) < version_number(&installed);
        if older {
            title(ui, "Go back a version", "A newer version is installed");
        } else {
            title(ui, "Update Stepoff", "A previous version is installed");
        }
        let line = rect(LEFT, 128.0, 140.0, 24.0);
        let width = kit::text(
            ui,
            line,
            &installed,
            Font::Medium.id(16.0),
            kit::MUTED,
            Align::Min,
        );
        let (x, y) = (LEFT + width + 14.0, line.center().y);
        let stroke = Stroke::new(1.5_f32, kit::MUTED);
        let tip = pos2(x + 16.0, y);
        for from in [pos2(x, y), pos2(x + 11.0, y - 5.0), pos2(x + 11.0, y + 5.0)] {
            ui.painter().line_segment([from, tip], stroke);
        }
        kit::text(
            ui,
            rect(x + 30.0, 128.0, 140.0, 24.0),
            VERSION,
            Font::Bold.id(16.0),
            kit::ACCENT,
            Align::Min,
        );
        if !older {
            kit::subheading(ui, rect(LEFT, 176.0, WIDTH, 14.0), "WHAT'S NEW");
            for (index, news) in WHATS_NEW.lines().take(3).enumerate() {
                let y = 196.0 + index as f32 * 22.0;
                kit::dot(ui, pos2(LEFT + 4.5, y + 10.0), 5.0, kit::ACCENT);
                body(ui, rect(LEFT + 18.0, y, WIDTH - 18.0, 20.0), news);
            }
        }
        note(ui, 276.0, "Settings, groups and repositories are kept.");
        if primary(ui, if older { "Go back" } else { "Update" }, true) {
            self.start();
        }
    }

    fn ask_repair(&mut self, ui: &mut Ui) {
        title(
            ui,
            "Stepoff is already installed",
            &format!("Version {VERSION}"),
        );
        kit::subheading(ui, rect(LEFT, 136.0, WIDTH, 14.0), "INSTALL FOLDER");
        mono(ui, rect(LEFT, 154.0, WIDTH, 18.0), &self.folder, 50);
        kit::paragraph(
            ui,
            rect(LEFT, 192.0, WIDTH, 40.0),
            "Repair puts the program files back. Your settings stay as they are.",
            kit::SECONDARY,
        );
        if secondary(ui, "Uninstall") {
            self.job = Job::Uninstall;
        }
        if primary(ui, "Repair", true) {
            self.start();
        }
    }

    fn ask_uninstall(&mut self, ui: &mut Ui) {
        title(
            ui,
            "Uninstall Stepoff",
            "Removes the program and its shortcuts",
        );
        kit::paragraph(
            ui,
            rect(LEFT, 136.0, WIDTH, 20.0),
            "Your mods and repository folders are not touched.",
            kit::SECONDARY,
        );
        if checkbox(ui, 182.0, "Also delete my settings", self.delete_settings) {
            self.delete_settings = !self.delete_settings;
        }
        kit::text(
            ui,
            rect(LEFT + 26.0, 202.0, WIDTH - 26.0, 18.0),
            "Profiles, addon groups, servers and repositories",
            Font::Medium.id(11.0),
            kit::MUTED,
            Align::Min,
        );
        if secondary(ui, "Cancel") {
            // Back to Repair when that is where this came from.
            if self.setup.is_some() {
                self.job = Job::Repair;
            } else {
                ui.ctx().send_viewport_cmd(ViewportCommand::Close);
            }
        }
        if primary(ui, "Uninstall", true) {
            self.start();
        }
    }

    fn close_first(&mut self, ui: &mut Ui) {
        ui.ctx().request_repaint_after(Duration::from_secs(1));
        let running = self.running();
        let uninstall = self.job == Job::Uninstall;
        title(
            ui,
            "Close Stepoff first",
            if uninstall {
                "It has to be closed before it can be removed"
            } else {
                "It has to be closed before it can be replaced"
            },
        );
        let row = rect(LEFT, 144.0, WIDTH, 44.0);
        kit::row_background(ui, row, true, true, false);
        kit::dot(
            ui,
            pos2(LEFT + 23.0, row.center().y),
            8.0,
            if running { kit::ACCENT } else { kit::TEXT },
        );
        kit::text(
            ui,
            rect(LEFT + 44.0, 144.0, WIDTH - 56.0, 44.0),
            if running {
                "Stepoff is running"
            } else {
                "Stepoff is closed"
            },
            Font::Semi.id(12.0),
            kit::TEXT,
            Align::Min,
        );
        kit::paragraph(
            ui,
            rect(LEFT, 204.0, WIDTH, 40.0),
            if uninstall {
                "Closing it stops any download in progress."
            } else {
                "Closing it stops any download in progress. You can start the sync again afterwards."
            },
            kit::SECONDARY,
        );
        if secondary(ui, "Cancel") {
            self.page = Page::Ask;
        }
        // Inno Setup can close programs when installing, but not when
        // uninstalling: then the user has to.
        let (label, enabled) = match (running, uninstall) {
            (_, true) => ("Uninstall", !running),
            (true, false) => ("Close it for me", true),
            (false, false) => ("Continue", true),
        };
        if primary(ui, label, enabled) {
            self.work();
            self.page = Page::Working;
        }
    }

    fn working(&mut self, ui: &mut Ui) {
        let uninstall = self.job == Job::Uninstall;
        title(
            ui,
            match self.job {
                Job::Install => "Installing Stepoff",
                Job::Update => "Updating Stepoff",
                Job::Repair => "Repairing Stepoff",
                Job::Uninstall => "Uninstalling Stepoff",
            },
            "This only takes a moment",
        );
        let line = rect(LEFT, 182.0, WIDTH, 18.0);
        let what = if uninstall {
            "Removing files"
        } else {
            "Copying files"
        };
        kit::text(ui, line, what, Font::Semi.id(12.0), kit::TEXT, Align::Min);
        let progress = self.progress();
        if let Some(done) = progress {
            let percent = format!("{:.0}%", done * 100.0);
            kit::text(
                ui,
                line,
                &percent,
                Font::Mono.id(11.0),
                kit::ACCENT,
                Align::Max,
            );
        }
        kit::progress(ui, rect(LEFT, 210.0, WIDTH, 6.0), progress);
    }

    fn installed(&mut self, ui: &mut Ui) {
        let Page::Installed(found) = &self.page else {
            return;
        };
        let (heading, under) = match self.job {
            Job::Update => (
                "Stepoff is updated",
                format!("You now have version {VERSION}"),
            ),
            Job::Repair => (
                "Stepoff is repaired",
                "The program files are back in place".into(),
            ),
            _ if self.shortcut => (
                "Stepoff is installed",
                "Find it in the Start menu or on your desktop".into(),
            ),
            _ => ("Stepoff is installed", "Find it in the Start menu".into()),
        };
        title(ui, heading, &under);
        kit::subheading(ui, rect(LEFT, 136.0, WIDTH, 14.0), "FOUND ON THIS PC");
        let arma = if found.arma {
            ("Arma 3", "Ready to use", true)
        } else {
            ("Arma 3 not found", "Pick its folder in Stepoff", false)
        };
        let settings = found.settings.map(|(name, state)| (name, state, true));
        for (index, (name, state, good)) in [Some(arma), settings].into_iter().flatten().enumerate()
        {
            let row = rect(LEFT, 156.0 + index as f32 * 44.0, WIDTH, 36.0);
            kit::fill(ui, row, kit::INPUT);
            if good {
                kit::icon(ui, kit::inset(row, 12.0, 14.0, 14.0), "check", kit::TEXT);
            } else {
                kit::dot(ui, pos2(LEFT + 19.0, row.center().y), 7.0, kit::MUTED);
            }
            kit::text(
                ui,
                kit::inset(row, 36.0, 150.0, 36.0),
                name,
                Font::Semi.id(12.0),
                kit::TEXT,
                Align::Min,
            );
            kit::text(
                ui,
                kit::inset_right(row, 12.0, 160.0, 36.0),
                state,
                Font::Medium.id(11.0),
                kit::SECONDARY,
                Align::Max,
            );
        }
        if secondary(ui, "Close") {
            ui.ctx().send_viewport_cmd(ViewportCommand::Close);
        }
        if primary(ui, "Launch Stepoff", true) {
            // Its working folder must not be ours: Inno Setup deletes that one.
            let started = Command::new(executable(&self.folder))
                .current_dir(&self.folder)
                .spawn();
            match started {
                Ok(_) => ui.ctx().send_viewport_cmd(ViewportCommand::Close),
                Err(error) => {
                    self.page = Page::Failed(Failure {
                        title: "Stepoff did not start".into(),
                        detail: error.to_string(),
                        folder: false,
                    });
                }
            }
        }
    }

    fn removed(&mut self, ui: &mut Ui) {
        let settings = if self.delete_settings {
            "Your settings were deleted"
        } else {
            "Your settings were kept"
        };
        title(ui, "Stepoff is uninstalled", settings);
        if primary(ui, "Close", true) {
            ui.ctx().send_viewport_cmd(ViewportCommand::Close);
        }
    }

    fn failed(&mut self, ui: &mut Ui) {
        let Page::Failed(failure) = &self.page else {
            return;
        };
        let folder = failure.folder && self.job == Job::Install;
        let log = self.log();
        title(
            ui,
            "Something went wrong",
            if failure.folder {
                "Nothing on your PC was changed"
            } else if log.is_file() {
                "The log has the details"
            } else {
                "Setup could not finish"
            },
        );
        let row = rect(LEFT, 144.0, WIDTH, 60.0);
        kit::fill(ui, row, kit::INPUT);
        kit::fill(ui, rect(LEFT, 144.0, 2.0, 60.0), kit::DANGER);
        kit::text(
            ui,
            rect(LEFT + 16.0, 154.0, WIDTH - 32.0, 18.0),
            &failure.title,
            Font::Semi.id(12.0),
            kit::TEXT,
            Align::Min,
        );
        kit::text(
            ui,
            rect(LEFT + 16.0, 175.0, WIDTH - 32.0, 18.0),
            &failure.detail,
            Font::Mono.id(11.0),
            kit::SECONDARY,
            Align::Min,
        );
        ui.interact(row, ui.id().with("failure"), Sense::hover())
            .on_hover_text(&failure.detail);
        if folder {
            kit::paragraph(
                ui,
                rect(LEFT, 220.0, WIDTH, 40.0),
                "Pick another folder, or check that you can save files there.",
                kit::SECONDARY,
            );
        }
        if log.is_file()
            && kit::button("Open log")
                .show(ui, rect(LEFT, BUTTONS, 92.0, 36.0))
                .clicked()
        {
            let _ = Command::new("notepad.exe").arg(log).spawn();
        }
        if folder
            && kit::button("Change folder")
                .enabled(!self.picking)
                .show(ui, rect(RIGHT - 108.0 - 116.0, BUTTONS, 116.0, 36.0))
                .clicked()
        {
            self.pick_folder();
        }
        if kit::button("Try again")
            .primary()
            .show(ui, rect(RIGHT - 100.0, BUTTONS, 100.0, 36.0))
            .clicked()
        {
            self.start();
        }
    }
}

impl eframe::App for Setup {
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        self.view(ctx);
    }
}

fn window_buttons(ui: &Ui, can_close: bool) {
    for (x, name, label, enabled, command) in [
        (
            564.0,
            "win-min",
            "Minimize",
            true,
            ViewportCommand::Minimized(true),
        ),
        (
            600.0,
            "win-close",
            "Close window",
            can_close,
            ViewportCommand::Close,
        ),
    ] {
        let area = rect(x, 6.0, 28.0, 28.0);
        let response = ui.interact(area, ui.id().with(label), Sense::click());
        response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, enabled, label));
        if enabled && response.hovered() {
            let close = name == "win-close";
            kit::fill(ui, area, if close { kit::DANGER } else { kit::INPUT });
        }
        let color = if enabled { kit::SECONDARY } else { kit::BORDER };
        kit::icon(ui, area.shrink(8.0), name, color);
        if enabled && response.clicked() {
            ui.ctx().send_viewport_cmd(command);
        }
    }
}

fn title(ui: &Ui, heading: &str, under: &str) {
    let font = Font::Bold.id(22.0);
    let line = rect(LEFT, 52.0, WIDTH, 30.0);
    kit::text(ui, line, heading, font, kit::TEXT, Align::Min);
    let font = Font::Medium.id(12.0);
    let line = rect(LEFT, 86.0, WIDTH, 18.0);
    kit::text(ui, line, under, font, kit::SECONDARY, Align::Min);
    // The page is painted, so tell screen readers (and tests) what it says.
    ui.interact(
        rect(LEFT, 52.0, WIDTH, 52.0),
        ui.id().with("title"),
        Sense::hover(),
    )
    .widget_info(|| WidgetInfo::labeled(WidgetType::Label, true, heading));
}

fn body(ui: &Ui, at: Rect, value: &str) {
    let font = Font::Medium.id(12.0);
    kit::text(ui, at, value, font, kit::TEXT, Align::Min);
}

fn note(ui: &Ui, y: f32, value: &str) {
    let font = Font::Medium.id(11.0);
    let line = rect(LEFT, y, WIDTH, 18.0);
    kit::text(ui, line, value, font, kit::MUTED, Align::Min);
}

fn mono(ui: &Ui, at: Rect, path: &Path, limit: usize) {
    let font = Font::Mono.id(11.0);
    kit::text(ui, at, &shorten(path, limit), font, kit::TEXT, Align::Min);
}

/// A checkbox whose label can be clicked as well.
fn checkbox(ui: &Ui, y: f32, label: &str, on: bool) -> bool {
    let words = rect(LEFT + 26.0, y - 2.0, WIDTH - 26.0, 20.0);
    body(ui, words, label);
    let clicked = ui
        .interact(words, ui.id().with(("words", label)), Sense::click())
        .clicked();
    kit::checkbox(ui, rect(LEFT, y, 16.0, 16.0), label, label, on, true) || clicked
}

fn primary(ui: &Ui, label: &str, enabled: bool) -> bool {
    kit::button(label)
        .primary()
        .enabled(enabled)
        .show(ui, rect(RIGHT - 148.0, BUTTONS, 148.0, 36.0))
        .clicked()
}

/// The button left of the primary one.
fn secondary(ui: &Ui, label: &str) -> bool {
    kit::button(label)
        .show(ui, rect(RIGHT - 256.0, BUTTONS, 100.0, 36.0))
        .clicked()
}

/// Every print of the trail as its own picture: lit, and white for tinting.
fn trail() -> Vec<[Arc<[u8]>; 2]> {
    let source = include_str!("../../assets/logo/installer-trail.svg");
    let colors = regex::Regex::new("#[0-9a-f]{6}").expect("valid colour regex");
    (1..=STEPS)
        .map(|step| {
            let start = source
                .find(&format!("<g id=\"Step_{step}\""))
                .expect("a group for every print");
            let end = start + source[start..].find("</g>").expect("closed group") + 4;
            let lit = format!(
                "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{PANEL}\" height=\"{0}\" viewBox=\"0 0 {PANEL} {0}\">{1}</svg>",
                SIZE[1],
                &source[start..end]
            );
            let white = colors.replace_all(&lit, "#ffffff").into_owned();
            [lit, white].map(|svg| Arc::from(svg.as_bytes()))
        })
        .collect()
}

/// `/NAME=value` as one argument; paths need not be valid Unicode.
fn option(name: &str, value: &Path) -> OsString {
    let mut option = OsString::from(name);
    option.push(value);
    option
}

/// Runs one of Inno Setup's programs without any window of its own.
fn run(program: &Path, log: &Path, options: &[&OsStr]) -> Result<(), Failure> {
    let status = Command::new(program)
        .args(["/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART"])
        .arg(option("/LOG=", log))
        .args(options)
        .status()
        .map_err(|error| Failure {
            title: "Setup could not be started".into(),
            detail: error.to_string(),
            folder: false,
        })?;
    if status.success() {
        return Ok(());
    }
    Err(Failure {
        title: "Setup did not finish".into(),
        detail: status.to_string(),
        folder: false,
    })
}

/// Tries to save a file in the folder, or where the folder would be made.
fn check_folder(folder: &Path) -> io::Result<()> {
    let existing = folder
        .ancestors()
        .find(|path| path.is_dir())
        .ok_or(io::ErrorKind::NotFound)?;
    tempfile::tempfile_in(existing).map(drop)
}

fn install(
    setup: &Path,
    folder: &Path,
    log: &Path,
    progress: &Path,
    shortcut: Option<bool>,
) -> Result<(), Failure> {
    check_folder(folder).map_err(|error| Failure {
        title: "Could not write to the install folder".into(),
        detail: error.to_string(),
        folder: true,
    })?;
    let (folder_option, progress_option) =
        (option("/DIR=", folder), option("/PROGRESSFILE=", progress));
    let mut options: Vec<&OsStr> = vec![
        &folder_option,
        &progress_option,
        OsStr::new("/FORCECLOSEAPPLICATIONS"),
        OsStr::new("/NORESTARTAPPLICATIONS"),
    ];
    match shortcut {
        Some(true) => options.push(OsStr::new("/MERGETASKS=desktopicon")),
        Some(false) => options.push(OsStr::new("/MERGETASKS=!desktopicon")),
        None => {}
    }
    run(setup, log, &options)
}

fn remove(folder: &Path, log: &Path, delete_settings: bool) -> Result<(), Failure> {
    run(&folder.join("unins000.exe"), log, &[])?;
    // Inno Setup's uninstaller can return before its last files are gone.
    let start = Instant::now();
    while executable(folder).exists() {
        if start.elapsed() > Duration::from_secs(20) {
            return Err(Failure {
                title: "Stepoff could not be removed".into(),
                detail: executable(folder).display().to_string(),
                folder: false,
            });
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    if delete_settings {
        let deleted = crate::persistence::config_path("").and_then(|settings| {
            match fs::remove_dir_all(settings) {
                Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error.to_string()),
                _ => Ok(()),
            }
        });
        deleted.map_err(|detail| Failure {
            title: "Stepoff is gone, but its settings are not".into(),
            detail,
            folder: false,
        })?;
    }
    Ok(())
}

fn found() -> Found {
    let settings = if crate::persistence::config_path("").is_ok_and(|path| path.is_dir()) {
        Some(("Stepoff settings", "Kept as they were"))
    } else if crate::persistence::armasync_settings().is_some() {
        Some(("Armasync settings", "Copied on first start"))
    } else {
        None
    };
    Found {
        arma: crate::steam::discover_arma().is_some_and(|arma| arma.game_directory.is_dir()),
        settings,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_command_line() {
        let parse = |args: &[&str]| Request::parse(args.iter().map(OsString::from));
        assert!(parse(&[]).is_none());
        assert!(parse(&["--other"]).is_none());
        assert!(matches!(
            parse(&["--setup", "setup.exe", "", ""]),
            Some(Request::Install {
                installed: None,
                ..
            })
        ));
        // Setup runs next to a stepoff.exe, which an empty folder must not find.
        assert!(matches!(
            parse(&["--setup", "setup.exe", ".", "0.0.9"]),
            Some(Request::Install {
                installed: None,
                ..
            })
        ));
        let temp = tempfile::tempdir().unwrap();
        let folder = temp.path().to_str().unwrap();
        let installed = || match parse(&["--setup", "setup.exe", folder, "0.0.9"]) {
            Some(Request::Install { installed, .. }) => installed,
            _ => panic!("not an install"),
        };
        assert!(installed().is_none(), "left over from a deleted folder");
        fs::write(executable(temp.path()), "").unwrap();
        assert_eq!(installed().unwrap().1, "0.0.9");
    }

    #[test]
    fn shortens_long_paths_in_the_middle() {
        assert_eq!(shorten(Path::new(r"D:\Stepoff"), 34), r"D:\Stepoff");
        let long = Path::new(r"C:\Users\Someone\AppData\Local\Programs\Stepoff");
        assert_eq!(shorten(long, 34), r"C:\…\Local\Programs\Stepoff");
        let name = Path::new(r"C:\éééééééééééééééééééééééééééééééééééééé");
        assert!(shorten(name, 20).chars().count() <= 20);
    }

    #[test]
    fn compares_versions_as_numbers() {
        assert!(version_number("0.9.0") < version_number("0.10.0"));
    }

    #[test]
    fn picked_folders_get_a_stepoff_folder() {
        assert_eq!(
            own_folder(r"D:\Games".into()),
            Path::new(r"D:\Games\Stepoff")
        );
        assert_eq!(own_folder(r"D:\stepoff".into()), Path::new(r"D:\stepoff"));
    }
}
