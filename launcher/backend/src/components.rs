//! Read-only classification of Steam infrastructure, never an uninstall operation.
use crate::vdf::{self, Object, Value};

const SERVICE_APPIDS: &[u32] = &[
    1007, 228980, // Steamworks SDK Redist / Common Redistributables
    250820, 413080, // SteamVR / Steam Controller Configs
    858280, 961940, 1054830, 1113280, 1245040, 1420170, // Proton 3.7–5.13
    1493710, 1580130, 1887720, 2180100, 2348590, 2805730,
    3658110, // Experimental, 6–10, Hotfix
    1070560, 1391110, 1628350, 4183110, // Steam Linux Runtime scout / soldier / sniper / 4.0
];

pub fn is_service(appid: u32, name: &str, directory: &str, metadata: &Object) -> bool {
    if SERVICE_APPIDS.contains(&appid) {
        return true;
    }
    let kind = vdf::field(metadata, "AppType")
        .or_else(|| vdf::field(metadata, "type"))
        .or_else(|| {
            vdf::field(metadata, "common")
                .and_then(Value::object)
                .and_then(|common| vdf::field(common, "type"))
        })
        .and_then(Value::text)
        .map(|kind| kind.trim().to_ascii_lowercase());
    match kind.as_deref() {
        Some("tool" | "config" | "driver" | "depotonly" | "redistributable") => return true,
        // Do not mistake a real game with a similar title for a compatibility tool.
        Some("game" | "demo") => return false,
        _ => {}
    }
    service_name(name) || service_name(directory)
}

fn service_name(name: &str) -> bool {
    let name = name.to_ascii_lowercase().replace(['-', '_'], " ");
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    if matches!(
        name.as_str(),
        "steamworks common redistributables"
            | "steamworks sdk redist"
            | "steamvr"
            | "steam controller configs"
            | "steam controller firmware"
    ) {
        return true;
    }
    if name == "steam linux runtime"
        || name.starts_with("steam linux runtime ")
        || name == "steamlinuxruntime"
        || name.starts_with("steamlinuxruntime ")
    {
        return true;
    }
    let Some(version) = name
        .strip_prefix("proton ")
        .or_else(|| name.strip_prefix("ge proton").map(str::trim))
    else {
        return name == "proton";
    };
    if matches!(version, "experimental" | "hotfix" | "next") {
        return true;
    }
    let mut parts = version.split_whitespace();
    let Some(number) = parts.next() else {
        return false;
    };
    number.bytes().any(|c| c.is_ascii_digit())
        && number.bytes().all(|c| c.is_ascii_digit() || c == b'.')
        && parts.all(|part| {
            part.bytes().all(|c| c.is_ascii_digit())
                || matches!(
                    part.trim_matches(['(', ')']),
                    "beta" | "rc" | "experimental" | "hotfix"
                )
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_ids_win_even_if_names_have_changed() {
        for id in SERVICE_APPIDS {
            assert!(is_service(*id, "Renamed", "Folder", &vec![]));
        }
    }

    #[test]
    fn recognizes_service_names_and_install_metadata_without_broad_proton_substrings() {
        for name in [
            "Proton - Experimental",
            " PROTON 12.0-4 ",
            "Proton Hotfix",
            "Proton 11.0 (Beta)",
            "GE-Proton9-2",
            "Steam Linux Runtime 4.0",
            "SteamLinuxRuntime_sniper",
            "Steamworks Common Redistributables",
        ] {
            assert!(is_service(9000000, name, "folder", &vec![]), "{name}");
        }
        for name in [
            "Proton Pulse",
            "Protonwar",
            "Proton 9.0 Adventures",
            "SteamWorld Dig",
            "Runtime",
            "Experimental",
            "A Proton Story",
        ] {
            assert!(!is_service(9000000, name, "folder", &vec![]), "{name}");
        }
        assert!(is_service(
            9000000,
            "Renamed",
            "SteamLinuxRuntime_soldier",
            &vec![]
        ));
        let tool = vdf::parse("common { type Tool }").unwrap();
        assert!(is_service(9000000, "Unknown Steam helper", "folder", &tool));
        let game = vdf::parse("AppType Game").unwrap();
        assert!(!is_service(9000000, "Proton 12.0", "folder", &game));
    }
}
