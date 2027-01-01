//! `hedjr-plugin.json`: what a plugin says about itself.
//!
//! There are two forms. The author writes and commits an [`AuthorManifest`].
//! Packaging adds what only the build knows, and that [`PluginManifest`] is
//! published with each release. Neither can be created from text without being
//! validated.

use {
    crate::{
        settings::{self, Setting},
        validate_plugin_id, HostError, HostResult, PluginKind, API_VERSION,
    },
    serde::{Deserialize, Serialize},
    serde_json::Value,
    std::cmp::Ordering,
};

/// The name of both forms of the file.
pub const MANIFEST_FILE: &str = "hedjr-plugin.json";

/// The name of a plugin's code, in a release and wherever a plugin is stored.
pub const PLUGIN_FILE: &str = "plugin.wasm";

/// The one manifest format version this build understands.
pub const MANIFEST_SCHEMA: u32 = 1;

const AUTHOR_FIELDS: [&str; 6] = ["id", "name", "version", "description", "author", "license"];

/// Fields of the author's file that only some plugins have.
const OPTIONAL_FIELDS: [&str; 1] = ["settings"];

/// The `hedjr-plugin.json` an author writes: the only source of these details.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AuthorManifest {
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: String,
    pub author: String,
    pub license: String,
    /// Only for a plugin with network access.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub settings: Vec<Setting>,
}

impl AuthorManifest {
    /// Unknown fields are refused, so a misspelt one, or a published manifest
    /// copied into the repository, is noticed.
    pub fn parse(text: &str) -> HostResult<Self> {
        let value = parse_object(text)?;
        let known = [&AUTHOR_FIELDS[..], &OPTIONAL_FIELDS[..]].concat();
        if let Some(unknown) = value
            .as_object()
            .and_then(|fields| fields.keys().find(|key| !known.contains(&key.as_str())))
        {
            return Err(invalid(format!(
                "it has an unknown field '{unknown}'; the fields are {}",
                known.join(", ")
            )));
        }
        check_present(&value, &AUTHOR_FIELDS)?;
        let manifest: AuthorManifest =
            serde_json::from_str(text).map_err(|e| invalid(e.to_string()))?;
        manifest.validate()?;
        Ok(manifest)
    }

    pub fn validate(&self) -> HostResult<()> {
        validate_plugin_id(&self.id)?;
        for (field, value) in [
            ("name", &self.name),
            ("version", &self.version),
            ("description", &self.description),
            ("author", &self.author),
            ("license", &self.license),
        ] {
            check_not_blank(field, value)?;
        }
        validate_version(&self.version)?;
        settings::validate(&self.settings).map_err(invalid)
    }

    /// The manifest to publish for a build of this plugin.
    pub fn publish(&self, kind: PluginKind, sha256: &str) -> PluginManifest {
        PluginManifest {
            schema: MANIFEST_SCHEMA,
            id: self.id.clone(),
            name: self.name.clone(),
            version: self.version.clone(),
            description: self.description.clone(),
            author: self.author.clone(),
            license: self.license.clone(),
            settings: self.settings.clone(),
            api: API_VERSION.to_string(),
            kind,
            sha256: sha256.to_string(),
        }
    }
}

/// The `hedjr-plugin.json` in a release. It describes the one version it is
/// published with.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginManifest {
    pub schema: u32,
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: String,
    pub author: String,
    pub license: String,
    /// Only for a plugin with network access, so an importer's manifest is the same as
    /// before these existed.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub settings: Vec<Setting>,
    /// The plugin api the version implements.
    pub api: String,
    pub kind: PluginKind,
    /// Of the `plugin.wasm` it is published with.
    pub sha256: String,
}

