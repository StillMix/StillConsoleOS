use crate::{
    components,
    steam::{Client, Game, SteamLibrary, read_document},
    vdf::{self, Value},
};
use serde::Serialize;
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

const STEAM_ID_BASE: u64 = 76561197960265728;
const PARTIAL: &str = "Показан неполный локальный кэш выбранного аккаунта Steam. Выбор аккаунта не подтверждает авторизацию в клиенте. Эти файлы содержат историю и метаданные, но не полный проверяемый список действующих лицензий; наличие записи не подтверждает владение. Получить все принадлежащие игры только из этих файлов нельзя.";

#[derive(Clone, Serialize)]
pub struct Catalog {
    pub games: Vec<Game>,
    pub owned_available: bool,
    pub local_available: bool,
    pub account_id: Option<String>,
    pub limitation: Option<String>,
    pub source: &'static str,
}
struct Account {
    id: String,
    user: u32,
    root: PathBuf,
    client: Client,
}

impl SteamLibrary {
    fn account(&self) -> Result<Account, String> {
        let mut selected: Option<Account> = None;
        let mut found = false;
        for (root, client) in &self.roots {
            let data = read_document(&root.join("config/loginusers.vdf")).map_err(|_| {
                "Steam: нет доступа к config/loginusers.vdf текущего пользователя ОС.".to_owned()
            })?;
            let Some(data) = data else {
                continue;
            };
            found = true;
            let Some(users) = vdf::field(&data, "users").and_then(Value::object) else {
                continue;
            };
            for (id, value) in users {
                let Some(metadata) = value.object() else {
                    continue;
                };
                let recent = vdf::field(metadata, "MostRecent");
                let Some(user) = id
                    .parse::<u64>()
                    .ok()
                    .and_then(|id| id.checked_sub(STEAM_ID_BASE))
                    .and_then(|id| u32::try_from(id).ok())
                    .filter(|id| *id != 0)
                else {
                    continue;
                };
                if recent.and_then(Value::text) != Some("1") {
                    // Missing marker is different from an explicit MostRecent=0.
                    if recent.is_some() || users.len() != 1 || !single_userdata_matches(root, user)?
                    {
                        continue;
                    }
                }
                if selected.as_ref().is_some_and(|account| account.id != *id) {
                    return Err("Steam: в локальных клиентах выбраны разные аккаунты; текущий аккаунт нельзя определить однозначно.".into());
                }
                if selected.is_none() {
                    selected = Some(Account {
                        id: id.clone(),
                        user,
                        root: root.clone(),
                        client: *client,
                    });
                }
            }
        }
        selected.ok_or_else(|| if found {
            "Steam: нет однозначного выбора аккаунта: нужен MostRecent=1 либо единственный SteamID64 без MostRecent с единственной соответствующей папкой userdata. Авторизация по кэшу не определяется.".into()
        } else {
            "Официальный Steam текущего пользователя не обнаружен: отсутствует читаемый config/loginusers.vdf в стандартных каталогах native/Flatpak. Вход в Steam на этом хосте локально не подтверждён.".into()
        })
    }

    pub async fn library_catalog(&self) -> std::io::Result<Catalog> {
        let library = self.clone();
        tokio::task::spawn_blocking(move || {
            library
                .local_catalog()
                .map(|catalog| crate::vm_catalog::apply(&library, catalog))
        })
        .await
        .map_err(std::io::Error::other)?
    }

