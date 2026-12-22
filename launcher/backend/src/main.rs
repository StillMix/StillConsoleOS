use std::{env, io, path::PathBuf, sync::Arc};
use stillconsole_backend::{
    ADDRESS, AppState, app,
    steam::{SteamLauncher, SteamLibrary},
};

#[tokio::main]
async fn main() -> io::Result<()> {
    let dist = env::args_os()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("launcher/dist"));
    let dist = std::fs::canonicalize(dist)?;
    if !dist.join("index.html").is_file() {
        return Err(io::Error::other(
            "Frontend not built: run npm run build in launcher/ and pass its dist directory",
        ));
    }
    let state = AppState {
        library: SteamLibrary::current_user()?,
        launcher: Arc::new(SteamLauncher),
    };
    let listener = tokio::net::TcpListener::bind(ADDRESS).await?;
    println!(
        "StillConsole: http://{ADDRESS} (frontend: {})",
        dist.display()
    );
    axum::serve(listener, app(state, dist))
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await
}