impl PluginManifest {
    /// Unknown fields are ignored, so fields can be added later. Not in
    /// `settings`: a user has to see everything a plugin asks for.
    pub fn parse(text: &str) -> HostResult<Self> {
        let value = parse_object(text)?;
        match value.get("schema") {
            None => {
                return Err(invalid(format!(
                    "it isn't a complete published manifest: 'schema' is missing. \
                     A release needs the {MANIFEST_FILE} that `hedjr-plugin package` writes, \
                     not the one in the repository"
                )))
            }
            Some(schema) if schema.as_u64() != Some(u64::from(MANIFEST_SCHEMA)) => {
                return Err(invalid(format!(
                    "it uses schema {schema}, but schema {MANIFEST_SCHEMA} is supported"
                )))
            }
            Some(_) => {}
        }
        check_present(&value, &AUTHOR_FIELDS)?;
        check_present(&value, &["api", "kind", "sha256"])?;
        let manifest: PluginManifest =
            serde_json::from_str(text).map_err(|e| invalid(e.to_string()))?;
        manifest.author_details().validate()?;
        manifest.check_settings()?;
        if parse_api(&manifest.api).is_none() {
            return Err(invalid(format!(
                "'{}' is not a valid api; it has to be two numbers, such as 0.1",
                manifest.api
            )));
        }
        let hash_ok = manifest.sha256.len() == 64
            && manifest
                .sha256
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
        if !hash_ok {
            return Err(invalid(
                "'sha256' has to be 64 lower-case hexadecimal digits".to_string(),
            ));
        }
        Ok(manifest)
    }

    /// Whether a plugin of this kind can have these settings.
    pub fn check_settings(&self) -> HostResult<()> {
        settings::check_fit(self.kind, &self.settings).map_err(invalid)
    }

    fn author_details(&self) -> AuthorManifest {
        AuthorManifest {
            id: self.id.clone(),
            name: self.name.clone(),
            version: self.version.clone(),
            description: self.description.clone(),
            author: self.author.clone(),
            license: self.license.clone(),
            settings: self.settings.clone(),
        }
    }

    /// The file as `package` writes it.
    pub fn to_json(&self) -> String {
        let json = serde_json::to_string_pretty(self).expect("a manifest is always valid JSON");
        format!("{json}\n")
    }

    /// Whether this version runs on a host implementing `host_api`.
    pub fn runs_on(&self, host_api: &str) -> bool {
        api_compatible(&self.api, host_api)
    }

    /// As [`Self::runs_on`], with an error that says what is needed.
    pub fn check_api(&self, host_api: &str) -> HostResult<()> {
        if self.runs_on(host_api) {
            return Ok(());
        }
        Err(HostError::InvalidInput(format!(
            "{} {} needs plugin api {}, but this version of hedjr runs api {host_api}; upgrade hedjr to use it",
            self.name, self.version, self.api
        )))
    }
}

fn invalid(reason: String) -> HostError {
    HostError::InvalidInput(format!("invalid {MANIFEST_FILE}: {reason}"))
}

fn parse_object(text: &str) -> HostResult<Value> {
    let value: Value = serde_json::from_str(text).map_err(|e| invalid(e.to_string()))?;
    if value.is_object() {
        Ok(value)
    } else {
        Err(invalid("it has to be a JSON object".to_string()))
    }
}

fn check_present(value: &Value, fields: &[&str]) -> HostResult<()> {
    let missing: Vec<String> = fields
        .iter()
        .filter(|field| value.get(**field).is_none())
        .map(|field| format!("'{field}'"))
        .collect();
    match missing.as_slice() {
        [] => Ok(()),
        [one] => Err(invalid(format!("{one} is required, but missing"))),
        many => Err(invalid(format!(
            "{} are required, but missing",
            many.join(", ")
        ))),
    }
}

fn check_not_blank(field: &str, value: &str) -> HostResult<()> {
    if value.trim().is_empty() {
        Err(invalid(format!("'{field}' is required, but blank")))
    } else {
        Ok(())
    }
}

/// `major.minor.patch`, optionally with a pre-release such as `-beta.1`. No
/// `v`, and no leading zeros, so each version is written in only one way and
/// is safe in a URL.
pub fn validate_version(version: &str) -> HostResult<()> {
    let (release, pre) = match version.split_once('-') {
        Some((release, pre)) => (release, Some(pre)),
        None => (version, None),
    };
    let numbers: Vec<&str> = release.split('.').collect();
    let valid = numbers.len() == 3
        && numbers.iter().all(|n| is_plain_number(n))
        && pre.is_none_or(|pre| {
            pre.split('.').all(|part| {
                !part.is_empty() && part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
            })
        });
    if valid {
        Ok(())
    } else {
        Err(invalid(format!(
            "'{version}' is not a valid version; use three numbers, such as 1.0.0"
        )))
    }
}