    fn local_catalog(&self) -> std::io::Result<Catalog> {
        let mut games: BTreeMap<_, _> = self
            .scan_local()?
            .into_iter()
            .map(|game| (game.appid, game))
            .collect();
        let account = match self.account() {
            Ok(account) => account,
            Err(blocker) => {
                return Ok(Catalog {
                    games: games.into_values().collect(),
                    owned_available: false,
                    local_available: false,
                    account_id: None,
                    limitation: Some(blocker),
                    source: "local-cache",
                });
            }
        };
        // Account-scoped display cache only. Never read localconfig/apptickets, licensecache,
        // htmlcache, cookies, tokens, ssfn files or another user's userdata directory.
        let cache = account
            .root
            .join("userdata")
            .join(account.user.to_string())
            .join("config");
        let (entries, cache_error) = match cache_entries(&cache) {
            Ok(entries) => (entries, None),
            Err(_) => (
                BTreeMap::new(),
                Some("Не удалось прочитать локальный кэш библиотеки этого аккаунта."),
            ),
        };
        for game in games.values_mut() {
            if game.last_owner.as_deref() == Some(account.id.as_str()) {
                game.library_cached = Some(true);
            }
        }
        for (id, name) in entries {
            let name = name.unwrap_or_else(|| {
                games
                    .get(&id)
                    .map(|game| game.name.clone())
                    .unwrap_or_else(|| format!("Steam AppID {id}"))
            });
            if components::is_service(id, &name, "", &vec![]) {
                continue;
            }
            let game = games.entry(id).or_insert(Game {
                appid: id,
                name,
                installed: false,
                owned: None,
                library_cached: Some(true),
                last_owner: None,
                download: None,
                cover_url: None,
                client: account.client,
                content_log: account.root.join("logs/content_log.txt"),
            });
            game.library_cached = Some(true);
        }
        let available = games.values().any(|game| game.library_cached == Some(true));
        let detail = cache_error.unwrap_or(if available { "" } else { "В userdata выбранного аккаунта нет доступных записей librarycache/sharedconfig и нет совпадающего LastOwner в манифестах. После заполнения кэша клиентом список обновится автоматически." });
        let mut games: Vec<_> = games.into_values().collect();
        games.sort_by_key(|game| game.name.to_lowercase());
        Ok(Catalog {
            games,
            owned_available: false,
            local_available: available,
            account_id: Some(account.id),
            limitation: Some(format!("{PARTIAL} {detail}")),
            source: "local-cache",
        })
    }
}

fn single_userdata_matches(root: &Path, user: u32) -> Result<bool, String> {
    let entries = match fs::read_dir(root.join("userdata")) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(_) => {
            return Err(
                "Steam: нет доступа к userdata для проверки аккаунта без MostRecent.".into(),
            );
        }
    };
    let mut accounts = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|_| "Steam: не удалось прочитать список userdata.".to_owned())?;
        if !entry.path().is_dir() {
            continue;
        }
        if let Some(id) = entry.file_name().to_str().and_then(|name| {
            name.parse::<u32>()
                .ok()
                .filter(|id| *id != 0 && id.to_string() == name)
        }) {
            accounts.push(id);
        }
    }
    Ok(accounts == [user])
}

fn cache_entries(config: &Path) -> std::io::Result<BTreeMap<u32, Option<String>>> {
    let mut entries = BTreeMap::new();
    // Roaming library preferences are scoped to this AccountID; they are not a license list.
    if let Some(data) = read_document(&config.join("sharedconfig.vdf"))? {
        let mut node = &data;
        for key in [
            "UserRoamingConfigStore",
            "Software",
            "Valve",
            "Steam",
            "apps",
        ] {
            match vdf::field(node, key).and_then(Value::object) {
                Some(next) => node = next,
                None => {
                    node = &data;
                    break;
                }
            }
        }
        if !std::ptr::eq(node, &data) {
            for (id, value) in node {
                if let Some(id) = crate::steam::appid(id) {
                    entries.insert(
                        id,
                        value
                            .object()
                            .and_then(|data| vdf::field(data, "name"))
                            .and_then(Value::text)
                            .filter(|name| !name.trim().is_empty())
                            .map(str::to_owned),
                    );
                }
            }
        }
    }
    let directory = match fs::read_dir(config.join("librarycache")) {
        Ok(directory) => directory,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(entries),
        Err(error) => return Err(error),
    };
    for entry in directory {
        let path = entry?.path();
        let Some(id) = path
            .file_name()
            .and_then(|name| name.to_str())
            .and_then(|name| name.strip_suffix(".json"))
            .and_then(crate::steam::appid)
        else {
            continue;
        };
        if !path.is_file() || fs::metadata(&path)?.len() > 4 * 1024 * 1024 {
            continue;
        }
        let data = fs::read_to_string(path)?;
        let mut valid = false;
        let mut name = None;
        for document in serde_json::Deserializer::from_str(&data).into_iter::<serde_json::Value>() {
            let Ok(document) = document else {
                break;
            };
            valid = true;
            name = json_name(&document, id).or(name);
        }
        if valid {
            entries
                .entry(id)
                .and_modify(|previous| {
                    if name.is_some() {
                        *previous = name.clone();
                    }
                })
                .or_insert(name);
        }
    }
    Ok(entries)
}

