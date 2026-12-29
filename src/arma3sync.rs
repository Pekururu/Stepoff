//! Imports settings from Arma3Sync: the original by Sons of Exiled and its
//! fork (github.com/vpzbrig21/Arma3Sync). Both write the same Java objects; the
//! fork only adds fields and keeps its files in the user's folders. Arma3Sync's
//! own files are only ever read.

use std::{
    collections::HashMap,
    fs,
    io::Cursor,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use aes::cipher::{BlockDecrypt, KeyInit};
use jaded::{Content, ObjectData, Parser, PrimitiveType, Value};

use crate::{
    addon_groups::{self, AddonGroup, GroupSource},
    launch_selection::{self, LaunchSelection},
    launcher_options::{self, LauncherSettings, SavedServer},
    launcher_profiles::{self, LauncherProfile, LauncherProfiles},
    repository::decoding::{decode_root, int_field, list_field, optional_string_field},
    repository_store, sources,
};

/// Arma3Sync encrypts repository files with this key from its public source.
const REPOSITORY_KEY: [u8; 16] = [
    0x01, 0x72, 0x43, 0x3e, 0x1c, 0x7a, 0x55, 0, 0x01, 0x72, 0x43, 0x3e, 0x1c, 0x7a, 0x55, 0x4f,
];
const MAX_FILE_SIZE: usize = 64 * 1024 * 1024;

/// What an Arma3Sync installation holds.
#[derive(Clone, Debug, Default)]
pub struct Settings {
    pub folder: PathBuf,
    pub profiles: Vec<Profile>,
    pub servers: Vec<SavedServer>,
    pub repositories: Vec<Repository>,
    /// Name of the profile in use.
    active: Option<String>,
    /// Name of the server to join.
    server: Option<String>,
    problems: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct Profile {
    pub name: String,
    pub groups: Vec<Group>,
    pub folders: Vec<PathBuf>,
    player: Option<String>,
    /// Addon names in `-mod=` order, in lower case.
    order: Vec<String>,
    options: LauncherSettings,
    game: Option<PathBuf>,
}

#[derive(Clone, Debug)]
pub struct Group {
    pub name: String,
    /// Repository that publishes this group as a modset.
    repository: Option<String>,
    /// Addon folder names and whether they are ticked.
    addons: Vec<(String, bool)>,
}

#[derive(Clone, Debug)]
pub struct Repository {
    pub name: String,
    protocol: String,
    host: String,
    port: Option<u16>,
    login: String,
    password: String,
    destination: Option<PathBuf>,
}

#[derive(Debug, Default)]
pub struct Report {
    pub added: Vec<String>,
    /// What could not be taken over, and why.
    pub notes: Vec<String>,
    /// Another profile was in use already and still is.
    pub kept_profile: bool,
}

impl Settings {
    pub fn group_count(&self) -> usize {
        let names = self.profiles.iter().flat_map(|profile| &profile.groups);
        names
            .map(|group| &group.name)
            .collect::<std::collections::HashSet<_>>()
            .len()
    }

    /// Points every repository at another download folder.
    pub fn set_destinations(&mut self, folder: &Path) {
        for repository in &mut self.repositories {
            repository.destination = Some(folder.to_owned());
        }
    }

    /// Addon folders of all profiles, each once.
    pub fn folders(&self) -> Vec<&Path> {
        let mut folders: Vec<&Path> = Vec::new();
        for folder in self.profiles.iter().flat_map(|profile| &profile.folders) {
            if !folders.contains(&folder.as_path()) {
                folders.push(folder);
            }
        }
        folders
    }
}

/// The settings folder used last, if Arma3Sync is on this PC. The original keeps
/// its settings where it is installed or unpacked, which can be on any drive.
#[cfg(windows)]
pub fn find() -> Option<PathBuf> {
    let variable = |name| std::env::var_os(name).map(PathBuf::from);
    let mut programs = uninstall_folders();
    programs.extend(drives().iter().flat_map(|drive| search(drive)));
    // Windows moves what an older program writes into Program Files here.
    if let Some(local) = variable("LOCALAPPDATA") {
        let moved = programs
            .iter()
            .map(|folder| {
                let inside = folder.components().skip(2).collect::<PathBuf>();
                local.join("VirtualStore").join(inside)
            })
            .collect::<Vec<_>>();
        programs.extend(moved);
    }
    programs.extend(variable("APPDATA").map(|folder| folder.join("Arma3Sync")));
    programs
        .into_iter()
        .filter_map(|folder| Some((changed(&folder)?, folder)))
        .max_by_key(|(time, _)| *time)
        .map(|(_, folder)| folder)
}

/// Folders called something like Arma3Sync, at most three levels down.
#[cfg(windows)]
fn search(drive: &Path) -> Vec<PathBuf> {
    let skipped = ["windows", "users", "programdata", "$recycle.bin"];
    walkdir::WalkDir::new(drive)
        .min_depth(1)
        .max_depth(3)
        .into_iter()
        .filter_entry(|entry| {
            entry.file_type().is_dir()
                && !skipped.contains(&&*entry.file_name().to_string_lossy().to_lowercase())
        })
        .filter_map(Result::ok)
        .filter(|entry| {
            let name = entry.file_name().to_string_lossy().to_lowercase();
            name.replace([' ', '-', '_'], "").contains("a3sync")
        })
        .map(walkdir::DirEntry::into_path)
        .collect()
}

/// Built-in drives. Network drives and sticks can take long to answer.
#[cfg(windows)]
fn drives() -> Vec<PathBuf> {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetDriveTypeW(root: *const u16) -> u32;
    }
    const FIXED: u32 = 3;
    ('A'..='Z')
        .map(|letter| format!(r"{letter}:\"))
        .filter(|root| {
            let text = root.encode_utf16().chain([0]).collect::<Vec<_>>();
            // SAFETY: `text` ends in a zero and outlives the call.
            unsafe { GetDriveTypeW(text.as_ptr()) == FIXED }
        })
        .map(PathBuf::from)
        .collect()
}

#[cfg(not(windows))]
pub fn find() -> Option<PathBuf> {
    None
}

/// Where installers say they put Arma3Sync.
#[cfg(windows)]
fn uninstall_folders() -> Vec<PathBuf> {
    use std::os::windows::process::CommandExt;
    let key = r"Software\Microsoft\Windows\CurrentVersion\Uninstall";
    [
        ("HKLM", "/reg:32"),
        ("HKLM", "/reg:64"),
        ("HKCU", "/reg:64"),
    ]
    .into_iter()
    .filter_map(|(hive, view)| {
        std::process::Command::new("reg.exe")
            .args(["query", &format!(r"{hive}\{key}"), "/s", "/f", "arma3sync"])
            .args(["/d", view])
            .creation_flags(0x0800_0000)
            .output()
            .ok()
    })
    .flat_map(|output| folders_in(&String::from_utf8_lossy(&output.stdout)))
    .collect()
}

/// Folders of the paths in `reg.exe`'s output: a value is a folder itself, or a
/// program in one, maybe in quotes and with arguments.
#[cfg(windows)]
fn folders_in(output: &str) -> Vec<PathBuf> {
    output
        .lines()
        .filter_map(|line| line.split_once("REG_SZ"))
        .map(|(_, value)| value.trim())
        .flat_map(|value| {
            let path = value
                .strip_prefix('"')
                .and_then(|rest| rest.split('"').next())
                .unwrap_or(value);
            [Some(Path::new(path)), Path::new(path).parent()]
        })
        .flatten()
        .filter(|path| path.is_absolute())
        .map(Path::to_owned)
        .collect()
}

fn configuration_file(folder: &Path) -> Option<PathBuf> {
    [
        folder.join("configuration").join("a3s.cfg"),
        folder
            .join("resources")
            .join("configuration")
            .join("a3s.cfg"),
    ]
    .into_iter()
    .find(|file| file.is_file())
}

fn files(folder: &Path, extension: &str) -> Vec<PathBuf> {
    let mut files = fs::read_dir(folder)
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.is_file()
                && path
                    .file_name()
                    .is_some_and(|name| name.to_string_lossy().ends_with(extension))
        })
        .collect::<Vec<_>>();
    files.sort();
    files
}

fn profile_files(folder: &Path) -> Vec<PathBuf> {
    files(&folder.join("profiles"), ".a3s.profile")
}

/// When Arma3Sync last saved something here. `None` without any settings.
#[cfg(windows)]
fn changed(folder: &Path) -> Option<SystemTime> {
    profile_files(folder)
        .into_iter()
        .chain(configuration_file(folder))
        .filter_map(|file| fs::metadata(file).ok()?.modified().ok())
        .max()
}

/// Reads the settings of the installation or settings folder at `folder`.
pub fn read(folder: &Path) -> Result<Settings, String> {
    let mut settings = Settings {
        folder: folder.to_owned(),
        ..Settings::default()
    };
    let configuration = configuration_file(folder);
    let profiles = profile_files(folder);
    if configuration.is_none() && profiles.is_empty() {
        return Err("That folder holds no Arma3Sync settings".into());
    }
    let object = |file: &Path| {
        let bytes = fs::read(file).map_err(|error| error.to_string())?;
        decode_root(&bytes, MAX_FILE_SIZE).map_err(|error| error.to_string())
    };
    if let Some(file) = configuration {
        match object(&file) {
            Ok(object) => settings.read_configuration(&object),
            Err(error) => settings.problem(&file, &error),
        }
    }
    for file in profiles {
        match object(&file) {
            Ok(object) => settings.profiles.push(read_profile(&object)),
            Err(error) => settings.problem(&file, &error),
        }
    }
    let mut repositories = files(&folder.join("resources").join("ftp"), ".a3s.repository");
    repositories.extend(files(&folder.join("repositories"), ".a3s.repository"));
    // The fork splits its files over the roaming and the local folder.
    let variable = |name| std::env::var_os(name).map(PathBuf::from);
    if let (Some(roaming), Some(local)) = (variable("APPDATA"), variable("LOCALAPPDATA"))
        && folder == roaming.join("Arma3Sync")
    {
        repositories.extend(files(
            &local.join("Arma3Sync").join("repositories"),
            ".a3s.repository",
        ));
    }
    for file in repositories {
        match object(&file).and_then(|sealed| read_repository(&unseal(&sealed)?)) {
            Ok(repository) => settings.repositories.push(repository),
            Err(error) => settings.problem(&file, &error),
        }
    }
    Ok(settings)
}

fn text(object: &ObjectData, field: &str) -> Option<String> {
    optional_string_field(object, field)
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
}

fn flag(object: &ObjectData, field: &str) -> bool {
    matches!(
        object.get_field(field).and_then(Value::primitive),
        Some(PrimitiveType::Boolean(true))
    )
}

/// Objects or strings in a list; an absent list is an empty one.
fn list<'a>(object: &'a ObjectData, field: &str) -> Vec<&'a Value> {
    list_field(object, field).unwrap_or_default()
}