fn is_plain_number(text: &str) -> bool {
    text.bytes().all(|b| b.is_ascii_digit())
        && text.parse::<u64>().is_ok()
        && (text == "0" || !text.starts_with('0'))
}

fn parse_api(api: &str) -> Option<(u64, u64)> {
    let (major, minor) = api.split_once('.')?;
    (is_plain_number(major) && is_plain_number(minor))
        .then(|| Some((major.parse().ok()?, minor.parse().ok()?)))
        .flatten()
}

/// Whether a plugin built against `plugin_api` runs on a host implementing
/// `host_api`. Before 1.0 every minor version may break compatibility;
/// afterwards a host runs plugins from its major version up to its minor.
pub fn api_compatible(plugin_api: &str, host_api: &str) -> bool {
    match (parse_api(plugin_api), parse_api(host_api)) {
        (Some((0, plugin_minor)), Some((0, host_minor))) => plugin_minor == host_minor,
        (Some((plugin_major, plugin_minor)), Some((host_major, host_minor))) => {
            plugin_major == host_major && plugin_minor <= host_minor
        }
        _ => false,
    }
}

/// Orders `major.minor.patch[-pre]` versions; a pre-release sorts before its
/// release. Anything unparseable falls back to comparing text.
pub fn compare_versions(a: &str, b: &str) -> Ordering {
    fn parse(v: &str) -> Option<(Vec<u64>, Option<&str>)> {
        let (release, pre) = match v.split_once('-') {
            Some((release, pre)) => (release, Some(pre)),
            None => (v, None),
        };
        let numbers = release
            .split('.')
            .map(|part| part.parse().ok())
            .collect::<Option<Vec<u64>>>()?;
        Some((numbers, pre))
    }
    match (parse(a), parse(b)) {
        (Some((a_numbers, a_pre)), Some((b_numbers, b_pre))) => a_numbers
            .cmp(&b_numbers)
            .then_with(|| match (a_pre, b_pre) {
                (None, None) => Ordering::Equal,
                (None, Some(_)) => Ordering::Greater,
                (Some(_), None) => Ordering::Less,
                (Some(a), Some(b)) => compare_pre_releases(a, b),
            }),
        _ => a.cmp(b),
    }
}

/// As semver does: part by part, with numbers compared as numbers and sorted
/// before words, so `beta.10` comes after `beta.2`.
fn compare_pre_releases(a: &str, b: &str) -> Ordering {
    let part = |part: &str| match part.parse::<u64>() {
        Ok(number) => (0, number, String::new()),
        Err(_) => (1, 0, part.to_string()),
    };
    a.split('.').map(part).cmp(b.split('.').map(part))
}

#[cfg(test)]
mod tests {
    use {super::*, serde_json::json};