fn json_name(value: &serde_json::Value, id: u32) -> Option<String> {
    match value {
        serde_json::Value::Object(object) => {
            let matches_id = object
                .get("appid")
                .or_else(|| object.get("unAppID"))
                .and_then(|value| {
                    value
                        .as_u64()
                        .or_else(|| value.as_str().and_then(|text| text.parse().ok()))
                })
                == Some(id as u64);
            if matches_id {
                for key in ["name", "strName", "strStoreName"] {
                    if let Some(name) = object
                        .get(key)
                        .and_then(|value| value.as_str())
                        .filter(|name| !name.trim().is_empty())
                    {
                        return Some(name.to_owned());
                    }
                }
            }
            object.values().find_map(|value| json_name(value, id))
        }
        serde_json::Value::Array(array) => array.iter().find_map(|value| json_name(value, id)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        ADDRESS, AppState, app,
        steam::{LaunchOutcome, Launcher, install_command},
    };
    use axum::{body::Body, http::Request};
    use std::{
        io,
        sync::{Arc, Mutex},
    };
    use tower::ServiceExt;

    fn fixture() -> tempfile::TempDir {
        let target = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/test-fixtures");
        fs::create_dir_all(&target).unwrap();
        tempfile::tempdir_in(target).unwrap()
    }
    fn write(path: impl AsRef<Path>, data: &str) {
        let path = path.as_ref();
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, data).unwrap();
    }
    fn select(root: &Path, user: u32) {
        write(
            root.join("config/loginusers.vdf"),
            &format!(
                "users {{ {} {{ MostRecent 1 }} }}",
                STEAM_ID_BASE + user as u64
            ),
        );
    }
    fn cached(root: &Path, user: u32, id: u32, name: &str) {
        write(
            root.join(format!("userdata/{user}/config/librarycache/{id}.json")),
            &serde_json::json!({"appid":id,"name":name}).to_string(),
        );
    }

    #[tokio::test]
    async fn single_account_without_most_recent_requires_unique_matching_userdata() {
        let home = fixture();
        let root = home.path().join(".local/share/Steam");
        let id = (STEAM_ID_BASE + 123).to_string();
        let login = root.join("config/loginusers.vdf");
        write(&login, &format!("users {{ {id} {{ }} }}"));
        cached(&root, 123, 42, "Cached game");
        let library = SteamLibrary::for_user(home.path(), None);
        let catalog = library.library_catalog().await.unwrap();
        assert_eq!(catalog.account_id.as_deref(), Some(id.as_str()));
        assert_eq!(catalog.games[0].appid, 42);
        assert!(!catalog.owned_available);
        assert!(
            catalog
                .limitation
                .unwrap()
                .contains("не подтверждает авторизацию")
        );

        write(
            &login,
            &format!("users {{ {} {{ }} }}", STEAM_ID_BASE + 456),
        );
        assert!(library.account().is_err()); // userdata belongs to another ID
        write(&login, &format!("users {{ {id} {{ MostRecent 0 }} }}"));
        assert!(library.account().is_err()); // explicit deselection is preserved
        write(
            &login,
            &format!("users {{ {id} {{ }} {} {{ }} }}", STEAM_ID_BASE + 456),
        );
        assert!(library.account().is_err()); // one userdata folder does not disambiguate two accounts
        write(&login, &format!("users {{ {id} {{ }} }}"));
        fs::create_dir_all(root.join("userdata/456")).unwrap();
        assert!(library.account().is_err()); // two account folders are ambiguous
    }

    #[tokio::test]
    async fn absent_steam_is_an_exact_blocker_without_key_or_network_requirement() {
        let home = fixture();
        let library = SteamLibrary::for_user(home.path(), None);
        let catalog = library.library_catalog().await.unwrap();
        assert!(catalog.games.is_empty());
        assert!(!catalog.owned_available);
        assert!(!catalog.local_available);
        assert!(catalog.account_id.is_none());
        assert!(
            catalog
                .limitation
                .unwrap()
                .contains("отсутствует читаемый config/loginusers.vdf")
        );
    }

    #[tokio::test]
    async fn account_switch_reloads_only_that_accounts_cache_and_clears_on_missing_selection() {
        let home = fixture();
        let root = home.path().join(".local/share/Steam");
        select(&root, 123);
        cached(&root, 123, 42, "First account game");
        cached(&root, 456, 73, "Second account game");
        write(
            root.join("appcache/librarycache/999.json"),
            r#"{"appid":999,"name":"Store browsing"}"#,
        );
        write(
            root.join("userdata/123/config/localconfig.vdf"),
            "INVALID SECRET CANARY; never parse apptickets",
        );
        let library = SteamLibrary::for_user(home.path(), None);
        let first = library.library_catalog().await.unwrap();
        assert_eq!(
            first.games.iter().map(|g| g.appid).collect::<Vec<_>>(),
            [42]
        );
        assert_eq!(first.games[0].owned, None);
        assert_eq!(first.games[0].library_cached, Some(true));
        assert!(!first.owned_available);
        assert!(
            first
                .limitation
                .as_ref()
                .unwrap()
                .contains("не полный проверяемый список")
        );
        select(&root, 456);
        let second = library.library_catalog().await.unwrap();
        assert_ne!(first.account_id, second.account_id);
        assert_eq!(
            second.games.iter().map(|g| g.appid).collect::<Vec<_>>(),
            [73]
        );
        write(
            root.join("config/loginusers.vdf"),
            "users { 76561197960265851 { MostRecent 0 } }",
        );
        let empty = library.library_catalog().await.unwrap();
        assert!(empty.account_id.is_none());
        assert!(empty.games.is_empty());
        assert!(!empty.local_available);
    }

    #[test]
    fn names_match_appid_missing_names_are_ids_and_tools_stay_hidden() {
        let home = fixture();
        let root = home.path().join(".local/share/Steam");
        select(&root, 123);
        write(
            root.join("userdata/123/config/librarycache/42.json"),
            r#"{"appid":999,"name":"Wrong app"} {"overview":{"appid":42,"strName":"Actual cached title"}}"#,
        );
        write(
            root.join("userdata/123/config/librarycache/73.json"),
            r#"{"achievements":[{"name":"Not a game title"}]}"#,
        );
        cached(&root, 123, 1493710, "Renamed service");
        write(
            root.join("userdata/123/config/sharedconfig.vdf"),
            "UserRoamingConfigStore { Software { Valve { Steam { apps { 88 { name Protonwar } } } } } }",
        );
        let catalog = SteamLibrary::for_user(home.path(), None)
            .local_catalog()
            .unwrap();
        assert_eq!(catalog.games.len(), 3);
        assert_eq!(
            catalog.games.iter().find(|g| g.appid == 42).unwrap().name,
            "Actual cached title"
        );
        assert_eq!(
            catalog.games.iter().find(|g| g.appid == 73).unwrap().name,
            "Steam AppID 73"
        );
        assert!(catalog.games.iter().any(|g| g.name == "Protonwar"));
        assert!(
            root.join("userdata/123/config/librarycache/1493710.json")
                .exists()
        );
    }

    #[tokio::test]
    async fn conflicting_native_and_flatpak_accounts_are_ambiguous() {
        let home = fixture();
        select(&home.path().join(".local/share/Steam"), 123);
        select(
            &home
                .path()
                .join(".var/app/com.valvesoftware.Steam/.local/share/Steam"),
            456,
        );
        let catalog = SteamLibrary::for_user(home.path(), None)
            .library_catalog()
            .await
            .unwrap();
        assert!(catalog.account_id.is_none());
        assert!(catalog.limitation.unwrap().contains("разные аккаунты"));
    }

    #[derive(Default)]
    struct Installer(Mutex<Vec<u32>>);
    impl Launcher for Installer {
        fn launch(&self, _: &Game) -> io::Result<LaunchOutcome> {
            panic!("No host launches")
        }
        fn install(&self, game: &Game) -> io::Result<()> {
            let command = install_command(game);
            assert_eq!(command.get_program(), "steam");
            assert_eq!(
                command.get_args().collect::<Vec<_>>(),
                [format!("steam://install/{}", game.appid).as_str()]
            );
            self.0.lock().unwrap().push(game.appid);
            Ok(())
        }
    }

    #[tokio::test]
    async fn install_is_limited_to_selected_accounts_known_ids_without_claiming_ownership() {
        let home = fixture();
        let root = home.path().join(".local/share/Steam");
        select(&root, 123);
        cached(&root, 123, 42, "Cached game");
        cached(&root, 456, 73, "Other account");
        let recorder = Arc::new(Installer::default());
        let router = app(
            AppState {
                library: SteamLibrary::for_user(home.path(), None),
                launcher: recorder.clone(),
            },
            home.path().join("dist"),
        );
        let request = |id, origin| {
            Request::builder()
                .method("POST")
                .uri(format!("/api/games/{id}/install"))
                .header("Host", ADDRESS)
                .header("Origin", origin)
                .body(Body::empty())
                .unwrap()
        };
        assert_eq!(
            router
                .clone()
                .oneshot(request(42, "https://evil.example"))
                .await
                .unwrap()
                .status(),
            403
        );
        assert_eq!(
            router
                .clone()
                .oneshot(request(73, "http://127.0.0.1:8765"))
                .await
                .unwrap()
                .status(),
            404
        );
        assert_eq!(
            router
                .clone()
                .oneshot(request(42, "http://127.0.0.1:8765"))
                .await
                .unwrap()
                .status(),
            202
        );
        select(&root, 456);
        assert_eq!(
            router
                .clone()
                .oneshot(request(42, "http://127.0.0.1:8765"))
                .await
                .unwrap()
                .status(),
            404
        );
        assert_eq!(*recorder.0.lock().unwrap(), [42]);
    }
}
