//! State is sourced only from fresh, exact-AppID Steam events, never client PIDs.
use crate::{ApiError, AppState, confirmation::SteamLog, steam::Game, vm_install};
use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};
use serde::Serialize;
use serde_json::{Value, json};
use std::{collections::HashMap, io, time::Duration};

#[derive(Default)]
pub(crate) struct Runs {
    sequence: u64,
    games: HashMap<u32, Run>,
}
struct Run {
    attempt: u64,
    log: SteamLog,
    seen: bool,
    phase: &'static str,
    returned: bool,
    focused: bool,
    focus_attempts: u32,
}
#[derive(Serialize)]
pub(crate) struct GameState {
    appid: u32,
    attempt: u64,
    state: &'static str,
}

impl Runs {
    pub(crate) fn begin(&mut self, game: &Game) -> io::Result<(u64, bool)> {
        if self.games.contains_key(&game.appid) {
            let state = self.state(game.appid)?;
            if matches!(state.state, "starting" | "running") {
                return Ok((state.attempt, false));
            }
        }
        let log = SteamLog::snapshot(&game.content_log)?;
        self.sequence += 1;
        self.games.insert(
            game.appid,
            Run {
                attempt: self.sequence,
                log,
                seen: false,
                phase: "starting",
                returned: false,
                focused: false,
                focus_attempts: 0,
            },
        );
        Ok((self.sequence, true))
    }
    pub(crate) fn state(&mut self, appid: u32) -> io::Result<GameState> {
        let Some(run) = self.games.get_mut(&appid) else {
            return Ok(GameState {
                appid,
                attempt: 0,
                state: "unknown",
            });
        };
        for running in run.log.events(appid)? {
            if running {
                run.seen = true;
                run.phase = "running";
            } else if run.seen {
                run.phase = "exited";
            }
        }
        Ok(GameState {
            appid,
            attempt: run.attempt,
            state: run.phase,
        })
    }
    pub(crate) fn failed(&mut self, appid: u32, attempt: u64) {
        if let Some(run) = self.games.get_mut(&appid) {
            if run.attempt == attempt && !run.seen {
                run.phase = "failed";
            }
        }
    }
    fn action(&mut self, appid: u32, attempt: u64, returning: bool) -> io::Result<bool> {
        let state = self.state(appid)?;
        if state.attempt != attempt || state.state != if returning { "exited" } else { "running" } {
            return Ok(false);
        }
        if returning {
            let run = self.games.get_mut(&appid).unwrap();
            if run.returned {
                return Ok(false);
            }
            run.returned = true;
        } else {
            let run = self.games.get_mut(&appid).unwrap();
            if run.focused || run.focus_attempts >= 30 {
                return Ok(false);
            }
            run.focused = true;
            run.focus_attempts += 1;
        }
        Ok(true)
    }
}

