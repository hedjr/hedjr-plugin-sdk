//! The community plugin index and plugin releases.
//!
//! Nothing here needs an API token: the index is plain JSON files, a plugin's
//! manifest is read from its repository's default branch, and releases are
//! downloaded from their public release URLs.

use {
    crate::{HostError, HostResult, MAX_PLUGIN_BYTES},
    serde::{de::DeserializeOwned, Deserialize, Serialize},
    std::{
        cmp::Ordering,
        collections::{BTreeMap, HashMap},
        sync::Mutex,
        time::{Duration, Instant},
    },
};

const INDEX_TTL: Duration = Duration::from_secs(60 * 60);
const STATS_TTL: Duration = Duration::from_secs(6 * 60 * 60);
const MANIFEST_TTL: Duration = Duration::from_secs(60 * 60);

/// The one index format version this build understands.
const INDEX_SCHEMA: u32 = 1;

/// Where plugins come from. There are no defaults: the caller decides which
/// servers to use.
#[derive(Debug, Clone)]
pub struct IndexConfig {
    /// Base URL of the index files; `None` turns the community index off.
    pub index_url: Option<String>,
    /// The server plugin repositories are on. A manifest is read from
    /// `api/v1/repos/<owner>/<repo>/raw/hedjr-plugin.json` and a release from
    /// `<owner>/<repo>/releases/download/<version>/plugin.wasm`.
    pub forge_url: String,
    /// Sent with every request, such as `hedjr/1.2.3`.
    pub user_agent: String,
}

/// `index/community.json`
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct CommunityIndex {
    pub schema: u32,
    #[serde(default)]
    pub plugins: Vec<CommunityEntry>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct CommunityEntry {
    pub id: String,
    pub name: String,
    pub author: String,
    pub description: String,
    /// `owner/repo`.
    pub repo: String,
}

/// `index/removed.json`
#[derive(Debug, Deserialize)]
struct RemovedList {
    schema: u32,
    #[serde(default)]
    removed: Vec<RemovedEntry>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct RemovedEntry {
    pub id: String,
    pub reason: String,
}

/// `index/stats.json`
#[derive(Debug, Deserialize)]
struct Stats {
    schema: u32,
    #[serde(default)]
    downloads: HashMap<String, u64>,
}

/// `hedjr-plugin.json` at the root of a plugin repository.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct PluginManifest {
    pub id: String,
    /// The latest version.
    pub version: String,
    /// The plugin api the latest version implements.
    pub api: String,
    /// Every published version and the api it implements, so an older hedjr
    /// can still find the newest release that works with it.
    #[serde(default)]
    pub versions: BTreeMap<String, String>,
}

impl PluginManifest {
    /// Every release the manifest names, with its api.
    pub fn releases(&self) -> BTreeMap<String, String> {
        let mut releases = self.versions.clone();
        releases.insert(self.version.clone(), self.api.clone());
        releases
    }

    /// The newest release implementing an api `host_api` can run.
    pub fn newest_compatible(&self, host_api: &str) -> Option<String> {
        self.releases()
            .into_iter()
            .filter(|(_, api)| api_compatible(api, host_api))
            .map(|(version, _)| version)
            .max_by(|a, b| compare_versions(a, b))
    }
}

/// The manifest for a plugin built as `version` implementing `api`, updated
/// from the manifest already published at the repository, if any.
///
/// Every version the existing manifest lists is kept and `version` is added,
/// becoming the latest. A version downgrade and an api change for a version
/// that was already published are refused: servers have those releases
/// downloaded, so they must not be rewritten.
pub fn updated_manifest(
    existing: Option<&PluginManifest>,
    id: &str,
    version: &str,
    api: &str,
) -> HostResult<PluginManifest> {
    if let Some(existing) = existing {
        if existing.id != id {
            return Err(HostError::InvalidInput(format!(
                "hedjr-plugin.json is for plugin '{}', but this build is '{}'",
                existing.id, id
            )));
        }
        if compare_versions(version, &existing.version) == Ordering::Less {
            return Err(HostError::InvalidInput(format!(
                "refusing to downgrade from {} to {version}; publish a newer version instead",
                existing.version
            )));
        }
        if let Some(published_api) = existing.releases().get(version) {
            if published_api != api {
                return Err(HostError::InvalidInput(format!(
                    "version {version} was published with plugin api {published_api}; \
                     an existing version's api cannot change"
                )));
            }
        }
    }

    let mut versions = existing.map_or_else(BTreeMap::new, PluginManifest::releases);
    versions.insert(version.to_string(), api.to_string());
    Ok(PluginManifest {
        id: id.to_string(),
        version: version.to_string(),
        api: api.to_string(),
        versions,
    })
}

/// Whether a plugin built against `plugin_api` runs on a host implementing
/// `host_api`. Before 1.0 every minor version may break compatibility;
/// afterwards a host runs plugins from its major version up to its minor.
pub fn api_compatible(plugin_api: &str, host_api: &str) -> bool {
    let parse = |v: &str| -> Option<(u64, u64)> {
        let mut parts = v.trim().split('.');
        Some((parts.next()?.parse().ok()?, parts.next()?.parse().ok()?))
    };
    match (parse(plugin_api), parse(host_api)) {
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
        let v = v.trim().trim_start_matches('v');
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
        (Some((a_numbers, a_pre)), Some((b_numbers, b_pre))) => {
            a_numbers.cmp(&b_numbers).then_with(|| match (a_pre, b_pre) {
                (None, None) => Ordering::Equal,
                (None, Some(_)) => Ordering::Greater,
                (Some(_), None) => Ordering::Less,
                (Some(a), Some(b)) => a.cmp(b),
            })
        }
        _ => a.cmp(b),
    }
}

/// Accepts `owner/repo` or a URL for one on the server at `forge_url`,
/// returning `owner/repo`.
pub fn normalise_repo(input: &str, forge_url: &str) -> HostResult<String> {
    let trimmed = input.trim().trim_end_matches('/');
    let forge = forge_url.trim_end_matches('/');
    let host = forge.split_once("://").map_or(forge, |(_, host)| host);
    let path = ["https://", "http://", ""]
        .iter()
        .find_map(|scheme| trimmed.strip_prefix(&format!("{scheme}{host}/")))
        .unwrap_or(trimmed);
    let path = path.strip_suffix(".git").unwrap_or(path);

    let valid_part = |part: &str| {
        !part.is_empty()
            && part != "."
            && part != ".."
            && part
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    };
    match path.split('/').collect::<Vec<_>>().as_slice() {
        [owner, repo] if valid_part(owner) && valid_part(repo) => Ok(format!("{owner}/{repo}")),
        _ => Err(HostError::InvalidInput(format!(
            "'{input}' is not a repository on {host}; use owner/repo"
        ))),
    }
}

fn valid_version(version: &str) -> bool {
    !version.is_empty()
        && version
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '+'))
}

