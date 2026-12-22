//! Explicitly temporary VM development source. The release backend never opens CDP.
use crate::{
    catalog::Catalog,
    components,
    steam::{Client, Game, SteamLibrary},
    vdf::Value,
};
use serde::Deserialize;
use std::{
    collections::BTreeMap,
    fs,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    process::Command,
    sync::OnceLock,
    time::{SystemTime, UNIX_EPOCH},
};

#[derive(Deserialize)]
struct Snapshot {
    source: String,
    initialized: bool,
    account_id: String,
    observed_at: u64,
    expires_at: u64,
    games: Vec<Entry>,
    downloads: Option<LiveDownloads>,
}
#[derive(Deserialize)]
struct LiveDownloads {
    #[serde(default)]
    available: bool,
    #[serde(default)]
    observed_at: u64,
    #[serde(default)]
    items: Vec<crate::downloads::LiveItem>,
}
#[derive(Deserialize)]
struct Entry {
    appid: u32,
    name: String,
    app_type: Option<u32>,
    cover_ext: Option<String>,
}

pub(crate) fn is_vm() -> bool {
    static VM: OnceLock<bool> = OnceLock::new();
    *VM.get_or_init(|| {
        fs::read_to_string("/etc/os-release")
            .is_ok_and(|text| text.to_lowercase().contains("bazzite"))
            && Command::new("systemd-detect-virt")
                .arg("--vm")
                .output()
                .is_ok_and(|output| {
                    output.status.success()
                        && matches!(
                            String::from_utf8_lossy(&output.stdout).trim(),
                            "qemu" | "kvm"
                        )
                })
    })
}

pub(crate) fn asset_directory() -> Option<PathBuf> {
    if !is_vm() {
        return None;
    }
    let path = std::env::var_os("STILLCONSOLE_VM_DEV_CATALOG").map(PathBuf::from)?;
    path.is_absolute()
        .then(|| path.parent().unwrap().join("covers"))
}

pub(crate) fn apply(library: &SteamLibrary, mut catalog: Catalog) -> Catalog {
    let Some(path) = std::env::var_os("STILLCONSOLE_VM_DEV_CATALOG").map(PathBuf::from) else {
        return catalog;
    };
    // Fail closed on expiry/account loss: device installs remain, previous ownership does not.
    catalog
        .games
        .retain(|game| game.installed || game.download.is_some());
    for game in &mut catalog.games {
        game.owned = None;
        game.library_cached = None;
    }
    catalog.owned_available = false;
    catalog.local_available = false;
    catalog.account_id = None;
    catalog.source = "steam-ui-vm-dev";
    let result = if is_vm() {
        read(&path, now())
    } else {
        Err("Живой каталог Steam недоступен в этой среде.")
    };
    match result {
        Ok(snapshot) => merge(library, catalog, snapshot, &path),
        Err(message) => {
            catalog.limitation = Some(message.to_owned());
            catalog
        }
    }
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn read(path: &Path, now: u64) -> Result<Snapshot, &'static str> {
    let error = "Не удалось обновить библиотеку из клиента Steam. Проверьте, что клиент запущен и выполнен вход.";
    if !path.is_absolute() {
        return Err(error);
    }
    let metadata = fs::metadata(path).map_err(|_| error)?;
    let uid = fs::metadata("/proc/self").map_err(|_| error)?.uid();
    if !metadata.is_file()
        || metadata.uid() != uid
        || metadata.mode() & 0o077 != 0
        || metadata.len() > 4 * 1024 * 1024
    {
        return Err(error);
    }
    let mut snapshot: Snapshot =
        serde_json::from_slice(&fs::read(path).map_err(|_| error)?).map_err(|_| error)?;
    if snapshot.source != "steam-ui-vm-dev"
        || !snapshot.initialized
        || snapshot.account_id.len() != 17
        || !snapshot.account_id.bytes().all(|c| c.is_ascii_digit())
        || snapshot.observed_at > now + 5
        || now.saturating_sub(snapshot.observed_at) > 15
        || snapshot.expires_at <= now
        || snapshot.expires_at > now + 600
    {
        return Err(error);
    }
    let mut ids = std::collections::HashSet::new();
    if snapshot.games.iter().any(|entry| {
        entry.appid == 0
            || entry.name.trim().is_empty()
            || !ids.insert(entry.appid)
            || entry
                .cover_ext
                .as_deref()
                .is_some_and(|ext| !matches!(ext, "jpg" | "png" | "webp"))
    }) {
        return Err(error);
    }
    if let Some(downloads) = &snapshot.downloads {
        let mut ids=std::collections::HashSet::new();
        if !downloads.available || downloads.observed_at > now+5 || now.saturating_sub(downloads.observed_at)>15 ||
            downloads.items.iter().any(|item| item.appid==0 || !ids.insert(item.appid) || item.queue_index.is_some_and(|index| index < -1) ||
                item.bytes_per_second.is_some_and(|speed| !speed.is_finite() || speed < 0.0)) {
            snapshot.downloads=None;
        }
    }
    Ok(snapshot)
}

