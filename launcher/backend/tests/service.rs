use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Request, StatusCode},
};
use serde_json::{Value, json};
use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};
use stillconsole_backend::{
    ADDRESS, AppState, app,
    steam::{Client, Game, LaunchOutcome, Launcher, SteamLibrary, launch_command},
};
use tempfile::TempDir;
use tower::ServiceExt;

fn fixture() -> TempDir {
    let target = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/test-fixtures");
    fs::create_dir_all(&target).unwrap();
    tempfile::tempdir_in(target).unwrap()
}

fn write(path: impl AsRef<Path>, data: &str) {
    let path = path.as_ref();
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, data).unwrap();
}

fn installed(steamapps: &Path, id: u32, name: &str) {
    fs::create_dir_all(steamapps.join("common").join(id.to_string())).unwrap();
    write(
        steamapps.join(format!("appmanifest_{id}.acf")),
        &format!(
            "\"AppState\" {{ \"appid\" \"{id}\" \"name\" \"{name}\" \"StateFlags\" \"4\" \"installdir\" \"{id}\" }}"
        ),
    );
}

fn root(home: &Path) -> PathBuf {
    home.join(".local/share/Steam/steamapps")
}

#[test]
fn empty_home_is_empty_and_never_uses_another_users_home() {
    let home = fixture();
    assert!(
        SteamLibrary::for_user(home.path(), None)
            .scan()
            .unwrap()
            .is_empty()
    );
}

#[test]
fn reads_modern_and_legacy_libraries_and_deduplicates_symlinks_and_appids() {
    let home = fixture();
    let primary = root(home.path());
    let modern = home.path().join("Игры Modern Library");
    let legacy = home.path().join("Legacy Library");
    installed(&primary, 42, "Primary");
    installed(&modern.join("steamapps"), 73, "Modern");
    installed(&legacy.join("steamapps"), 84, "Legacy");
    installed(&modern.join("steamapps"), 42, "Duplicate");
    write(
        primary.join("libraryfolders.vdf"),
        &format!(
            "// modern layout\n\"libraryfolders\" {{ \"0\" {{ \"path\" \"{}\" \"apps\" {{ \"73\" \"1234\" }} }} }}",
            modern.display()
        ),
    );
    write(
        home.path()
            .join(".local/share/Steam/config/libraryfolders.vdf"),
        &format!(
            "\"LibraryFolders\" {{ \"TimeNextStatsReport\" \"123\" \"1\" \"{}\" }}",
            legacy.display()
        ),
    );
    fs::create_dir_all(home.path().join(".steam")).unwrap();
    std::os::unix::fs::symlink(
        home.path().join(".local/share/Steam"),
        home.path().join(".steam/steam"),
    )
    .unwrap();
    let games = SteamLibrary::for_user(home.path(), None).scan().unwrap();
    assert_eq!(
        games.iter().map(|game| game.appid).collect::<Vec<_>>(),
        [84, 73, 42]
    );
    assert_eq!(games.last().unwrap().name, "Primary");
    assert!(games.iter().all(|game| game.installed));
}