/// Plugins are only ever downloaded over HTTPS. Plain HTTP is accepted for
/// loopback addresses so tests and local mirrors work.
fn check_secure(url: &str) -> HostResult<()> {
    let loopback = ["http://localhost", "http://127.0.0.1", "http://[::1]"];
    if url.starts_with("https://")
        || loopback.iter().any(|prefix| {
            url.strip_prefix(prefix)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with([':', '/']))
        })
    {
        Ok(())
    } else {
        Err(HostError::InvalidInput(format!(
            "refusing to download plugins over an insecure connection: {url}"
        )))
    }
}

pub struct IndexClient {
    config: IndexConfig,
    http: reqwest::Client,
    cache: Mutex<HashMap<String, (Instant, String)>>,
}

impl IndexClient {
    pub fn new(config: impl Into<IndexConfig>) -> Self {
        let config = config.into();
        let http = reqwest::Client::builder()
            .user_agent(&config.user_agent)
            .timeout(Duration::from_secs(60))
            .build()
            .unwrap_or_default();
        IndexClient {
            config,
            http,
            cache: Mutex::new(HashMap::new()),
        }
    }

    pub fn is_enabled(&self) -> bool {
        self.config.index_url.is_some()
    }

    /// Accepts `owner/repo` or a URL for one on the configured server,
    /// returning `owner/repo`.
    pub fn normalise_repo(&self, input: &str) -> HostResult<String> {
        normalise_repo(input, &self.config.forge_url)
    }

    /// The web page of an `owner/repo` on the configured server.
    pub fn repo_url(&self, repo: &str) -> String {
        format!("{}/{}", self.config.forge_url.trim_end_matches('/'), repo)
    }

    pub async fn community(&self) -> HostResult<CommunityIndex> {
        let index: CommunityIndex = self.index_file("community.json", INDEX_TTL).await?;
        check_schema(index.schema, "community.json")?;
        Ok(index)
    }

    pub async fn removed(&self) -> HostResult<Vec<RemovedEntry>> {
        let list: RemovedList = self.index_file("removed.json", INDEX_TTL).await?;
        check_schema(list.schema, "removed.json")?;
        Ok(list.removed)
    }

    pub async fn downloads(&self) -> HostResult<HashMap<String, u64>> {
        let stats: Stats = self.index_file("stats.json", STATS_TTL).await?;
        check_schema(stats.schema, "stats.json")?;
        Ok(stats.downloads)
    }

