//! The settings a plugin with network access declares in its manifest. Those of
//! the type `server` are also the only addresses it can connect to.

use {
    crate::{HostError, HostResult, PluginKind},
    reqwest::Url,
    serde::{Deserialize, Serialize},
    std::collections::HashSet,
    url::Host,
};

const MAX_SETTINGS: usize = 20;

/// Names that never lead to a public server.
const PRIVATE_NAMES: [&str; 8] = [
    "localhost",
    "local",
    "internal",
    "lan",
    "arpa",
    "test",
    "invalid",
    "onion",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SettingType {
    Text,
    /// Stored encrypted, and never shown again.
    Secret,
    /// An address the plugin may connect to.
    Server,
}

impl std::fmt::Display for SettingType {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            SettingType::Text => "text",
            SettingType::Secret => "secret",
            SettingType::Server => "server",
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Setting {
    pub key: String,
    /// Only a server that users can't change may lack one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(rename = "type")]
    pub kind: SettingType,
    #[serde(default, skip_serializing_if = "is_false")]
    pub required: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub help: Option<String>,
    /// Only for a server. Without it, users can change the server.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub editable: Option<bool>,
}

fn is_false(value: &bool) -> bool {
    !value
}

impl Setting {
    /// Whether users can enter a value.
    pub fn is_editable(&self) -> bool {
        self.editable != Some(false)
    }

    pub fn is_fixed_server(&self) -> bool {
        self.kind == SettingType::Server && !self.is_editable()
    }

    /// The host of a server's default.
    pub fn default_host(&self) -> Option<String> {
        if self.kind != SettingType::Server {
            return None;
        }
        let url = Url::parse(self.default.as_deref()?).ok()?;
        url.host_str().map(str::to_string)
    }

    fn validate(&self) -> Result<(), String> {
        let refuse = |reason: &str| Err(format!("the setting '{}' {reason}", self.key));
        if self.key.trim().is_empty() {
            return Err("a setting has a blank key".to_string());
        }
        if self.kind != SettingType::Server && self.editable.is_some() {
            return refuse("has 'editable', which is only for the type 'server'");
        }
        if self.is_editable() && self.label.as_deref().is_none_or(|l| l.trim().is_empty()) {
            return refuse("needs a label");
        }
        match (&self.default, self.kind) {
            (Some(_), SettingType::Secret) => refuse("is a secret, so it can't have a default"),
            (Some(default), SettingType::Server) => check_default_server(default).map_err(|e| {
                format!(
                    "the setting '{}' has the default '{default}': {e}",
                    self.key
                )
            }),
            (Some(default), SettingType::Text) if default.trim().is_empty() => {
                refuse("has a blank default; leave it out instead")
            }
            (None, SettingType::Server) if !self.is_editable() => {
                refuse("can't be changed by users, so it needs a default")
            }
            _ => Ok(()),
        }
    }
}

/// Checks everything about settings except whether the plugin's kind has any,
/// which only the build knows.
pub(crate) fn validate(settings: &[Setting]) -> Result<(), String> {
    if settings.len() > MAX_SETTINGS {
        return Err(format!(
            "it has {} settings, but at most {MAX_SETTINGS} are allowed",
            settings.len()
        ));
    }
    let mut keys = HashSet::new();
    for setting in settings {
        setting.validate()?;
        if !keys.insert(&setting.key) {
            return Err(format!("the setting '{}' is there twice", setting.key));
        }
    }
    let editable: Vec<String> = settings
        .iter()
        .filter(|s| s.kind == SettingType::Server && s.is_editable())
        .map(|s| format!("'{}'", s.key))
        .collect();
    if editable.len() > 1 {
        return Err(format!(
            "only one server can be editable, but {} are; add \"editable\": false to the others",
            editable.join(" and ")
        ));
    }
    Ok(())
}

/// Checks that a plugin of this kind can have these settings.
pub(crate) fn check_fit(kind: PluginKind, settings: &[Setting]) -> Result<(), String> {
    let servers = settings.iter().any(|s| s.kind == SettingType::Server);
    match kind {
        PluginKind::Notifications | PluginKind::Prices if !servers => Err(format!(
            "a plugin that {} can only connect to its settings of the type 'server', and it has \
             none, so it couldn't connect to anything",
            kind.does()
        )),
        PluginKind::Notifications | PluginKind::Prices => Ok(()),
        PluginKind::Transactions | PluginKind::Trades if settings.is_empty() => Ok(()),
        PluginKind::Transactions | PluginKind::Trades => Err(format!(
            "it has 'settings', but the plugin {}, and only a notification plugin or a \
             price plugin can have those",
            kind.does()
        )),
    }
}

/// A server that everyone who uses the plugin connects to has to be public and
/// secure. The text has to be what it looks like, because people judge it.
fn check_default_server(text: &str) -> Result<(), String> {
    const RULE: &str = "it has to be an https:// address with one full, public host name";
    let refuse = |reason: &str| Err(format!("{reason}; {RULE}"));

    let url = parse_server(text).map_err(|e| format!("{e}; {RULE}"))?;
    if url.scheme() != "https" {
        return refuse("it isn't secure");
    }
    if url.port().is_some() {
        return refuse("it has another port than the standard one");
    }
    let Some(Host::Domain(host)) = url.host() else {
        return refuse("an IP address isn't allowed");
    };
    if host.contains('*') {
        return refuse("a wildcard isn't allowed");
    }
    let last = host.rsplit('.').next().unwrap_or_default();
    if !host.contains('.') || host.split('.').any(str::is_empty) || PRIVATE_NAMES.contains(&last) {
        return refuse("it isn't a full, public name");
    }
    Ok(())
}

/// A server as a user enters it, which may be anywhere, also on their own
/// network.
pub fn parse_server(text: &str) -> Result<Url, String> {
    let text = text.trim();
    let lower = text.to_ascii_lowercase();
    if !lower.starts_with("https://") && !lower.starts_with("http://") {
        return Err("it has to start with https:// or http://".to_string());
    }
    if text.contains(|c: char| c.is_whitespace() || c.is_control() || c == '\\') {
        return Err("it isn't a valid address".to_string());
    }
    let url = Url::parse(text).map_err(|e| format!("it isn't a valid address ({e})"))?;
    if !url.username().is_empty() || url.password().is_some() {
        return Err("it can't contain a user name or password".to_string());
    }
    if url.query().is_some() || url.fragment().is_some() {
        return Err("it can't contain a query or a fragment".to_string());
    }
    Ok(url)
}

/// As [`parse_server`], with an error for whoever entered it.
pub fn check_user_server(label: &str, text: &str) -> HostResult<Url> {
    parse_server(text).map_err(|e| HostError::InvalidInput(format!("'{label}' can't be used: {e}")))
}