fn merge(library: &SteamLibrary, mut catalog: Catalog, snapshot: Snapshot, path: &Path) -> Catalog {
    trace_download(228980,snapshot.downloads.as_ref().and_then(|downloads|downloads.items.iter().find(|item|item.appid==228980)),None,true);
    let (root, client) = library
        .roots
        .iter()
        .find(|(root, _)| root.is_dir())
        .cloned()
        .unwrap_or((PathBuf::new(), Client::Native));
    let mut games: BTreeMap<_, _> = catalog
        .games
        .into_iter()
        .map(|game| (game.appid, game))
        .collect();
    for entry in snapshot.games {
        let kind = match entry.app_type {
            Some(4) => Some("Tool"),
            Some(128) => Some("Driver"),
            Some(256) => Some("Config"),
            Some(1) => Some("Game"),
            Some(8) => Some("Demo"),
            _ => None,
        };
        if entry
            .app_type
            .is_some_and(|kind| kind & (0x80000000 | 0x40000000) != 0)
        {
            continue;
        }
        let metadata = kind
            .map(|kind| vec![("type".to_owned(), Value::Text(kind.to_owned()))])
            .unwrap_or_default();
        if components::is_service(entry.appid, &entry.name, "", &metadata) {
            if entry.appid==228980 { trace_download(entry.appid,snapshot.downloads.as_ref().and_then(|downloads|downloads.items.iter().find(|item|item.appid==entry.appid)),None,true); }
            continue;
        }
        let cover = entry.cover_ext.and_then(|ext| {
            let relative = format!("{}/{}.{}", snapshot.account_id, entry.appid, ext);
            let metadata = path
                .parent()
                .unwrap()
                .join("covers")
                .join(&relative)
                .metadata()
                .ok()?;
            metadata.is_file().then(|| {
                format!(
                    "/vm-covers/{relative}?v={}-{}-{}",
                    metadata.mtime(),
                    metadata.mtime_nsec(),
                    metadata.len()
                )
            })
        });
        let local_present=games.contains_key(&entry.appid);
        let game = games.entry(entry.appid).or_insert(Game {
            appid: entry.appid,
            name: entry.name.clone(),
            installed: false,
            owned: Some(true),
            library_cached: Some(true),
            last_owner: None,
            download: None,
            cover_url: None,
            client,
            content_log: root.join("logs/content_log.txt"),
        });
        game.name = entry.name;
        game.owned = Some(true);
        game.library_cached = Some(true);
        game.cover_url = cover;
        if let Some(item) = snapshot.downloads.as_ref().and_then(|downloads| downloads.items.iter().find(|item| item.appid==game.appid)) {
            if !local_present && item.active==Some(false) && item.queue_index==Some(-1) {
                // A stopped historical entry cannot resurrect a removed install.
                game.download=None;
            } else if item.active.is_some() || item.paused.is_some() || item.queue_index.is_some() || item.completed==Some(true) {
                game.download=crate::downloads::from_live(item,game.installed,game.download.is_some(),game.download.as_ref());
            } else if let Some(progress)=game.download.as_mut() {
                // A partial native record may update counters without flags.
                // Keep the manifest's activity proof, never infer an empty queue.
                progress.downloaded_bytes=item.downloaded_bytes.or(progress.downloaded_bytes);
                progress.total_bytes=item.total_bytes.filter(|bytes| *bytes>0).or(progress.total_bytes);
                progress.percent=progress.downloaded_bytes.zip(progress.total_bytes).filter(|(done,total)|done<=total).map(|(done,total)|done as f64/total as f64*100.0);
                progress.bytes_per_second=item.bytes_per_second;progress.seconds_remaining=item.seconds_remaining;
            }
            trace_download(game.appid,Some(item),game.download.as_ref(),false);
        }
    }
    let mut games: Vec<_> = games.into_values().collect();
    games.sort_by_key(|game| game.name.to_lowercase());
    catalog.games = games;
    catalog.owned_available = true;
    catalog.local_available = true;
    catalog.account_id = Some(snapshot.account_id);
    catalog.limitation = None;
    catalog
}