fn read(state: &AppState, appid: u32) -> Result<GameState, ApiError> {
    state
        .library
        .runs
        .lock()
        .map_err(|_| ApiError(StatusCode::SERVICE_UNAVAILABLE, "Состояние недоступно"))?
        .state(appid)
        .map_err(|error| {
            eprintln!("game state {appid}: {error}");
            ApiError(StatusCode::SERVICE_UNAVAILABLE, "Состояние недоступно")
        })
}
pub(crate) async fn status(
    State(state): State<AppState>,
    Path(value): Path<String>,
) -> Result<Json<GameState>, ApiError> {
    let appid =
        crate::steam::appid(&value).ok_or(ApiError(StatusCode::BAD_REQUEST, "Неверная игра"))?;
    tokio::task::spawn_blocking(move || read(&state, appid).map(Json))
        .await
        .map_err(|_| ApiError(StatusCode::SERVICE_UNAVAILABLE, "Состояние недоступно"))?
}
pub(crate) fn monitor(library: crate::steam::SteamLibrary, appid: u32, attempt: u64) {
    std::thread::spawn(move || {
        loop {
            let action = {
                let Ok(mut runs) = library.runs.lock() else {
                    break;
                };
                let Ok(state) = runs.state(appid) else {
                    std::thread::sleep(Duration::from_millis(500));
                    continue;
                };
                if state.attempt != attempt
                    || state.state == "failed"
                    || (state.state == "exited" && attempt != runs.sequence)
                {
                    break;
                }
                let returning = state.state == "exited";
                if matches!(state.state, "running" | "exited")
                    && runs.action(appid, attempt, returning).unwrap_or(false)
                {
                    Some(returning)
                } else {
                    None
                }
            };
            if let Some(returning) = action {
                let result = window(
                    appid,
                    attempt,
                    if returning {
                        "game_return"
                    } else {
                        "game_focus"
                    },
                );
                let deferred = result.as_ref().is_ok_and(|value| {
                    matches!(
                        value.get("code").and_then(Value::as_str),
                        Some("steam_required")
                    ) || value.pointer("/foreground/reason").and_then(Value::as_str)
                        == Some("steam_dialog")
                });
                if deferred {
                    if let Ok(mut runs) = library.runs.lock() {
                        if let Some(run) = runs.games.get_mut(&appid) {
                            if run.attempt == attempt {
                                if returning {
                                    run.returned = false
                                } else {
                                    run.focused = false
                                }
                            }
                        }
                    }
                    std::thread::sleep(Duration::from_secs(1));
                    continue;
                }
                if let Err(error) = result {
                    eprintln!("game window {appid}: {error}");
                }
                if returning {
                    break;
                }
            }
            std::thread::sleep(Duration::from_millis(250));
        }
    });
}

pub(crate) fn window(appid: u32, attempt: u64, op: &str) -> io::Result<Value> {
    if std::env::var_os("STILLCONSOLE_VM_INSTALL_SOCKET").is_none() || !crate::vm_catalog::is_vm() {
        return Err(io::Error::other("window bridge unavailable"));
    }
    vm_install::exchange(json!({"op":op,"appid":appid,"attempt":attempt}))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::steam::{Client, SteamLibrary};
    use std::{fs, io::Write};
    #[test]
    fn exact_fresh_appid_events_track_exit_and_return_only_once() {
        let root =
            std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/test-fixtures");
        fs::create_dir_all(&root).unwrap();
        let temp = tempfile::tempdir_in(root).unwrap();
        let path = temp.path().join("content_log.txt");
        fs::write(
            &path,
            "[old] AppID 42 state changed : Fully Installed,App Running,\n",
        )
        .unwrap();
        let game = Game {
            appid: 42,
            name: "Fixture".into(),
            installed: true,
            owned: None,
            library_cached: None,
            last_owner: None,
            download: None,
            cover_url: None,
            client: Client::Native,
            content_log: path.clone(),
        };
        let library = SteamLibrary::for_user(temp.path(), None);
        let mut runs = library.runs.lock().unwrap();
        let (attempt, fresh) = runs.begin(&game).unwrap();
        assert!(fresh);
        assert_eq!(runs.begin(&game).unwrap(), (attempt, false));
        assert_eq!(runs.state(42).unwrap().state, "starting");
        let mut file = fs::OpenOptions::new().append(true).open(&path).unwrap();
        writeln!(file, "[new] AppID 420 state changed : App Running,").unwrap();
        assert_eq!(runs.state(42).unwrap().state, "starting");
        writeln!(file, "[new] AppID 42 state changed : App Running,").unwrap();
        assert_eq!(runs.state(42).unwrap().state, "running");
        assert_eq!(runs.begin(&game).unwrap(), (attempt, false));
        assert!(runs.action(42, attempt, false).unwrap());
        assert!(!runs.action(42, attempt + 1, true).unwrap());
        writeln!(file, "[new] AppID 42 state changed : Fully Installed,").unwrap();
        assert_eq!(runs.state(42).unwrap().state, "exited");
        assert!(runs.action(42, attempt, true).unwrap());
        assert!(!runs.action(42, attempt, true).unwrap());
        let (next, fresh) = runs.begin(&game).unwrap();
        assert!(fresh);
        assert_ne!(next, attempt);
        assert!(!runs.action(42, attempt, false).unwrap());
        writeln!(file,"[new] AppID 42 state changed : App Running,\n[new] AppID 42 state changed : Fully Installed,").unwrap();
        assert_eq!(runs.state(42).unwrap().state, "exited");
    }
}