impl Settings {
    fn problem(&mut self, file: &Path, error: &str) {
        let name = file.file_name().unwrap_or_default().to_string_lossy();
        self.problems
            .push(format!("{name} could not be read: {error}"));
    }

    fn read_configuration(&mut self, object: &ObjectData) {
        self.active = text(object, "profileName");
        self.server = text(object, "serverName");
        for server in list(object, "favoriteServers") {
            let Some(server) = server.object_data() else {
                continue;
            };
            let Some(address) = text(server, "ipAddress") else {
                continue;
            };
            let name = text(server, "name").unwrap_or_else(|| address.clone());
            if flag(server, "selected") && self.server.is_none() {
                self.server = Some(name.clone());
            }
            self.servers.push(SavedServer {
                id: String::new(),
                name: name.chars().take(80).collect::<String>().trim().to_owned(),
                address,
                port: int_field(server, "port")
                    .ok()
                    .and_then(|port| port.try_into().ok())
                    .unwrap_or_default(),
                password: optional_string_field(server, "password")
                    .filter(|password| !password.is_empty()),
                teamspeak_url: None,
                ignored_mods: Vec::new(),
            });
        }
    }
}

fn read_profile(object: &ObjectData) -> Profile {
    let mut groups = Vec::new();
    if let Some(tree) = object.get_field("tree").and_then(Value::object_data) {
        read_groups(tree, "", &mut groups);
    }
    let strings = |field| {
        list(object, field)
            .into_iter()
            .filter_map(Value::string)
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    let launcher = object
        .get_field("launcherOptions")
        .and_then(Value::object_data);
    let executable = launcher.and_then(|options| text(options, "arma3ExePath"));
    Profile {
        name: text(object, "name").unwrap_or_else(|| "Arma3Sync".into()),
        groups,
        folders: strings("addonSearchDirectories")
            .into_iter()
            .map(PathBuf::from)
            .collect(),
        player: launcher.and_then(|options| text(options, "gameProfile")),
        order: strings("addonNamesByPriority")
            .iter()
            .map(|name| name.to_lowercase())
            .collect(),
        options: read_options(launcher, text(object, "additionalParameters")),
        game: executable.and_then(|path| Some(Path::new(&path).parent()?.to_owned())),
    }
}

/// Arma3Sync nests groups; Stepoff's are flat, so an inner one gets its
/// parents' names in front.
fn read_groups(directory: &ObjectData, path: &str, groups: &mut Vec<Group>) {
    let children = list(directory, "list");
    let children = children.into_iter().filter_map(Value::object_data);
    let (leaves, directories): (Vec<_>, Vec<_>) =
        children.partition(|child| child.class_name().ends_with(".TreeLeaf"));
    let addons = leaves
        .into_iter()
        .filter_map(|leaf| Some((text(leaf, "name")?, flag(leaf, "selected"))))
        .collect::<Vec<_>>();
    if !addons.is_empty() {
        let event = directory
            .get_field("modsetType")
            .and_then(Value::enum_data)
            .is_some_and(|(_, value)| value == "EVENT");
        groups.push(Group {
            name: if path.is_empty() { "Arma3Sync" } else { path }.to_owned(),
            repository: text(directory, "modsetRepositoryName").filter(|_| event),
            addons,
        });
    }
    for child in directories {
        let name = text(child, "name").unwrap_or_else(|| "Group".into());
        let path = if path.is_empty() {
            name
        } else {
            format!("{path} - {name}")
        };
        read_groups(child, &path, groups);
    }
}

fn read_options(options: Option<&ObjectData>, extra: Option<String>) -> LauncherSettings {
    let on = |field| options.is_some_and(|options| flag(options, field));
    let value = |field| options.and_then(|options| text(options, field));
    let extra = launcher_options::split_arguments(&extra.unwrap_or_default());
    let mut settings = LauncherSettings {
        battleye: value("arma3ExePath")
            .is_some_and(|path| path.to_lowercase().ends_with("arma3battleye.exe")),
        skip_intro: extra
            .iter()
            .any(|item| item.eq_ignore_ascii_case("-skipIntro")),
        no_splash: on("noSplashScreen"),
        no_pause: on("noPause"),
        show_script_errors: on("showScriptErrors"),
        world_empty: on("defaultWorld"),
        file_patching: on("filePatching"),
        check_signatures: on("checkSignatures"),
        enable_ht: on("enableHT"),
        huge_pages: on("hugePages"),
        windowed: on("windowMode"),
        no_logs: on("nologs"),
        cpu_count: options
            .and_then(|options| int_field(options, "cpuCountSelection").ok())
            .and_then(|count| count.try_into().ok())
            .filter(|count| *count > 0),
        ex_threads: value("exThreadsSelection").and_then(|value| value.parse().ok()),
        max_memory: value("maxMemorySelection").and_then(|value| value.parse().ok()),
        malloc: value("mallocSelection"),
        ..LauncherSettings::default()
    };
    let known = launcher_options::arguments(&settings);
    settings.extra_arguments = extra
        .into_iter()
        .filter(|item| !known.iter().any(|known| known.eq_ignore_ascii_case(item)))
        .collect();
    settings
}

/// Opens a `javax.crypto.SealedObject`: AES in ECB mode with PKCS #5 padding.
fn unseal(sealed: &ObjectData) -> Result<ObjectData, String> {
    let Some(Value::PrimitiveArray(bytes)) = sealed.get_field("encryptedContent") else {
        return Err("it is not an encrypted repository".into());
    };
    let mut bytes = bytes
        .iter()
        .map(|item| match item {
            PrimitiveType::Byte(byte) => *byte,
            _ => 0,
        })
        .collect::<Vec<_>>();
    if bytes.is_empty() || !bytes.len().is_multiple_of(16) {
        return Err("its encrypted part is damaged".into());
    }
    let cipher = aes::Aes128::new(&REPOSITORY_KEY.into());
    for block in bytes.as_chunks_mut::<16>().0 {
        cipher.decrypt_block(block.into());
    }
    let padding = usize::from(bytes.last().copied().unwrap_or_default());
    if !(1..=16).contains(&padding) {
        return Err("it uses another encryption key".into());
    }
    bytes.truncate(bytes.len() - padding);
    let mut parser = Parser::new(Cursor::new(bytes)).map_err(|error| error.to_string())?;
    match parser.read().map_err(|error| error.to_string())? {
        Content::Object(Value::Object(object)) => Ok(object),
        _ => Err("it holds something else".into()),
    }
}

fn read_repository(object: &ObjectData) -> Result<Repository, String> {
    let protocol = object
        .get_field("protocole")
        .and_then(Value::object_data)
        .ok_or("it has no address")?;
    Ok(Repository {
        name: text(object, "name").ok_or("it has no name")?,
        protocol: protocol
            .get_field("protocolType")
            .and_then(Value::enum_data)
            .map(|(_, value)| value.to_owned())
            .unwrap_or_default(),
        host: text(protocol, "url").ok_or("it has no address")?,
        port: text(protocol, "port").and_then(|port| port.parse().ok()),
        login: text(protocol, "login")
            .filter(|login| !login.eq_ignore_ascii_case("anonymous"))
            .unwrap_or_default(),
        password: optional_string_field(protocol, "password").unwrap_or_default(),
        destination: text(object, "defaultDownloadLocation").map(PathBuf::from),
    })
}

impl Repository {
    /// The address Stepoff saves. FTP names the server itself; HTTPS has the
    /// auto-config file that Arma3Sync puts into every repository.
    fn address(&self) -> Result<String, String> {
        let (scheme, file) = match self.protocol.as_str() {
            "FTP" => ("ftp", ""),
            "HTTP" => ("http", "/.a3s/autoconfig"),
            "HTTPS" => ("https", "/.a3s/autoconfig"),
            other => return Err(format!("Stepoff cannot sync over {other}")),
        };
        let host = self.host.trim_end_matches('/');
        let mut url = url::Url::parse(&format!("{scheme}://{host}{file}"))
            .map_err(|_| "its address is not valid".to_owned())?;
        let login = self.login.as_str();
        let password = (!login.is_empty() && !self.password.is_empty()).then_some(&*self.password);
        url.set_port(self.port)
            .and_then(|()| url.set_username(login))
            .and_then(|()| url.set_password(password))
            .map_err(|()| "its address is not valid".to_owned())?;
        Ok(url.into())
    }
}

/// Unique IDs for what one import adds.
struct Ids(u128, usize);

impl Ids {
    fn next(&mut self) -> String {
        self.1 += 1;
        format!("a3s-{:x}-{}", self.0, self.1)
    }
}

/// `name`, or the first variation of it that is still free.
fn free_name<'a>(name: &str, longest: usize, taken: impl Iterator<Item = &'a String>) -> String {
    let taken = taken
        .map(|name| name.to_lowercase())
        .collect::<std::collections::HashSet<_>>();
    let clean = name.replace(char::is_control, " ");
    let base = clean.trim().chars().take(longest - 20).collect::<String>();
    let base = match base.trim() {
        "" => "Arma3Sync",
        base => base,
    };
    std::iter::once(base.to_owned())
        .chain(std::iter::once(format!("{base} (Arma3Sync)")))
        .chain((2..).map(|number| format!("{base} (Arma3Sync) {number}")))
        .find(|name| !taken.contains(&name.to_lowercase()))
        .unwrap_or_default()
}

