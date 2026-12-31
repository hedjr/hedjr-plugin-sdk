//! What a plugin can do, worked out from its manifest alone. hedjr and the
//! tool show this, so it's known before a plugin is downloaded or run.

use {
    crate::{PluginKind, PluginManifest, SettingType},
    serde::Serialize,
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Permissions {
    pub kind: PluginKind,
    /// What it can connect to. Empty means no network access at all.
    pub servers: Vec<ServerPermission>,
    /// Everything it asks the user for.
    pub settings: Vec<SettingPermission>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ServerPermission {
    /// The host in the manifest, if there is one.
    pub host: Option<String>,
    /// Whether users can enter another server instead.
    pub editable: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SettingPermission {
    pub label: String,
    pub secret: bool,
}

pub fn permissions(manifest: &PluginManifest) -> Permissions {
    Permissions {
        kind: manifest.kind,
        servers: manifest
            .settings
            .iter()
            .filter(|s| s.kind == SettingType::Server)
            .map(|s| ServerPermission {
                host: s.default_host(),
                editable: s.is_editable(),
            })
            .collect(),
        settings: manifest
            .settings
            .iter()
            .filter(|s| s.is_editable())
            .map(|s| SettingPermission {
                label: s.label.clone().unwrap_or_else(|| s.key.clone()),
                secret: s.kind == SettingType::Secret,
            })
            .collect(),
    }
}

/// The hosts from its manifest that a plugin connects to for one user, each
/// once. `entered` says whether the user filled in the setting with that key:
/// their own server then replaces the default.
pub fn manifest_hosts(manifest: &PluginManifest, entered: impl Fn(&str) -> bool) -> Vec<String> {
    let mut hosts = Vec::new();
    for setting in &manifest.settings {
        if setting.is_editable() && entered(&setting.key) {
            continue;
        }
        if let Some(host) = setting.default_host() {
            if !hosts.contains(&host) {
                hosts.push(host);
            }
        }
    }
    hosts
}

/// The hosts `newer` connects to for this user, but `installed` doesn't.
pub fn new_hosts(
    installed: &PluginManifest,
    newer: &PluginManifest,
    entered: impl Fn(&str) -> bool,
) -> Vec<String> {
    let known = manifest_hosts(installed, &entered);
    let mut hosts = manifest_hosts(newer, &entered);
    hosts.retain(|host| !known.contains(host));
    hosts
}

#[cfg(test)]
mod tests {
    use {super::*, serde_json::json};

    fn manifest(kind: &str, settings: serde_json::Value) -> PluginManifest {
        let mut manifest = json!({
            "schema": 1, "id": "x-plugin", "name": "X", "version": "1.0.0", "description": "X",
            "author": "X", "license": "MIT", "api": "0.1", "kind": kind, "sha256": "0".repeat(64),
        });
        if settings != json!([]) {
            manifest["settings"] = settings;
        }
        PluginManifest::parse(&manifest.to_string()).unwrap()
    }

    fn fixed(host: &str) -> serde_json::Value {
        json!({"key": host, "type": "server", "default": format!("https://{host}"), "editable": false})
    }

    fn editable(default: Option<&str>) -> serde_json::Value {
        let mut setting = json!({"key": "server", "label": "Server", "type": "server"});
        if let Some(host) = default {
            setting["default"] = format!("https://{host}").into();
        }
        setting
    }

    fn notifier(settings: serde_json::Value) -> PluginManifest {
        manifest("notifications", settings)
    }

    #[test]
    fn an_importer_connects_to_nothing_and_asks_for_nothing() {
        let permissions = permissions(&manifest("trades", json!([])));
        assert_eq!(permissions.kind, PluginKind::Trades);
        assert!(permissions.servers.is_empty() && permissions.settings.is_empty());
    }

    #[test]
    fn a_fixed_server_is_shown_but_not_asked_for() {
        let permissions = permissions(&notifier(json!([
            fixed("api.example.com"),
            {"key": "chat", "label": "Chat ID", "type": "text"},
            {"key": "token", "label": "Bot token", "type": "secret"},
        ])));
        assert_eq!(
            serde_json::to_value(permissions).unwrap(),
            json!({
                "kind": "notifications",
                "servers": [{"host": "api.example.com", "editable": false}],
                "settings": [
                    {"label": "Chat ID", "secret": false},
                    {"label": "Bot token", "secret": true},
                ],
            })
        );
    }

    #[test]
    fn an_editable_server_is_asked_for_with_or_without_a_default() {
        for default in [Some("ntfy.sh"), None] {
            let permissions = permissions(&notifier(json!([editable(default)])));
            assert_eq!(
                permissions.servers,
                [ServerPermission {
                    host: default.map(str::to_string),
                    editable: true
                }]
            );
            assert_eq!(permissions.settings[0].label, "Server");
            assert!(!permissions.settings[0].secret);
        }
    }

    #[test]
    fn an_update_is_compared_by_what_it_connects_to() {
        let empty = |_: &str| false;
        let entered = |key: &str| key == "server";
        let one = notifier(json!([fixed("api.example.com")]));
        let two = notifier(json!([
            fixed("api.example.com"),
            fixed("files.example.com")
        ]));
        assert_eq!(new_hosts(&one, &two, empty), ["files.example.com"]);
        assert!(new_hosts(&two, &one, empty).is_empty());
        assert!(new_hosts(&two, &two, empty).is_empty());

        // Another default only matters to who uses it.
        let old = notifier(json!([editable(Some("ntfy.sh"))]));
        let new = notifier(json!([editable(Some("ntfy.example.com"))]));
        assert_eq!(new_hosts(&old, &new, empty), ["ntfy.example.com"]);
        assert!(new_hosts(&old, &new, entered).is_empty());

        // A server that becomes fixed counts for everyone who didn't use it.
        let mut same_key = fixed("ntfy.sh");
        same_key["key"] = "server".into();
        let now_fixed = notifier(json!([same_key]));
        assert!(new_hosts(&old, &now_fixed, empty).is_empty());
        assert_eq!(new_hosts(&old, &now_fixed, entered), ["ntfy.sh"]);
    }
}
