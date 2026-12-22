//! Commands exist only in the temporary, explicitly enabled Bazzite VM session.
use crate::{ApiError, AppState, vm_catalog};
use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    fs,
    io::{BufRead, BufReader, Write},
    os::unix::{
        fs::{FileTypeExt, MetadataExt},
        net::UnixStream,
    },
    path::PathBuf,
    time::Duration,
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Choice {
    folder: Option<u32>,
    ticket: Option<String>,
}

async fn request(
    state: AppState,
    value: String,
    choice: Choice,
    op: &'static str,
) -> Result<Json<Value>, ApiError> {
    let appid =
        crate::steam::appid(&value).ok_or(ApiError(StatusCode::BAD_REQUEST, "Неверная игра"))?;
    if !vm_catalog::is_vm() {
        return Err(ApiError(
            StatusCode::SERVICE_UNAVAILABLE,
            "Подключите Steam",
        ));
    }
    if op == "confirm"
        && (choice
            .ticket
            .as_ref()
            .is_none_or(|ticket| ticket.is_empty() || ticket.len() > 128)
            || choice.folder.is_none())
    {
        return Err(ApiError(StatusCode::BAD_REQUEST, "Выберите диск заново"));
    }
    let catalog = state.library.library_catalog().await.map_err(|error| {
        eprintln!("install catalog: {error}");
        ApiError(StatusCode::SERVICE_UNAVAILABLE, "Steam недоступен")
    })?;
    let game = catalog.games.iter().find(|game| game.appid == appid && game.owned == Some(true));
    if catalog.source != "steam-ui-vm-dev"
        || !catalog.owned_available
        || !game.is_some_and(|game| {
            match op {
                "pause" | "resume" => game.download.is_some(),
                "cancel" => game.download.is_some() || choice.ticket.as_ref().is_some_and(|ticket| !ticket.is_empty() && ticket.len() <= 128),
                _ => !game.installed && game.download.is_none(),
            }
        })
    {
        return Err(ApiError(StatusCode::CONFLICT, "Обновите библиотеку"));
    }
    let command = json!({"op":op,"appid":appid,"account":catalog.account_id,"folder":choice.folder,"ticket":choice.ticket,"initial_install":game.is_some_and(|game| !game.installed)});
    let result = tokio::task::spawn_blocking(move || exchange(command))
        .await
        .map_err(|error| {
            eprintln!("install worker: {error}");
            ApiError(StatusCode::SERVICE_UNAVAILABLE, "Steam недоступен")
        })?
        .map_err(|error| {
            eprintln!("install bridge: {error}");
            ApiError(StatusCode::SERVICE_UNAVAILABLE, "Steam не ответил")
        })?;
    if result.get("ok").and_then(Value::as_bool) != Some(true)
        || result.get("appid").and_then(Value::as_u64) != Some(appid as u64)
    {
        eprintln!("install {op} appid={appid}: {result}");
        let code = result.get("code").and_then(Value::as_str).unwrap_or("");
        let message = match code {
            "steam_waiting" => "Steam проверяет игру. Повторите попытку",
            "wizard_timeout" => "Steam не подготовил установку",
            "wizard_event_unavailable" => "Мастер Steam недоступен",
            "steam_required" | "steam_busy_or_protected" => "Требуется подтверждение в Steam",
            "disk_unavailable" | "disk_locked" | "disk_or_size_changed" => {
                "Проверьте выбранный диск"
            }
            "confirmation_expired" => "Подтвердите установку заново",
            "appid_changed" | "appid_not_confirmed" | "state_or_disk_changed" => {
                "Steam не подтвердил выбранную игру"
            }
            "size_unavailable" => "Размер установки недоступен",
            "download_api_unavailable" => "Управление загрузкой недоступно в Steam",
            "download_not_active" => "Обновите состояние загрузки",
            _ => "Не удалось подготовить установку",
        };
        return Err(ApiError(StatusCode::CONFLICT, message));
    }
    Ok(Json(result))
}

pub(crate) fn exchange(command: Value) -> std::io::Result<Value> {
    let path = std::env::var_os("STILLCONSOLE_VM_INSTALL_SOCKET")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .ok_or_else(|| std::io::Error::other("VM install socket not configured"))?;
    let metadata = fs::symlink_metadata(&path)?;
    let parent = fs::metadata(
        path.parent()
            .ok_or_else(|| std::io::Error::other("invalid socket path"))?,
    )?;
    let uid = fs::metadata("/proc/self")?.uid();
    if !metadata.file_type().is_socket()
        || metadata.uid() != uid
        || metadata.mode() & 0o077 != 0
        || parent.uid() != uid
        || parent.mode() & 0o077 != 0
    {
        return Err(std::io::Error::other("unsafe VM install socket"));
    }
    let mut socket = UnixStream::connect(path)?;
    socket.set_read_timeout(Some(Duration::from_secs(8)))?;
    socket.set_write_timeout(Some(Duration::from_secs(2)))?;
    serde_json::to_writer(&mut socket, &command)?;
    socket.write_all(b"\n")?;
    let mut line = Vec::new();
    use std::io::Read;
    BufReader::new(socket)
        .take(16 * 1024)
        .read_until(b'\n', &mut line)?;
    Ok(serde_json::from_slice(&line)?)
}

pub(crate) async fn plan(
    State(state): State<AppState>,
    Path(appid): Path<String>,
    Json(choice): Json<Choice>,
) -> Result<Json<Value>, ApiError> {
    request(state, appid, choice, "plan").await
}
pub(crate) async fn confirm(
    State(state): State<AppState>,
    Path(appid): Path<String>,
    Json(choice): Json<Choice>,
) -> Result<Json<Value>, ApiError> {
    request(state, appid, choice, "confirm").await
}
pub(crate) async fn cancel(
    State(state): State<AppState>,
    Path(appid): Path<String>,
    Json(choice): Json<Choice>,
) -> Result<Json<Value>, ApiError> {
    request(state, appid, choice, "cancel").await
}
pub(crate) async fn pause(State(state): State<AppState>, Path(appid): Path<String>, Json(choice): Json<Choice>) -> Result<Json<Value>, ApiError> {
    request(state, appid, choice, "pause").await
}
pub(crate) async fn resume(State(state): State<AppState>, Path(appid): Path<String>, Json(choice): Json<Choice>) -> Result<Json<Value>, ApiError> {
    request(state, appid, choice, "resume").await
}
