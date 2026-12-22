use crate::{
    components,
    confirmation::{SteamLog, wait_for_running},
    vdf::{self, Value},
};
use serde::Serialize;
use std::{
    collections::{BTreeMap, HashSet},
    env, fs, io,
    path::{Component, Path, PathBuf},
    process::{Command, Stdio},
    sync::{Arc, Mutex},
    time::Duration,
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Client {
    Native,
    Flatpak,
}

#[derive(Clone)]
pub struct SteamLibrary {
    pub(crate) roots: Vec<(PathBuf, Client)>,
    pub(crate) samples: Arc<Mutex<crate::downloads::Samples>>,
    pub(crate) runs: Arc<Mutex<crate::lifecycle::Runs>>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Game {
    pub appid: u32,
    pub name: String,
    pub installed: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub owned: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub library_cached: Option<bool>,
    #[serde(skip)]
    pub last_owner: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub download: Option<crate::downloads::Download>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cover_url: Option<String>,
    #[serde(skip)]
    pub client: Client,
    #[serde(skip)]
    pub content_log: PathBuf,
}

pub fn appid(value: &str) -> Option<u32> {
    if value.is_empty() || !value.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let id = value.parse::<u32>().ok()?;
    (id > 0 && id.to_string() == value).then_some(id)
}

impl SteamLibrary {
    pub fn current_user() -> io::Result<Self> {
        let home = env::var_os("HOME")
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
            .ok_or_else(|| {
                io::Error::other("HOME must be an absolute path for the current desktop user")
            })?;
        let xdg = env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .filter(|path| path.is_absolute());
        Ok(Self::for_user(&home, xdg.as_deref()))
    }

    pub fn for_user(home: &Path, xdg: Option<&Path>) -> Self {
        let data = xdg
            .map(Path::to_path_buf)
            .unwrap_or_else(|| home.join(".local/share"));
        Self {
            samples: Arc::new(Mutex::new(Default::default())),
            runs: Arc::new(Mutex::new(Default::default())),
            roots: vec![
                (data.join("Steam"), Client::Native),
                (home.join(".steam/steam"), Client::Native),
                (home.join(".steam/root"), Client::Native),
                (home.join(".steam/debian-installation"), Client::Native),
                (
                    home.join(".var/app/com.valvesoftware.Steam/.local/share/Steam"),
                    Client::Flatpak,
                ),
                (
                    home.join(".var/app/com.valvesoftware.Steam/.steam/steam"),
                    Client::Flatpak,
                ),
            ],
        }
    }

    /// Rescan on every request, including immediately before each launch.
    pub fn scan(&self) -> io::Result<Vec<Game>> {
        Ok(self
            .scan_local()?
            .into_iter()
            .filter(|game| game.installed && game.download.is_none())
            .collect())
    }

    pub fn scan_local(&self) -> io::Result<Vec<Game>> {
        let mut libraries = Vec::new();
        let mut seen = HashSet::new();
        for (root, client) in &self.roots {
            let content_log = root.join("logs/content_log.txt");
            add_library(
                &mut libraries,
                &mut seen,
                root.join("steamapps"),
                *client,
                &content_log,
            )?;
            for file in [
                root.join("steamapps/libraryfolders.vdf"),
                root.join("config/libraryfolders.vdf"),
            ] {
                let Some(document) = read_document(&file)? else {
                    continue;
                };
                let Some(folders) = vdf::field(&document, "libraryfolders").and_then(Value::object)
                else {
                    continue;
                };
                for (key, value) in folders {
                    if key.is_empty() || !key.bytes().all(|c| c.is_ascii_digit()) {
                        continue;
                    }
                    let path = value.text().or_else(|| {
                        value
                            .object()
                            .and_then(|object| vdf::field(object, "path"))
                            .and_then(Value::text)
                    });
                    if let Some(path) = path.filter(|path| Path::new(path).is_absolute()) {
                        add_library(
                            &mut libraries,
                            &mut seen,
                            Path::new(path).join("steamapps"),
                            *client,
                            &content_log,
                        )?;
                    }
                }
            }
        }
        let mut games = BTreeMap::new();
        for (steamapps, client, content_log) in libraries {
            for entry in fs::read_dir(&steamapps)? {
                let path = entry?.path();
                let Some(id) = path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .and_then(|name| name.strip_prefix("appmanifest_"))
                    .and_then(|name| name.strip_suffix(".acf"))
                    .and_then(appid)
                else {
                    continue;
                };
                let Some(document) = read_document(&path)? else {
                    continue;
                };
                let Some(state) = vdf::field(&document, "AppState").and_then(Value::object) else {
                    continue;
                };
                let text = |key| vdf::field(state, key).and_then(Value::text);
                if text("appid").and_then(appid) != Some(id) {
                    continue;
                }
                let Some(flags) = text("StateFlags").and_then(|value| value.parse::<u32>().ok())
                else {
                    continue;
                };
                let Some(name) = text("name").map(str::trim).filter(|name| !name.is_empty()) else {
                    continue;
                };
                let Some(directory) =
                    text("installdir").filter(|directory| safe_relative(directory))
                else {
                    continue;
                };
                if components::is_service(id, name, directory, state) {
                    continue;
                }
                let common = steamapps.join("common");
                let installed = if let Some(common) = existing_directory(&common)? {
                    existing_directory(&common.join(directory))?
                        .is_some_and(|install| install.starts_with(&common) && install != common)
                        && flags & 4 != 0
                } else {
                    false
                };
                let download =
                    crate::downloads::from_manifest(id, state, flags, installed, &self.samples);
                if !installed && download.is_none() {
                    continue;
                }
                games.entry(id).or_insert(Game {
                    appid: id,
                    name: name.to_owned(),
                    installed,
                    owned: None,
                    library_cached: None,
                    last_owner: text("LastOwner").map(str::to_owned),
                    download,
                    cover_url: None,
                    client,
                    content_log: content_log.clone(),
                });
            }
        }
        let mut games: Vec<_> = games.into_values().collect();
        games.sort_by(|a, b| {
            a.name
                .to_lowercase()
                .cmp(&b.name.to_lowercase())
                .then(a.appid.cmp(&b.appid))
        });
        Ok(games)
    }
}

fn safe_relative(directory: &str) -> bool {
    !directory.is_empty()
        && Path::new(directory)
            .components()
            .all(|part| matches!(part, Component::Normal(_)))
}

fn existing_directory(path: &Path) -> io::Result<Option<PathBuf>> {
    match fs::canonicalize(path) {
        Ok(path) => Ok(path.is_dir().then_some(path)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

fn add_library(
    libraries: &mut Vec<(PathBuf, Client, PathBuf)>,
    seen: &mut HashSet<PathBuf>,
    path: PathBuf,
    client: Client,
    content_log: &Path,
) -> io::Result<()> {
    if let Some(path) = existing_directory(&path)? {
        if seen.insert(path.clone()) {
            libraries.push((path, client, content_log.to_owned()));
        }
    }
    Ok(())
}

pub(crate) fn read_document(path: &Path) -> io::Result<Option<vdf::Object>> {
    let contents = match fs::metadata(path) {
        Ok(metadata) if metadata.len() > 4 * 1024 * 1024 => {
            eprintln!("Skipping oversized Steam file: {}", path.display());
            return Ok(None);
        }
        Ok(_) => match fs::read_to_string(path) {
            Ok(contents) => contents,
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::NotFound | io::ErrorKind::InvalidData
                ) =>
            {
                return Ok(None);
            }
            Err(error) => return Err(error),
        },
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    match vdf::parse(&contents) {
        Ok(document) => Ok(Some(document)),
        Err(error) => {
            eprintln!("Skipping invalid Steam file {}: {error}", path.display());
            Ok(None)
        }
    }
}

#[derive(Debug, PartialEq)]
pub enum LaunchOutcome {
    Confirmed,
    Unconfirmed,
}

pub trait Launcher: Send + Sync {
    fn launch(&self, game: &Game) -> io::Result<LaunchOutcome>;
    fn install(&self, _game: &Game) -> io::Result<()> {
        Err(io::Error::other("Installation unavailable"))
    }
}

pub struct SteamLauncher;

pub fn launch_command(game: &Game) -> Command {
    let mut command = steam_command(game.client);
    command
        .arg("-silent")
        .arg("-applaunch")
        .arg(game.appid.to_string());
    command
}

pub fn install_command(game: &Game) -> Command {
    let mut command = steam_command(game.client);
    command.arg("-silent").arg(format!("steam://install/{}", game.appid));
    command
}

fn steam_command(client: Client) -> Command {
    let mut command = match client {
        Client::Native => Command::new("steam"),
        Client::Flatpak => {
            let mut command = Command::new("flatpak");
            command.args(["run", "com.valvesoftware.Steam"]);
            command
        }
    };
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    command
}

impl Launcher for SteamLauncher {
    fn install(&self, game: &Game) -> io::Result<()> {
        let mut child = install_command(game).spawn()?;
        std::thread::spawn(move || {
            let _ = child.wait();
        });
        Ok(())
    }
    fn launch(&self, game: &Game) -> io::Result<LaunchOutcome> {
        // No shell, URI handlers, manifest executables or client-supplied arguments.
        let log = SteamLog::snapshot(&game.content_log)?;
        let mut child = launch_command(game).spawn()?;
        let result = wait_for_running(log, game.appid, Duration::from_secs(60), || {
            if child.try_wait()?.is_some_and(|status| !status.success()) {
                return Err(io::Error::other(
                    "Steam launch command exited unsuccessfully",
                ));
            }
            Ok(())
        });
        std::thread::spawn(move || {
            let _ = child.wait();
        });
        result.map(|confirmed| {
            if confirmed {
                LaunchOutcome::Confirmed
            } else {
                LaunchOutcome::Unconfirmed
            }
        })
    }
}
