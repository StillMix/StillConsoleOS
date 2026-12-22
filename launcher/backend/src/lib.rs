mod catalog;
mod components;
mod confirmation;
mod downloads;
mod lifecycle;
pub mod steam;
mod vdf;
mod vm_catalog;
mod vm_install;

use axum::{
    Json, Router,
    extract::{Path, Request, State},
    http::{HeaderValue, Method, StatusCode, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use serde::Serialize;
use std::{path::PathBuf, sync::Arc};
use steam::{Game, LaunchOutcome, Launcher, SteamLibrary};
use tower_http::services::ServeDir;

pub const ADDRESS: &str = "127.0.0.1:8765";
const ORIGIN: &str = "http://127.0.0.1:8765";

#[derive(Clone)]
pub struct AppState {
    pub library: SteamLibrary,
    pub launcher: Arc<dyn Launcher>,
}

pub fn app(state: AppState, dist: PathBuf) -> Router {
    let mut router = Router::new()
        .route("/api/games", get(games))
        .route("/api/library", get(library))
        .route("/api/games/{appid}/install", post(install))
        .route("/api/games/{appid}/install/plan", post(vm_install::plan))
        .route(
            "/api/games/{appid}/install/confirm",
            post(vm_install::confirm),
        )
        .route(
            "/api/games/{appid}/install/cancel",
            post(vm_install::cancel),
        )
        .route("/api/games/{appid}/launch", post(launch))
        .route("/api/games/{appid}/install/pause", post(vm_install::pause))
        .route("/api/games/{appid}/install/resume", post(vm_install::resume))
        .route("/api/games/{appid}/state", get(lifecycle::status))
        .fallback_service(ServeDir::new(dist));
    if let Some(directory) = vm_catalog::asset_directory() {
        router = router.nest_service("/vm-covers", ServeDir::new(directory));
    }
    router
        .layer(middleware::from_fn(local_requests))
        .with_state(state)
}

#[derive(Debug)]
struct ApiError(StatusCode, &'static str);

#[derive(Serialize)]
struct ErrorBody {
    error: &'static str,
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.0, Json(ErrorBody { error: self.1 })).into_response()
    }
}

async fn local_requests(request: Request, next: Next) -> Response {
    // Restrict Host as well as Origin, including DNS rebinding to the loopback listener.
    if request
        .headers()
        .get(header::HOST)
        .and_then(|value| value.to_str().ok())
        != Some(ADDRESS)
    {
        return ApiError(StatusCode::FORBIDDEN, "Недопустимый Host").into_response();
    }
    if !matches!(*request.method(), Method::GET | Method::HEAD) {
        let origin = request
            .headers()
            .get(header::ORIGIN)
            .and_then(|value| value.to_str().ok());
        let site = request
            .headers()
            .get("sec-fetch-site")
            .and_then(|value| value.to_str().ok());
        if origin != Some(ORIGIN)
            || request.headers().get_all(header::ORIGIN).iter().count() != 1
            || site.is_some_and(|site| site != "same-origin")
        {
            return ApiError(
                StatusCode::FORBIDDEN,
                "Запуск разрешён только из локальной оболочки",
            )
            .into_response();
        }
    }
    let is_api = request.uri().path().starts_with("/api/");
    let is_cover = request.uri().path().starts_with("/vm-covers/");
    let mut response = next.run(request).await;
    response.headers_mut().insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    response
        .headers_mut()
        .insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    response.headers_mut().insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static("frame-ancestors 'none'"),
    );
    if is_api {
        response
            .headers_mut()
            .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    } else if is_cover && response.status().is_success() {
        response.headers_mut().insert(
            header::CACHE_CONTROL,
            HeaderValue::from_static("private, max-age=86400, immutable"),
        );
    }
    response
}

async fn games(State(state): State<AppState>) -> Result<Json<Vec<Game>>, ApiError> {
    let games = tokio::task::spawn_blocking(move || state.library.scan())
        .await
        .map_err(|error| {
            eprintln!("Steam scan task: {error}");
            ApiError(
                StatusCode::INTERNAL_SERVER_ERROR,
                "Ошибка чтения библиотеки Steam",
            )
        })?
        .map_err(|error| {
            eprintln!("Steam scan: {error}");
            ApiError(
                StatusCode::INTERNAL_SERVER_ERROR,
                "Не удалось прочитать библиотеку Steam",
            )
        })?;
    Ok(Json(games))
}

async fn library(State(state): State<AppState>) -> Result<Json<catalog::Catalog>, ApiError> {
    state
        .library
        .library_catalog()
        .await
        .map(Json)
        .map_err(|_| {
            ApiError(
                StatusCode::INTERNAL_SERVER_ERROR,
                "Не удалось прочитать данные Steam",
            )
        })
}