fn trace_download(appid:u32,input:Option<&crate::downloads::LiveItem>,output:Option<&crate::downloads::Download>,filtered:bool) {
    use std::{collections::HashSet,sync::Mutex};
    static LOGGED:OnceLock<Mutex<HashSet<u32>>>=OnceLock::new();
    let Some(input)=input else{return};
    let has_values=input.total_bytes.is_some_and(|bytes|bytes>0) || input.progress_entries.iter().any(|entry|entry.total_bytes.is_some_and(|bytes|bytes>0)) || output.is_some_and(|data|data.total_bytes.is_some_and(|bytes|bytes>0));
    if !matches!(appid,15100|228980) || (!has_values && !filtered) {return;}
    if let Ok(mut logged)=LOGGED.get_or_init(Default::default).lock() {
        if logged.insert(appid) { eprintln!("{}",serde_json::json!({"download_values":{"stage":"rust","appid":appid,"input":[input.downloaded_bytes,input.total_bytes],"progress":input.progress_entries,"output":output,"byte_source":crate::downloads::live_bytes(input,output).3,"filtered_service":filtered}})); }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;
    fn fixture() -> tempfile::TempDir {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/test-fixtures");
        fs::create_dir_all(&path).unwrap();
        tempfile::tempdir_in(path).unwrap()
    }
    fn write(path: &Path, value: &serde_json::Value) {
        fs::write(path, value.to_string()).unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o600)).unwrap();
    }
    fn data() -> serde_json::Value {
        serde_json::json!({"source":"steam-ui-vm-dev","initialized":true,"account_id":"76561198000000000","observed_at":100,"expires_at":115,"games":[{"appid":42,"name":"Actual Steam title","app_type":1,"cover_ext":"png"},{"appid":1493710,"name":"Renamed Proton","app_type":4,"cover_ext":null},{"appid":73,"name":"Proton Pulse","app_type":1,"cover_ext":null}]})
    }
    #[test]
    fn live_names_owned_flags_artwork_and_service_filter() {
        let home = fixture();
        let path = home.path().join("catalog.json");
        write(&path, &data());
        let covers = home.path().join("covers/76561198000000000");
        fs::create_dir_all(&covers).unwrap();
        fs::write(covers.join("42.png"), b"fixture artwork").unwrap();
        let library = SteamLibrary::for_user(home.path(), None);
        let catalog = Catalog {
            games: vec![],
            owned_available: false,
            local_available: false,
            account_id: None,
            limitation: None,
            source: "local-cache",
        };
        let catalog = merge(&library, catalog, read(&path, 101).unwrap(), &path);
        assert_eq!(catalog.games.len(), 2);
        assert!(catalog.owned_available);
        assert_eq!(catalog.games[0].name, "Actual Steam title");
        assert_eq!(catalog.games[0].owned, Some(true));
        assert!(
            catalog.games[0]
                .cover_url
                .as_deref()
                .unwrap()
                .starts_with("/vm-covers/76561198000000000/42.png?v=")
        );
        assert!(catalog.limitation.is_none());
        assert!(catalog.games.iter().any(|game| game.name == "Proton Pulse"));
    }
    #[test]
    fn stale_uninitialized_unsafe_or_deleted_snapshots_never_prove_ownership() {
        let home = fixture();
        let path = home.path().join("catalog.json");
        let mut value = data();
        write(&path, &value);
        assert!(read(&path, 116).is_err());
        value["initialized"] = false.into();
        write(&path, &value);
        assert!(read(&path, 101).is_err());
        value = data();
        value["games"][0]["cover_ext"] = "../../secret".into();
        write(&path, &value);
        assert!(read(&path, 101).is_err());
        write(&path, &data());
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
        assert!(read(&path, 101).is_err());
        fs::remove_file(&path).unwrap();
        assert!(read(&path, 101).is_err());
    }
    #[test]
    fn live_downloads_reach_catalog_and_override_delayed_manifest_counters() {
        let home=fixture();let path=home.path().join("catalog.json");
        let library=SteamLibrary::for_user(home.path(),None);
        let mut value=data();
        value["downloads"]=serde_json::json!({"available":true,"observed_at":100,"items":[{"appid":42,"active":true,"downloaded_bytes":250,"total_bytes":1000,"bytes_per_second":120.0,"seconds_remaining":7}]});
        let catalog=||Catalog {games:vec![],owned_available:false,local_available:false,account_id:None,limitation:None,source:"local-cache"};
        write(&path,&value);
        let result=merge(&library,catalog(),read(&path,101).unwrap(),&path);
        let progress=result.games.iter().find(|game|game.appid==42).unwrap().download.as_ref().unwrap();
        assert_eq!(progress.percent,Some(25.0));assert_eq!(progress.bytes_per_second,Some(120.0));
        value["downloads"]["items"][0]["downloaded_bytes"]=500.into();
        value["downloads"]["items"][0]["active"]=false.into();value["downloads"]["items"][0]["paused"]=true.into();
        write(&path,&value);
        let result=merge(&library,catalog(),read(&path,102).unwrap(),&path);
        let progress=result.games.iter().find(|game|game.appid==42).unwrap().download.as_ref().unwrap();
        assert_eq!(progress.percent,Some(50.0));assert_eq!(progress.status,"Приостановлено");assert_eq!(progress.bytes_per_second,None);
        assert!(result.games.iter().find(|game|game.appid==73).unwrap().download.is_none());
        value["downloads"]["items"][0]["queue_index"]=(-1).into();
        value["downloads"]["items"][0]["paused"]=false.into();write(&path,&value);
        let result=merge(&library,catalog(),read(&path,103).unwrap(),&path);
        assert!(result.games.iter().find(|game|game.appid==42).unwrap().download.is_none(),"a stopped entry cannot resurrect a removed manifest");
    }
    #[test]
    fn vm_15100_zero_array_uses_own_manifest_and_never_redistributable_values() {
        let home=fixture();let path=home.path().join("catalog.json");
        let apps=home.path().join(".local/share/Steam/steamapps");
        fs::create_dir_all(apps.join("common/15100")).unwrap();
        let manifest=|done|fs::write(apps.join("appmanifest_15100.acf"),format!(r#""AppState" {{ "appid" "15100" "name" "Game" "StateFlags" "1026" "installdir" "15100" "BytesDownloaded" "{done}" "BytesToDownload" "1000" }}"#)).unwrap();
        manifest(250);
        let library=SteamLibrary::for_user(home.path(),None);
        let catalog=||Catalog {games:library.scan_local().unwrap(),owned_available:false,local_available:true,account_id:None,limitation:None,source:"local-cache"};
        let mut value=data();
        value["games"]=serde_json::json!([{"appid":15100,"name":"Game","app_type":1},{"appid":228980,"name":"System","app_type":4}]);
        let zero:Vec<_>=(0..7).map(|index|serde_json::json!({"index":index,"downloaded_bytes":0,"total_bytes":0,"seconds_remaining":0})).collect();
        value["downloads"]=serde_json::json!({"available":true,"observed_at":100,"items":[{"appid":15100,"active":true,"downloaded_bytes":0,"total_bytes":0,"bytes_per_second":50.0,"seconds_remaining":15,"progress_entries":zero},{"appid":228980,"active":true,"downloaded_bytes":900,"total_bytes":1000,"bytes_per_second":999.0}]});
        write(&path,&value);
        let result=merge(&library,catalog(),read(&path,101).unwrap(),&path);
        let progress=result.games.iter().find(|game|game.appid==15100).unwrap().download.as_ref().unwrap();
        assert_eq!(progress.downloaded_bytes,Some(250));assert_eq!(progress.percent,Some(25.0));assert_eq!(progress.bytes_per_second,Some(50.0));
        assert!(!result.games.iter().any(|game|game.appid==228980));
        manifest(500);write(&path,&value);
        let result=merge(&library,catalog(),read(&path,102).unwrap(),&path);
        assert_eq!(result.games.iter().find(|game|game.appid==15100).unwrap().download.as_ref().unwrap().percent,Some(50.0));
        value["downloads"]["items"][0]["progress_entries"][4]=serde_json::json!({"index":4,"downloaded_bytes":600,"total_bytes":1000,"seconds_remaining":4});
        write(&path,&value);
        let result=merge(&library,catalog(),read(&path,103).unwrap(),&path);
        assert_eq!(result.games.iter().find(|game|game.appid==15100).unwrap().download.as_ref().unwrap().percent,Some(60.0));
        value["downloads"]["items"][0]["progress_entries"][2]=serde_json::json!({"index":2,"downloaded_bytes":700,"total_bytes":1000,"seconds_remaining":3});
        write(&path,&value);
        let result=merge(&library,catalog(),read(&path,104).unwrap(),&path);
        assert_eq!(result.games.iter().find(|game|game.appid==15100).unwrap().download.as_ref().unwrap().percent,Some(50.0),"ambiguous array stages must fall back, never guess an index");
    }
}