/// Adds everything Stepoff does not have yet. What it has stays as it is, so
/// importing twice adds nothing new. Without any setup of its own, Stepoff also
/// takes over which profile is in use.
pub fn import(settings: &Settings) -> Result<Report, String> {
    let mut groups = addon_groups::list()?;
    let mut profiles = launcher_profiles::load()?;
    let mut live = launcher_options::load()?;
    let selection = launch_selection::load()?;
    let known_sources = sources::list()?;
    let mut saved = repository_store::list()?;
    // Stepoff connects the Workshop by itself.
    let fresh = known_sources
        .iter()
        .all(|source| source.kind == sources::SourceKind::Workshop)
        && saved.is_empty()
        && live.servers.is_empty()
        && profiles.profiles.len() == 1
        && groups.iter().all(|group| group.addon_ids.is_empty());

    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let mut ids = Ids(stamp.as_nanos(), 0);
    let mut notes = settings.problems.clone();
    let mut counts = [0usize; 5];

    // Folders first: they decide what an addon's ID is.
    let mut finder = Finder::new(settings);
    let folders = settings
        .folders()
        .into_iter()
        .map(Path::to_owned)
        .collect::<Vec<_>>();
    for folder in &folders {
        if !folder.is_dir() {
            notes.push(format!("Addon folder not found: {}", folder.display()));
            continue;
        }
        let before = sources::list()?.len();
        match sources::add(&folder.to_string_lossy()) {
            Ok(after) => counts[0] += usize::from(after.len() > before),
            Err(error) if error.contains("already configured") => {}
            Err(error) => notes.push(format!("{}: {error}", folder.display())),
        }
    }

    let game = crate::steam::discover_arma()
        .map(|arma| arma.game_directory)
        .filter(|folder| folder.join(crate::game_launch::GAME).is_file());
    for repository in &settings.repositories {
        let name = &repository.name;
        if saved
            .iter()
            .any(|item| item.name.eq_ignore_ascii_case(name))
        {
            continue;
        }
        let destination = repository.destination.as_deref().or(game.as_deref());
        let Some(destination) = destination.or(folders.first().map(PathBuf::as_path)) else {
            notes.push(format!("Repository {name}: it has no download folder"));
            continue;
        };
        let added = repository.address().and_then(|address| {
            let known = saved.iter().any(|item| item.autoconfig_url == address);
            if known {
                return Ok(None);
            }
            repository_store::add(
                name.clone(),
                address,
                destination.to_string_lossy().into_owned(),
            )
            .map(Some)
        });
        match added {
            Ok(Some(list)) => {
                saved = list;
                counts[1] += 1;
            }
            Ok(None) => {}
            Err(error) => notes.push(format!("Repository {name}: {error}")),
        }
    }

    let mut chosen_server = None;
    for server in &settings.servers {
        let known = live
            .servers
            .iter()
            .find(|item| {
                item.address.eq_ignore_ascii_case(&server.address) && item.port == server.port
            })
            .map(|item| item.id.clone());
        let id = known.unwrap_or_else(|| ids.next());
        if !live.servers.iter().any(|item| item.id == id) {
            let mut with = live.clone();
            with.servers.push(SavedServer {
                id: id.clone(),
                ..server.clone()
            });
            if let Err(error) = launcher_options::check(&with) {
                notes.push(format!("Server {}: {error}", server.name));
                continue;
            }
            live = with;
            counts[2] += 1;
        }
        if settings.server.as_ref() == Some(&server.name) {
            chosen_server = Some(id);
        }
    }

    if fresh {
        // The empty group Stepoff starts with.
        groups.clear();
    }
    let mut imported = Vec::new();
    for profile in &settings.profiles {
        let mut chosen = LaunchSelection {
            selected_server_id: chosen_server.clone(),
            ..LaunchSelection::default()
        };
        let mut by_name = HashMap::new();
        for group in &profile.groups {
            let source = group.repository.as_ref().and_then(|name| {
                let repository = saved
                    .iter()
                    .find(|item| item.name.eq_ignore_ascii_case(name))?;
                Some((repository, group.name.clone()))
            });
            let home = source
                .as_ref()
                .map(|(item, _)| Path::new(&item.destination));
            let (mut addon_ids, mut unticked) = (Vec::new(), Vec::new());
            for (name, ticked) in &group.addons {
                let id = finder.id(name, home);
                if addon_ids.contains(&id) {
                    continue;
                }
                if !ticked {
                    unticked.push(id.clone());
                }
                by_name.insert(name.to_lowercase(), id.clone());
                addon_ids.push(id);
            }
            let same = groups.iter().find(|item| {
                item.addon_ids == addon_ids
                    && (item.name == group.name
                        || item
                            .name
                            .starts_with(&format!("{} (Arma3Sync)", group.name)))
            });
            let id = match same {
                Some(group) => group.id.clone(),
                None => {
                    let id = ids.next();
                    groups.push(AddonGroup {
                        id: id.clone(),
                        name: free_name(&group.name, 100, groups.iter().map(|item| &item.name)),
                        addon_ids: addon_ids.clone(),
                        source: source.map(|(item, modset_name)| GroupSource {
                            repository_id: item.id.clone(),
                            modset_name,
                        }),
                    });
                    counts[3] += 1;
                    id
                }
            };
            if unticked.len() < addon_ids.len() {
                chosen.set_active(&id, true);
                if !unticked.is_empty() {
                    chosen.disabled.insert(id, unticked);
                }
            }
        }
        chosen.load_order = profile
            .order
            .iter()
            .filter_map(|name| by_name.get(name).cloned())
            .collect();
        if let Some(player) = &profile.player {
            if launcher_options::validate_profile(player).is_ok() {
                chosen.player_profile = Some(player.clone());
                let known = &mut live.player_profiles;
                if !known.iter().any(|item| item.eq_ignore_ascii_case(player)) {
                    known.push(player.clone());
                }
            } else {
                notes.push(format!("Player profile not usable: {player}"));
            }
        }
        let options = usable_options(profile, &mut notes);
        imported.push((profile, chosen, options));
    }

    if let Some(folder) = settings
        .profiles
        .iter()
        .filter_map(|profile| profile.game.as_ref())
        .find(|folder| folder.join(crate::game_launch::GAME).is_file())
        && crate::steam::discover_arma()
            .is_none_or(|arma| !arma.game_directory.join(crate::game_launch::GAME).is_file())
    {
        live.game_directory = Some(folder.to_string_lossy().into_owned());
    }

    if groups.is_empty() {
        groups = addon_groups::list()?;
    }
    addon_groups::save(groups)?;

    let mut now = selection;
    if fresh && !imported.is_empty() {
        profiles = LauncherProfiles {
            active: String::new(),
            profiles: Vec::new(),
        };
    }
    for (profile, chosen, options) in imported {
        let same = profiles.profiles.iter().any(|item| {
            same_setup(&item.selection, &chosen)
                && same_setup(&item.options, &options)
                && item.name.starts_with(&profile.name)
        });
        if same {
            continue;
        }
        let id = ids.next();
        let names = profiles.profiles.iter().map(|item| &item.name);
        let name = free_name(&profile.name, 60, names);
        let used = settings.active.as_ref() == Some(&profile.name);
        if fresh && (used || profiles.active.is_empty()) {
            profiles.active = id.clone();
            live = live.with_startup_options(&options);
            now = chosen.clone();
        }
        profiles.profiles.push(LauncherProfile {
            id,
            name,
            selection: chosen,
            options,
        });
        counts[4] += 1;
    }
    launcher_options::store(&live)?;
    launch_selection::save(now)?;
    launcher_profiles::save(&profiles)?;

    let labels = [
        "addon folder",
        "repository",
        "server",
        "addon group",
        "profile",
    ];
    let added = labels
        .into_iter()
        .zip(counts)
        .filter(|(_, count)| *count > 0)
        .map(|(label, count)| match (count, label) {
            (1, _) => format!("1 {label}"),
            (_, "repository") => format!("{count} repositories"),
            _ => format!("{count} {label}s"),
        })
        .collect();
    Ok(Report {
        added,
        notes,
        kept_profile: !fresh && counts[4] > 0,
    })
}