async fn install(
    State(state): State<AppState>,
    Path(value): Path<String>,
) -> Result<impl IntoResponse, ApiError> {
    if std::env::var_os("STILLCONSOLE_VM_DEV_CATALOG").is_some() {
        return Err(ApiError(
            StatusCode::CONFLICT,
            "Подтвердите установку в библиотеке",
        ));
    }
    let appid =
        steam::appid(&value).ok_or(ApiError(StatusCode::BAD_REQUEST, "Некорректный AppID"))?;
    let catalog = state.library.library_catalog().await.map_err(|_| {
        ApiError(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Не удалось прочитать библиотеку",
        )
    })?;
    if !catalog.local_available {
        return Err(ApiError(
            StatusCode::SERVICE_UNAVAILABLE,
            "Нет доступного локального каталога выбранного аккаунта Steam. Войдите в официальный клиент и дождитесь заполнения его кэша библиотеки.",
        ));
    }
    let game = catalog
        .games
        .into_iter()
        .find(|game| game.appid == appid && game.library_cached == Some(true))
        .ok_or(ApiError(
            StatusCode::NOT_FOUND,
            "Игра не найдена в локальном кэше выбранного аккаунта Steam; принадлежность и возможность установки проверяет Steam",
        ))?;
    if game.download.is_none() {
        if game.installed {
            return Err(ApiError(StatusCode::CONFLICT, "Игра уже установлена"));
        }
        tokio::task::spawn_blocking(move || state.launcher.install(&game))
            .await
            .map_err(|_| {
                ApiError(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "Ошибка запроса установки",
                )
            })?
            .map_err(|_| {
                ApiError(
                    StatusCode::SERVICE_UNAVAILABLE,
                    "Не удалось обратиться к Steam для установки",
                )
            })?;
    }
    Ok((
        StatusCode::ACCEPTED,
        Json(serde_json::json!({"appid":appid,"status":"requested"})),
    ))
}

#[derive(Serialize)]
struct LaunchResponse {
    appid: u32,
    attempt: u64,
    status: &'static str,
}

async fn launch(
    State(state): State<AppState>,
    Path(value): Path<String>,
) -> Result<impl IntoResponse, ApiError> {
    let appid =
        steam::appid(&value).ok_or(ApiError(StatusCode::BAD_REQUEST, "Некорректный AppID"))?;
    let attempt = tokio::task::spawn_blocking(move || {
        let games = state.library.scan().map_err(|error| {
            eprintln!("Steam scan before launch: {error}");
            ApiError(
                StatusCode::INTERNAL_SERVER_ERROR,
                "Не удалось проверить установленную игру",
            )
        })?;
        let game = games
            .iter()
            .find(|game| game.appid == appid)
            .ok_or(ApiError(
                StatusCode::NOT_FOUND,
                "Установленная игра не найдена",
            ))?;
        let (attempt, fresh) = state
            .library
            .runs
            .lock()
            .map_err(|_| ApiError(StatusCode::SERVICE_UNAVAILABLE, "Состояние недоступно"))?
            .begin(game)
            .map_err(|error| {
                eprintln!("game begin {appid}: {error}");
                ApiError(StatusCode::SERVICE_UNAVAILABLE, "Состояние недоступно")
            })?;
        if !fresh {
            return Ok::<u64, ApiError>(attempt);
        }
        if let Err(error) = lifecycle::window(appid, attempt, "game_prepare") {
            eprintln!("game window prepare {appid}: {error}");
        }
        lifecycle::monitor(state.library.clone(), appid, attempt);
        let game = game.clone();
        std::thread::spawn(move || match state.launcher.launch(&game) {
            Err(error) => {
                eprintln!("Steam launch for {appid}: {error}");
                if let Ok(mut runs) = state.library.runs.lock() {
                    let _ = runs.state(appid);
                    runs.failed(appid, attempt);
                }
            }
            Ok(LaunchOutcome::Unconfirmed) => {
                eprintln!("Steam AppID {appid}: waiting for a real running event")
            }
            Ok(LaunchOutcome::Confirmed) => {}
        });
        Ok::<u64, ApiError>(attempt)
    })
    .await
    .map_err(|error| {
        eprintln!("Steam launch task: {error}");
        ApiError(StatusCode::INTERNAL_SERVER_ERROR, "Ошибка запуска")
    })??;
    Ok((
        StatusCode::ACCEPTED,
        Json(LaunchResponse {
            appid,
            attempt,
            status: "starting",
        }),
    ))
}