#[test]
fn rejects_stale_malformed_uninstalled_mismatched_and_escaping_manifests() {
    let home = fixture();
    let primary = root(home.path());
    installed(&primary, 42, "Installed");
    for (id, fields) in [
        (
            1,
            r#""appid" "1" "name" "Missing directory" "StateFlags" "4" "installdir" "missing""#,
        ),
        (
            2,
            r#""appid" "2" "name" "Downloading" "StateFlags" "1026" "installdir" "42""#,
        ),
        (
            3,
            r#""appid" "999" "name" "Mismatch" "StateFlags" "4" "installdir" "42""#,
        ),
        (
            4,
            r#""appid" "4" "name" "Escape" "StateFlags" "4" "installdir" "../outside""#,
        ),
        (
            5,
            r#""appid" "5" "name" "Absolute" "StateFlags" "4" "installdir" "/tmp""#,
        ),
        (
            6,
            r#""appid" "6" "name" "Symlink escape" "StateFlags" "4" "installdir" "linked""#,
        ),
        (7, r#""appid" "7" "name" "No flags" "installdir" "42""#),
        (8, r#""appid" "8" "StateFlags" "4" "installdir" "42""#),
    ] {
        write(
            primary.join(format!("appmanifest_{id}.acf")),
            &format!("AppState {{ {fields} }}"),
        );
    }
    fs::create_dir_all(primary.join("outside")).unwrap();
    std::os::unix::fs::symlink(primary.join("outside"), primary.join("common/linked")).unwrap();
    write(primary.join("appmanifest_9.acf"), "AppState { name");
    write(primary.join("appmanifest_bad.acf"), "AppState {}");
    let games = SteamLibrary::for_user(home.path(), None).scan().unwrap();
    assert_eq!(
        games.iter().map(|game| game.appid).collect::<Vec<_>>(),
        [42]
    );
}

#[test]
fn xdg_and_flatpak_discovery_build_only_fixed_steam_commands() {
    let home = fixture();
    let xdg = home.path().join("custom-data");
    installed(&xdg.join("Steam/steamapps"), 42, "Native");
    installed(
        &home
            .path()
            .join(".var/app/com.valvesoftware.Steam/.local/share/Steam/steamapps"),
        73,
        "Flatpak",
    );
    let games = SteamLibrary::for_user(home.path(), Some(&xdg))
        .scan()
        .unwrap();
    let native = games.iter().find(|game| game.appid == 42).unwrap();
    let flatpak = games.iter().find(|game| game.appid == 73).unwrap();
    assert_eq!(native.client, Client::Native);
    assert_eq!(flatpak.client, Client::Flatpak);
    let command = launch_command(native);
    assert_eq!(command.get_program(), "steam");
    assert_eq!(
        command.get_args().collect::<Vec<_>>(),
        ["-silent", "-applaunch", "42"]
    );
    let command = launch_command(flatpak);
    assert_eq!(command.get_program(), "flatpak");
    assert_eq!(
        command.get_args().collect::<Vec<_>>(),
        [
            "run",
            "com.valvesoftware.Steam",
            "-silent",
            "-applaunch",
            "73"
        ]
    );
    // Commands are inspected only. No process is spawned by these tests.
}

#[derive(Default)]
struct Recorder {
    ids: Mutex<Vec<u32>>,
    fail: bool,
    confirmed: bool,
}

impl Launcher for Recorder {
    fn launch(&self, game: &Game) -> io::Result<LaunchOutcome> {
        if self.fail {
            return Err(io::Error::other("test: Steam unavailable"));
        }
        self.ids.lock().unwrap().push(game.appid);
        Ok(if self.confirmed {
            LaunchOutcome::Confirmed
        } else {
            LaunchOutcome::Unconfirmed
        })
    }
}

fn service(home: &Path, recorder: Arc<Recorder>) -> Router {
    let dist = home.join("dist");
    write(
        dist.join("index.html"),
        "<!doctype html><title>StillConsole fixture</title>",
    );
    app(
        AppState {
            library: SteamLibrary::for_user(home, None),
            launcher: recorder,
        },
        dist,
    )
}

async fn request(
    app: &Router,
    method: &str,
    path: &str,
    origin: Option<&str>,
    site: Option<&str>,
    host: &str,
) -> (StatusCode, Value) {
    let mut request = Request::builder()
        .method(method)
        .uri(path)
        .header("Host", host);
    if let Some(origin) = origin {
        request = request.header("Origin", origin);
    }
    if let Some(site) = site {
        request = request.header("Sec-Fetch-Site", site);
    }
    let response = app
        .clone()
        .oneshot(request.body(Body::empty()).unwrap())
        .await
        .unwrap();
    let status = response.status();
    assert!(
        !response
            .headers()
            .contains_key("access-control-allow-origin")
    );
    let body = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
    (status, serde_json::from_slice(&body).unwrap_or(Value::Null))
}

const ORIGIN: &str = "http://127.0.0.1:8765";

#[tokio::test]
async fn install_wizard_rejects_cross_origin_and_never_uses_steam_outside_vm() {
    let home = fixture();
    let app = service(home.path(), Arc::new(Recorder::default()));
    for action in ["plan", "confirm", "cancel", "pause", "resume"] {
        let path = format!("/api/games/42/install/{action}");
        let (status, _) = request(
            &app,
            "POST",
            &path,
            Some("https://evil.example"),
            Some("cross-site"),
            ADDRESS,
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        let response = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri(path)
                    .header("Host", ADDRESS)
                    .header("Origin", ORIGIN)
                    .header("Content-Type", "application/json")
                    .body(Body::from("{}"))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
    }
}

#[tokio::test]
async fn api_lists_real_fixture_games_serves_dist_and_empty_is_an_empty_array() {
    let home = fixture();
    let app = service(home.path(), Arc::new(Recorder::default()));
    let (status, body) = request(&app, "GET", "/api/games", None, None, ADDRESS).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, json!([]));
    installed(&root(home.path()), 42, "Installed Game");
    let (_, body) = request(&app, "GET", "/api/games", None, None, ADDRESS).await;
    assert_eq!(
        body,
        json!([{ "appid":42, "name":"Installed Game", "installed":true }])
    );
    let response = app
        .oneshot(
            Request::builder()
                .uri("/")
                .header("Host", ADDRESS)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()["x-frame-options"], "DENY");
    assert!(
        String::from_utf8(to_bytes(response.into_body(), 1024).await.unwrap().to_vec())
            .unwrap()
            .contains("StillConsole fixture")
    );
}

#[tokio::test]
async fn launch_rejects_cross_origin_missing_origin_dns_rebinding_and_preflight() {
    let home = fixture();
    installed(&root(home.path()), 42, "Installed Game");
    let recorder = Arc::new(Recorder::default());
    let app = service(home.path(), recorder.clone());
    for origin in [
        None,
        Some("null"),
        Some("https://evil.example"),
        Some("http://localhost:8765"),
        Some("http://127.0.0.1:5173"),
        Some("http://127.0.0.1:8765.evil.example"),
    ] {
        assert_eq!(
            request(&app, "POST", "/api/games/42/launch", origin, None, ADDRESS)
                .await
                .0,
            StatusCode::FORBIDDEN
        );
    }
    for site in ["cross-site", "same-site", "none"] {
        assert_eq!(
            request(
                &app,
                "POST",
                "/api/games/42/launch",
                Some(ORIGIN),
                Some(site),
                ADDRESS
            )
            .await
            .0,
            StatusCode::FORBIDDEN
        );
    }
    assert_eq!(
        request(
            &app,
            "POST",
            "/api/games/42/launch",
            Some(ORIGIN),
            None,
            "evil.example:8765"
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        request(
            &app,
            "OPTIONS",
            "/api/games/42/launch",
            Some("https://evil.example"),
            None,
            ADDRESS
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    let duplicate = Request::builder()
        .method("POST")
        .uri("/api/games/42/launch")
        .header("Host", ADDRESS)
        .header("Origin", ORIGIN)
        .header("Origin", "https://evil.example")
        .body(Body::empty())
        .unwrap();
    assert_eq!(
        app.oneshot(duplicate).await.unwrap().status(),
        StatusCode::FORBIDDEN
    );
    assert!(recorder.ids.lock().unwrap().is_empty());
}

#[tokio::test]
async fn launch_accepts_only_freshly_installed_numeric_appids_and_never_spawns_steam_in_tests() {
    let home = fixture();
    let primary = root(home.path());
    installed(&primary, 42, "Installed Game");
    let recorder = Arc::new(Recorder {
        confirmed: true,
        ..Recorder::default()
    });
    let app = service(home.path(), recorder.clone());
    for id in [
        "0",
        "-1",
        "4294967296",
        "00042",
        "42%3Btouch",
        "steam%3A%2F%2F42",
    ] {
        assert_eq!(
            request(
                &app,
                "POST",
                &format!("/api/games/{id}/launch"),
                Some(ORIGIN),
                None,
                ADDRESS
            )
            .await
            .0,
            StatusCode::BAD_REQUEST
        );
    }
    assert_eq!(
        request(
            &app,
            "POST",
            "/api/games/999/launch",
            Some(ORIGIN),
            None,
            ADDRESS
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        request(&app, "GET", "/api/games/42/launch", None, None, ADDRESS)
            .await
            .0,
        StatusCode::METHOD_NOT_ALLOWED
    );
    assert!(recorder.ids.lock().unwrap().is_empty());
    let (status, body) = request(
        &app,
        "POST",
        "/api/games/42/launch",
        Some(ORIGIN),
        Some("same-origin"),
        ADDRESS,
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED);
    assert_eq!(body, json!({"appid":42,"status":"starting","attempt":1}));
    // Repeated/concurrent HTTP requests resume the same attempt, even before
    // the client has a window. Only one fixed Steam launch is ever dispatched.
    let duplicate = || request(&app, "POST", "/api/games/42/launch", Some(ORIGIN), None, ADDRESS);
    let (a, b) = tokio::join!(duplicate(), duplicate());
    assert_eq!(a, (StatusCode::ACCEPTED, body.clone()));
    assert_eq!(b, (StatusCode::ACCEPTED, body.clone()));
    for _ in 0..100 {
        if !recorder.ids.lock().unwrap().is_empty() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    assert_eq!(*recorder.ids.lock().unwrap(), [42]);
    let log = primary.parent().unwrap().join("logs/content_log.txt");
    write(&log, "[new] AppID 42 state changed : Fully Installed,App Running,\n");
    let state = request(&app, "GET", "/api/games/42/state", None, None, ADDRESS).await;
    assert_eq!(state.1, json!({"appid":42,"attempt":1,"state":"running"}));
    let resumed = duplicate().await;
    assert_eq!(resumed, (StatusCode::ACCEPTED, body));
    assert_eq!(*recorder.ids.lock().unwrap(), [42]);
    fs::write(&log, "[new] AppID 42 state changed : Fully Installed,App Running,\n[new] AppID 42 state changed : Fully Installed,\n").unwrap();
    let state = request(&app, "GET", "/api/games/42/state", None, None, ADDRESS).await;
    assert_eq!(state.1, json!({"appid":42,"attempt":1,"state":"exited"}));
    fs::remove_dir(primary.join("common/42")).unwrap();
    assert_eq!(
        request(
            &app,
            "POST",
            "/api/games/42/launch",
            Some(ORIGIN),
            None,
            ADDRESS
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(*recorder.ids.lock().unwrap(), [42]);
}

#[tokio::test]
async fn steam_spawn_errors_are_reported_without_claiming_a_game_started() {
    let home = fixture();
    installed(&root(home.path()), 42, "Installed Game");
    let recorder = Arc::new(Recorder {
        fail: true,
        ..Recorder::default()
    });
    let app = service(home.path(), recorder);
    let (status, body) = request(
        &app,
        "POST",
        "/api/games/42/launch",
        Some(ORIGIN),
        None,
        ADDRESS,
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED);
    assert_eq!(body["status"], "starting");
    let mut phase = Value::Null;
    for _ in 0..100 {
        phase = request(&app, "GET", "/api/games/42/state", None, None, ADDRESS)
            .await
            .1;
        if phase["state"] == "failed" {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    assert_eq!(phase["state"], "failed");
}

#[test]
fn service_components_are_hidden_without_touching_their_manifests_or_installations() {
    let home = fixture();
    let primary = root(home.path());
    for (id, name) in [
        (1493710, "Renamed Experimental"),
        (3658110, "Proton 10.0"),
        (1628350, "Renamed Runtime"),
        (228980, "Redistributables"),
        (9000001, "Proton 12.0"),
        (9000002, "Steam Linux Runtime 5.0"),
        (9000003, "Proton Pulse"),
        (9000004, "SteamWorld Dig"),
    ] {
        installed(&primary, id, name);
    }
    let before = fs::read(primary.join("appmanifest_1493710.acf")).unwrap();
    let games = SteamLibrary::for_user(home.path(), None).scan().unwrap();
    assert_eq!(
        games.iter().map(|game| game.appid).collect::<Vec<_>>(),
        [9000003, 9000004]
    );
    assert_eq!(
        fs::read(primary.join("appmanifest_1493710.acf")).unwrap(),
        before
    );
    assert!(primary.join("common/1493710").is_dir());
    assert!(primary.join("common/1628350").is_dir());
}

#[tokio::test]
async fn hidden_service_components_cannot_be_launched_even_by_direct_api_request() {
    let home = fixture();
    let primary = root(home.path());
    installed(&primary, 1493710, "Proton Experimental");
    installed(&primary, 1628350, "Steam Linux Runtime 3.0 (sniper)");
    installed(&primary, 9000001, "Proton Hotfix");
    let recorder = Arc::new(Recorder::default());
    let app = service(home.path(), recorder.clone());
    let (_, body) = request(&app, "GET", "/api/games", None, None, ADDRESS).await;
    assert_eq!(body, json!([]));
    for id in [1493710, 1628350, 9000001] {
        assert_eq!(
            request(
                &app,
                "POST",
                &format!("/api/games/{id}/launch"),
                Some(ORIGIN),
                None,
                ADDRESS
            )
            .await
            .0,
            StatusCode::NOT_FOUND
        );
    }
    assert!(recorder.ids.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_successful_command_without_confirmation_is_not_a_running_game() {
    let home = fixture();
    installed(&root(home.path()), 42, "Game");
    let recorder = Arc::new(Recorder::default());
    let app = service(home.path(), recorder.clone());
    let (status, body) = request(
        &app,
        "POST",
        "/api/games/42/launch",
        Some(ORIGIN),
        None,
        ADDRESS,
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED);
    assert_ne!(body["status"], "running");
    let (_, state) = request(&app, "GET", "/api/games/42/state", None, None, ADDRESS).await;
    assert_eq!(state["state"], "starting");
    for _ in 0..100 {
        if !recorder.ids.lock().unwrap().is_empty() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    assert_eq!(*recorder.ids.lock().unwrap(), [42]);
}