fn same_setup<T: serde::Serialize>(left: &T, right: &T) -> bool {
    matches!((toml::to_string(left), toml::to_string(right)), (Ok(left), Ok(right)) if left == right)
}

/// Leaves out what Stepoff would refuse to save.
fn usable_options(profile: &Profile, notes: &mut Vec<String>) -> LauncherSettings {
    let mut options = LauncherSettings {
        extra_arguments: Vec::new(),
        ..profile.options.clone()
    };
    if let Err(error) = launcher_options::check(&options) {
        notes.push(format!("Startup options of {}: {error}", profile.name));
        options = LauncherSettings::default();
    }
    for argument in &profile.options.extra_arguments {
        options.extra_arguments.push(argument.clone());
        if launcher_options::check(&options).is_err() {
            options.extra_arguments.pop();
            notes.push(format!("Startup parameter left out: {argument}"));
        }
    }
    LauncherSettings::default().with_startup_options(&options)
}

/// Finds addon folders by the name Arma3Sync knows them under.
struct Finder {
    folders: Vec<PathBuf>,
    /// Folders further down, filled when a name is not found directly.
    nested: Option<HashMap<String, PathBuf>>,
}

impl Finder {
    fn new(settings: &Settings) -> Self {
        Self {
            folders: settings.folders().into_iter().map(Path::to_owned).collect(),
            nested: None,
        }
    }