    pub async fn manifest(&self, repo: &str) -> HostResult<PluginManifest> {
        let repo = self.normalise_repo(repo)?;
        // Without a ref, Forgejo serves the file from the default branch.
        let url = format!(
            "{}/api/v1/repos/{}/raw/hedjr-plugin.json",
            self.config.forge_url.trim_end_matches('/'),
            repo
        );
        check_secure(&url)?;
        // With the URL known to be acceptable, the only InvalidInput left is a 404.
        let text = self.get_text(&url, MANIFEST_TTL).await.map_err(|e| match e {
            HostError::InvalidInput(_) => HostError::InvalidInput(format!(
                "{repo} has no hedjr-plugin.json on its default branch"
            )),
            other => other,
        })?;
        serde_json::from_str(&text).map_err(|e| {
            HostError::InvalidInput(format!("{repo} has an invalid hedjr-plugin.json: {e}"))
        })
    }

    /// Downloads a release's `plugin.wasm`, refusing anything larger than
    /// [`MAX_PLUGIN_BYTES`].
    pub async fn download_release(&self, repo: &str, version: &str) -> HostResult<Vec<u8>> {
        let repo = self.normalise_repo(repo)?;
        if !valid_version(version) {
            return Err(HostError::InvalidInput(format!(
                "'{version}' is not a valid version"
            )));
        }
        let url = format!(
            "{}/{}/releases/download/{}/plugin.wasm",
            self.config.forge_url.trim_end_matches('/'),
            repo,
            version
        );
        check_secure(&url)?;

        let mut response = self
            .http
            .get(&url)
            .send()
            .await
            .map_err(|e| HostError::ExternalApiError(format!("could not download {url}: {e}")))?;
        if response.status() == reqwest::StatusCode::NOT_FOUND {
            return Err(HostError::InvalidInput(format!(
                "{repo} has no plugin.wasm in its {version} release"
            )));
        }
        if !response.status().is_success() {
            return Err(HostError::ExternalApiError(format!(
                "could not download {url}: {}",
                response.status()
            )));
        }
        let too_large = || {
            HostError::InvalidInput(format!(
                "{repo} {version} is larger than the {} MB plugin limit",
                MAX_PLUGIN_BYTES / (1024 * 1024)
            ))
        };
        if response
            .content_length()
            .is_some_and(|len| len > MAX_PLUGIN_BYTES as u64)
        {
            return Err(too_large());
        }

        let mut bytes = Vec::new();
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|e| HostError::ExternalApiError(format!("could not download {url}: {e}")))?
        {
            if bytes.len() + chunk.len() > MAX_PLUGIN_BYTES {
                return Err(too_large());
            }
            bytes.extend_from_slice(&chunk);
        }
        Ok(bytes)
    }

    async fn index_file<T: DeserializeOwned>(&self, file: &str, ttl: Duration) -> HostResult<T> {
        let base = self.config.index_url.as_deref().ok_or_else(|| {
            HostError::InvalidInput("the community plugin index is turned off".to_string())
        })?;
        let url = format!("{}/{}", base.trim_end_matches('/'), file);
        let text = self.get_text(&url, ttl).await?;
        serde_json::from_str(&text).map_err(|e| {
            HostError::ExternalApiError(format!("the plugin index's {file} is invalid: {e}"))
        })
    }

    async fn get_text(&self, url: &str, ttl: Duration) -> HostResult<String> {
        if let Some((fetched_at, text)) = self.cache.lock().unwrap().get(url) {
            if fetched_at.elapsed() < ttl {
                return Ok(text.clone());
            }
        }
        check_secure(url)?;

        let response = self
            .http
            .get(url)
            .send()
            .await
            .map_err(|e| HostError::ExternalApiError(format!("could not fetch {url}: {e}")))?;
        if response.status() == reqwest::StatusCode::NOT_FOUND {
            return Err(HostError::InvalidInput(format!("not found: {url}")));
        }
        if !response.status().is_success() {
            return Err(HostError::ExternalApiError(format!(
                "could not fetch {url}: {}",
                response.status()
            )));
        }
        let text = response
            .text()
            .await
            .map_err(|e| HostError::ExternalApiError(format!("could not fetch {url}: {e}")))?;

        self.cache
            .lock()
            .unwrap()
            .insert(url.to_string(), (Instant::now(), text.clone()));
        Ok(text)
    }
}