    const AUTHOR: &str = r#"{
  "id": "my-bank",
  "name": "My Bank CSV",
  "version": "1.1.0",
  "description": "Imports CSV statements from My Bank",
  "author": "Alex Example",
  "license": "MIT OR Apache-2.0"
}"#;

    fn hash() -> String {
        "0123456789abcdef".repeat(4)
    }

    fn published() -> PluginManifest {
        AuthorManifest::parse(AUTHOR)
            .unwrap()
            .publish(PluginKind::Transactions, &hash())
    }

    /// `manifest` as JSON with one field replaced, or removed when `None`.
    fn with(manifest: &impl Serialize, field: &str, value: Option<Value>) -> String {
        let mut json = serde_json::to_value(manifest).unwrap();
        let fields = json.as_object_mut().unwrap();
        match value {
            Some(value) => fields.insert(field.to_string(), value),
            None => fields.remove(field),
        };
        json.to_string()
    }

    fn author_error(text: &str) -> String {
        AuthorManifest::parse(text).unwrap_err().to_string()
    }

    fn published_error(text: &str) -> String {
        PluginManifest::parse(text).unwrap_err().to_string()
    }

    #[test]
    fn both_forms_round_trip() {
        let author = AuthorManifest::parse(AUTHOR).unwrap();
        assert_eq!(serde_json::to_string_pretty(&author).unwrap(), AUTHOR);

        let text = published().to_json();
        let parsed = PluginManifest::parse(&text).unwrap();
        assert_eq!(parsed, published());
        assert_eq!(parsed.to_json(), text);
        assert!(text.starts_with("{\n  \"schema\": 1,"), "{text}");
        assert!(text.contains("\"kind\": \"transactions\""), "{text}");
    }

    /// `AUTHOR` with these settings.
    fn author_with(settings: Value) -> String {
        with(
            &AuthorManifest::parse(AUTHOR).unwrap(),
            "settings",
            Some(settings),
        )
    }

    fn notifier(settings: Value) -> HostResult<PluginManifest> {
        with_network(PluginKind::Notifications, settings)
    }

    fn with_network(kind: PluginKind, settings: Value) -> HostResult<PluginManifest> {
        let author = AuthorManifest::parse(&author_with(settings))?;
        PluginManifest::parse(&author.publish(kind, &hash()).to_json())
    }

    fn ntfy() -> Value {
        json!([
            {"key": "server", "label": "Server", "type": "server", "default": "https://ntfy.sh"},
            {"key": "topic", "label": "Topic", "type": "text", "required": true, "help": "Secret"},
            {"key": "token", "label": "Access token", "type": "secret"},
        ])
    }

    #[test]
    fn settings_are_published_as_the_author_wrote_them() {
        let manifest = notifier(ntfy()).unwrap();
        assert_eq!(serde_json::to_value(&manifest.settings).unwrap(), ntfy());
        assert!(manifest.settings[1].required && !manifest.settings[2].required);
    }

    #[test]
    fn an_importers_manifest_has_no_settings_field() {
        assert!(!published().to_json().contains("settings"));
        assert!(
            !serde_json::to_string(&AuthorManifest::parse(AUTHOR).unwrap())
                .unwrap()
                .contains("settings")
        );
    }

    fn server(change: Value) -> Value {
        let mut setting = json!({"key": "server", "label": "Server", "type": "server"});
        for (field, value) in change.as_object().unwrap() {
            setting[field] = value.clone();
        }
        setting
    }

    #[test]
    fn allowed_servers() {
        let fixed = |key: &str| {
            json!({"key": key, "type": "server", "default": "https://api.example.com",
                   "editable": false})
        };
        for settings in [
            json!([server(json!({}))]),
            json!([server(json!({"required": true}))]),
            json!([server(
                json!({"default": "https://ntfy.sh/path", "editable": true})
            )]),
            json!([fixed("a")]),
            json!([fixed("a"), fixed("b")]),
            json!([fixed("a"), server(json!({}))]),
        ] {
            notifier(settings.clone()).unwrap_or_else(|e| panic!("{settings}: {e}"));
        }
    }

    /// Both forms of the manifest refuse the same settings, with the same reason.
    fn settings_error(settings: Value) -> String {
        // Without the position in the file, which differs.
        let reason = |error: String| error.split(" at line").next().unwrap().to_string();
        let author = reason(author_error(&author_with(settings.clone())));
        let manifest = notifier(ntfy()).unwrap();
        let published = published_error(&with(&manifest, "settings", Some(settings)));
        assert_eq!(author, reason(published));
        author
    }

    #[test]
    fn a_default_server_has_to_be_public_and_secure() {
        for default in [
            "http://ntfy.sh",
            "https://ntfy.sh:8443",
            "https://*.example.com",
            "https://localhost",
            "https://nas.local",
            "https://intranet",
            "https://example.com.",
            "https://10.0.0.1",
            "https://0x0a.1",
            "https://[::1]",
            "https://me:secret@example.com",
            "https://example.com?a=b",
            "https://example.com/#a",
            "https:/\\example.com",
            "ntfy.sh",
            "ftp://ntfy.sh",
            "",
        ] {
            let error = settings_error(json!([server(json!({"default": default}))]));
            assert!(
                error.contains("'server'") && error.contains(&format!("'{default}'")),
                "{error}"
            );
        }
    }

    #[test]
    fn invalid_settings_are_refused_by_name() {
        let text = |key: &str| json!({"key": key, "label": "A", "type": "text"});
        for (settings, expected) in [
            (
                json!([server(json!({"editable": false}))]),
                "'server' can't be changed by users, so it needs a default",
            ),
            (
                json!([server(json!({})), server(json!({"key": "other"}))]),
                "only one server can be editable, but 'server' and 'other' are",
            ),
            (
                json!([{"key": "a", "label": "A", "type": "text", "editable": false}]),
                "'a' has 'editable'",
            ),
            (
                json!([{"key": "a", "label": "A", "type": "secret", "editable": true}]),
                "'a' has 'editable'",
            ),
            (json!([{"key": "a", "type": "text"}]), "'a' needs a label"),
            (
                json!([server(json!({"label": " "}))]),
                "'server' needs a label",
            ),
            (json!([text("a"), text("a")]), "'a' is there twice"),
            (
                json!([{"key": "a", "label": "A", "type": "secret", "default": "x"}]),
                "'a' is a secret, so it can't have a default",
            ),
            (
                Value::Array((0..21).map(|i| text(&i.to_string())).collect()),
                "21 settings, but at most 20",
            ),
            (
                json!([{"key": "a", "label": "A", "type": "number"}]),
                "`number`",
            ),
            (
                json!([{"key": "a", "label": "A", "type": "text", "secret": true}]),
                "`secret`",
            ),
            (
                json!([{"key": " ", "label": "A", "type": "text"}]),
                "blank key",
            ),
            (json!([{"label": "A", "type": "text"}]), "`key`"),
        ] {
            let error = settings_error(settings);
            assert!(error.contains(expected), "{expected}: {error}");
        }
        let twenty = (1..20).map(|i| text(&i.to_string()));
        notifier(twenty.chain([server(json!({}))]).collect()).unwrap();
    }

    #[test]
    fn settings_have_to_fit_the_kind() {
        for kind in [PluginKind::Notifications, PluginKind::Prices] {
            for settings in [
                json!([]),
                json!([{"key": "a", "label": "A", "type": "text"}]),
            ] {
                let error = with_network(kind, settings).unwrap_err().to_string();
                assert!(
                    error.contains(kind.does()) && error.contains("couldn't connect to anything"),
                    "{error}"
                );
            }
        }

        let error = published_error(&with(&published(), "settings", Some(ntfy())));
        assert!(
            error.contains("'settings'") && error.contains("imports transactions"),
            "{error}"
        );
    }

    #[test]
    fn a_price_plugin_can_have_a_fixed_server_and_a_key() {
        let manifest = with_network(
            PluginKind::Prices,
            json!([
                {"key": "server", "type": "server", "default": "https://api.example.com",
                 "editable": false},
                {"key": "key", "label": "API key", "type": "secret", "required": true},
            ]),
        )
        .unwrap();
        assert!(manifest.to_json().contains("\"kind\": \"prices\""));
        let asked_for = crate::permissions(&manifest).settings;
        assert_eq!(asked_for.len(), 1);
        assert!(asked_for[0].secret && asked_for[0].label == "API key");
    }

    #[test]
    fn publishing_keeps_the_authors_details_and_adds_the_builds() {
        let author = AuthorManifest::parse(AUTHOR).unwrap();
        let published = author.publish(PluginKind::Trades, &hash());
        assert_eq!(published.author_details(), author);
        assert_eq!(published.schema, 1);
        assert_eq!(published.api, API_VERSION);
        assert_eq!(published.kind, PluginKind::Trades);
        assert_eq!(published.sha256, hash());
    }

    #[test]
    fn an_api_this_host_runs_is_accepted_and_another_refused() {
        let mut manifest = published();
        assert!(manifest.runs_on("0.1"));
        assert!(manifest.check_api("0.1").is_ok());

        manifest.api = "0.2".to_string();
        assert!(!manifest.runs_on("0.1"));
        let error = manifest.check_api("0.1").unwrap_err().to_string();
        assert!(
            error.contains("api 0.2") && error.contains("api 0.1"),
            "{error}"
        );
        assert!(error.contains("upgrade hedjr"), "{error}");
    }

    #[test]
    fn the_authors_file_has_no_other_fields() {
        let author = AuthorManifest::parse(AUTHOR).unwrap();
        for field in ["sha256", "licence", "homepage"] {
            let error = author_error(&with(&author, field, Some("x".into())));
            assert!(error.contains(&format!("'{field}'")), "{error}");
        }
        // A published manifest committed by mistake.
        assert!(author_error(&published().to_json()).contains("unknown field"));
    }

    #[test]
    fn every_field_is_required_and_not_blank() {
        let author = AuthorManifest::parse(AUTHOR).unwrap();
        for field in AUTHOR_FIELDS {
            let expected = format!("'{field}'");
            let error = author_error(&with(&author, field, None));
            assert!(
                error.contains(&expected) && error.contains("missing"),
                "{error}"
            );
            let error = published_error(&with(&published(), field, None));
            assert!(
                error.contains(&expected) && error.contains("missing"),
                "{error}"
            );

            // A blank id is refused as an invalid id.
            if field != "id" {
                let error = author_error(&with(&author, field, Some("  ".into())));
                assert!(
                    error.contains(&expected) && error.contains("blank"),
                    "{error}"
                );
                let error = published_error(&with(&published(), field, Some("".into())));
                assert!(
                    error.contains(&expected) && error.contains("blank"),
                    "{error}"
                );
            }
        }
        for field in ["api", "kind", "sha256"] {
            let error = published_error(&with(&published(), field, None));
            assert!(error.contains(&format!("'{field}'")), "{error}");
        }
    }

    #[test]
    fn only_schema_1_is_read() {
        let error = published_error(&with(&published(), "schema", Some(2.into())));
        assert!(
            error.contains("schema 2") && error.contains("schema 1"),
            "{error}"
        );
        published_error(&with(&published(), "schema", Some("1".into())));
    }

    #[test]
    fn the_authors_file_is_not_a_published_manifest() {
        let error = published_error(AUTHOR);
        assert!(
            error.contains("isn't a complete published manifest"),
            "{error}"
        );
        assert!(error.contains("hedjr-plugin package"), "{error}");
    }

    #[test]
    fn the_old_format_is_refused() {
        published_error(
            r#"{"id": "my-bank", "version": "1.0.0", "api": "0.1", "versions": {"1.0.0": "0.1"}}"#,
        );
    }

    #[test]
    fn malformed_values_are_refused() {
        for (field, value) in [
            ("id", "My Bank"),
            ("id", "install"),
            ("version", "v1.0.0"),
            ("version", "1.0"),
            ("version", "01.0.0"),
            ("version", "1.0.0-"),
            ("version", "1.0.0/../2.0.0"),
            ("api", "0"),
            ("api", "0.1.0"),
            ("api", "new"),
            ("kind", "loans"),
            ("sha256", "abc"),
        ] {
            published_error(&with(&published(), field, Some(value.into())));
        }
        let upper = hash().to_uppercase();
        published_error(&with(&published(), "sha256", Some(upper.into())));
        published_error(&with(&published(), "name", Some(1.into())));
        published_error("[]");
        published_error("<!DOCTYPE html>");
    }

    #[test]
    fn a_published_manifest_may_have_fields_added_later() {
        let text = with(&published(), "added_later", Some(true.into()));
        assert_eq!(PluginManifest::parse(&text).unwrap(), published());
    }

    #[test]
    fn pre_1_0_apis_are_only_compatible_within_a_minor_version() {
        assert!(api_compatible("0.1", "0.1"));
        assert!(!api_compatible("0.2", "0.1"));
        assert!(!api_compatible("0.1", "0.2"));
        assert!(api_compatible("1.0", "1.2"));
        assert!(!api_compatible("1.3", "1.2"));
        assert!(!api_compatible("2.0", "1.2"));
        assert!(!api_compatible("nonsense", "0.1"));
    }

    #[test]
    fn orders_versions_numerically_with_pre_releases_first() {
        assert_eq!(compare_versions("0.10.0", "0.9.0"), Ordering::Greater);
        assert_eq!(compare_versions("1.0.0-beta", "1.0.0"), Ordering::Less);
        assert_eq!(
            compare_versions("1.0.0-beta.10", "1.0.0-beta.2"),
            Ordering::Greater
        );
        assert_eq!(compare_versions("1.2.0", "1.2.0"), Ordering::Equal);
    }
}