    fn direct(&self, name: &str) -> Option<PathBuf> {
        self.folders
            .iter()
            .map(|folder| folder.join(name))
            .find(|path| path.is_dir())
    }

    /// An addon in a subfolder of a search folder.
    fn nested(&mut self, name: &str) -> Option<PathBuf> {
        let folders = &self.folders;
        let nested = self.nested.get_or_insert_with(|| {
            let mut nested = HashMap::new();
            for path in folders.iter().flat_map(|folder| sources::mods_in(folder)) {
                if let Some(name) = path.file_name() {
                    let name = name.to_string_lossy().to_lowercase();
                    nested.entry(name).or_insert(path);
                }
            }
            nested
        });
        nested.get(&name.to_lowercase()).cloned()
    }

    /// Stepoff's ID for an addon. One that is not on disk is expected in `home`,
    /// or else in the first search folder.
    fn id(&mut self, name: &str, home: Option<&Path>) -> String {
        if crate::dlc::is_handle(name) {
            return format!("dlc:{}", name.to_lowercase());
        }
        let path = self
            .direct(name)
            .or_else(|| self.nested(name))
            .and_then(|path| fs::canonicalize(path).ok())
            .unwrap_or_else(|| {
                let home = home.or(self.folders.first().map(PathBuf::as_path));
                let home = home.unwrap_or(Path::new(""));
                fs::canonicalize(home)
                    .unwrap_or_else(|_| home.to_owned())
                    .join(name)
            });
        format!("path:{}", path.display())
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn finds_folders_on_any_drive() {
        let drive = tempfile::tempdir().unwrap();
        for folder in [
            "Games/Arma/ArmA3Sync-1-7-108",
            "a3 sync",
            "Users/arma3sync",
            "x/y/z/a3sync",
        ] {
            std::fs::create_dir_all(drive.path().join(folder)).unwrap();
        }
        let mut found = search(drive.path());
        found.sort();
        let expected = ["Games/Arma/ArmA3Sync-1-7-108", "a3 sync"];
        assert_eq!(found, expected.map(|folder| drive.path().join(folder)));
        assert!(!drives().is_empty());
    }

    #[test]
    fn reads_folders_from_the_registry() {
        let output = "HKEY_LOCAL_MACHINE\\X\r\n    DisplayName    REG_SZ    Arma3Sync\r\n    \
            UninstallString    REG_SZ    \"D:\\My Games\\Arma3Sync\\uninstall.exe\" /x\r\n    \
            InstallLocation    REG_SZ    E:\\Tools\\Arma3Sync\\\r\n";
        let folders = folders_in(output);
        assert!(folders.contains(&r"D:\My Games\Arma3Sync".into()));
        assert!(folders.contains(&r"E:\Tools\Arma3Sync".into()));
    }
}