fn check_schema(schema: u32, file: &str) -> HostResult<()> {
    if schema == INDEX_SCHEMA {
        Ok(())
    } else {
        Err(HostError::ExternalApiError(format!(
            "the plugin index's {file} uses schema {schema}, but this version of hedjr reads schema {INDEX_SCHEMA}; update hedjr"
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        assert_eq!(compare_versions("v1.2.0", "1.2.0"), Ordering::Equal);
    }

    #[test]
    fn picks_the_newest_release_the_host_can_run() {
        let manifest = PluginManifest {
            id: "x".to_string(),
            version: "2.0.0".to_string(),
            api: "0.2".to_string(),
            versions: BTreeMap::from([
                ("1.0.0".to_string(), "0.1".to_string()),
                ("1.10.0".to_string(), "0.1".to_string()),
                ("1.9.0".to_string(), "0.1".to_string()),
            ]),
        };
        assert_eq!(manifest.newest_compatible("0.1").as_deref(), Some("1.10.0"));
        assert_eq!(manifest.newest_compatible("0.2").as_deref(), Some("2.0.0"));
        assert_eq!(manifest.newest_compatible("0.3"), None);
    }

    fn manifest(id: &str, version: &str, api: &str, versions: &[(&str, &str)]) -> PluginManifest {
        PluginManifest {
            id: id.to_string(),
            version: version.to_string(),
            api: api.to_string(),
            versions: versions
                .iter()
                .map(|(v, a)| (v.to_string(), a.to_string()))
                .collect(),
        }
    }

    #[test]
    fn a_manifest_starts_from_the_built_plugin() {
        let manifest = updated_manifest(None, "my-bank", "1.0.0", "0.1").unwrap();
        assert_eq!(manifest.id, "my-bank");
        assert_eq!(manifest.version, "1.0.0");
        assert_eq!(manifest.api, "0.1");
        assert_eq!(
            manifest.versions,
            BTreeMap::from([("1.0.0".to_string(), "0.1".to_string())])
        );
    }

    #[test]
    fn updating_a_manifest_keeps_every_published_version() {
        let existing = manifest("my-bank", "1.1.0", "0.1", &[("1.0.0", "0.1"), ("1.1.0", "0.1")]);
        let updated = updated_manifest(Some(&existing), "my-bank", "1.2.0", "0.1").unwrap();
        assert_eq!(updated.version, "1.2.0");
        assert_eq!(updated.versions.len(), 3);
        for (version, api) in [("1.0.0", "0.1"), ("1.1.0", "0.1"), ("1.2.0", "0.1")] {
            assert_eq!(updated.versions.get(version).map(String::as_str), Some(api));
        }
    }

    #[test]
    fn a_manifest_refuses_a_version_downgrade() {
        let existing = manifest("my-bank", "1.1.0", "0.1", &[("1.0.0", "0.1"), ("1.1.0", "0.1")]);
        let error = updated_manifest(Some(&existing), "my-bank", "1.0.0", "0.1").unwrap_err();
        assert!(matches!(error, HostError::InvalidInput(_)), "{error}");
        // Publishing the same version again is not a downgrade.
        assert!(updated_manifest(Some(&existing), "my-bank", "1.1.0", "0.1").is_ok());
    }

    #[test]
    fn a_manifest_refuses_to_change_a_published_versions_api() {
        let existing = manifest("my-bank", "1.1.0", "0.1", &[("1.0.0", "0.1"), ("1.1.0", "0.1")]);
        for version in ["1.0.0", "1.1.0"] {
            let error = updated_manifest(Some(&existing), "my-bank", version, "0.2").unwrap_err();
            assert!(matches!(error, HostError::InvalidInput(_)), "{version}: {error}");
        }
        // A new version may implement a new api.
        assert!(updated_manifest(Some(&existing), "my-bank", "2.0.0", "0.2").is_ok());
    }

    #[test]
    fn a_manifest_refuses_a_different_plugin_id() {
        let existing = manifest("my-bank", "1.1.0", "0.1", &[("1.1.0", "0.1")]);
        let error = updated_manifest(Some(&existing), "other-bank", "1.2.0", "0.1").unwrap_err();
        assert!(matches!(error, HostError::InvalidInput(_)), "{error}");
    }

    #[test]
    fn normalises_repository_references() {
        let forge = "https://git.example.com/";
        for input in [
            "someone/bank-plugin",
            "https://git.example.com/someone/bank-plugin",
            "https://git.example.com/someone/bank-plugin.git",
            "git.example.com/someone/bank-plugin/",
        ] {
            assert_eq!(
                normalise_repo(input, forge).unwrap(),
                "someone/bank-plugin",
                "{input}"
            );
        }
        for input in [
            "someone",
            "someone/bank/extra",
            "../etc",
            "someone/..",
            "someone/bank plugin",
            // A repository on another forge must not silently resolve to
            // the same owner/repo on this one.
            "https://github.com/someone/bank-plugin",
        ] {
            assert!(normalise_repo(input, forge).is_err(), "{input}");
        }
    }

    #[test]
    fn only_https_or_loopback_urls_are_fetched() {
        assert!(check_secure("https://github.com/x").is_ok());
        assert!(check_secure("http://127.0.0.1:8080/x").is_ok());
        assert!(check_secure("http://localhost/x").is_ok());
        assert!(check_secure("http://localhost.evil.com/x").is_err());
        assert!(check_secure("http://github.com/x").is_err());
        assert!(check_secure("file:///etc/passwd").is_err());
    }
}
