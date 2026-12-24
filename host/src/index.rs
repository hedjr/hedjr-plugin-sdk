//! Reads the community plugin index and plugins' releases.
//!
//! Nothing here needs an account or an API token: the index is plain JSON
//! files, and a plugin's manifest and code are downloaded from the public
//! addresses of its releases.

pub use crate::manifest::{api_compatible, compare_versions};

use {
    crate::{
        runtime::sha256_hex,
        url::{check_secure, is_loopback, Platform, SELF_HOSTED},
        HostError, HostResult, PluginManifest, PluginUrl, MANIFEST_FILE, MAX_PLUGIN_BYTES,
        PLUGIN_FILE,
    },
    log::warn,
    reqwest::{header::CONTENT_TYPE, redirect, Response, StatusCode, Url},
    serde::{Deserialize, Serialize},
    std::{
        collections::HashMap,
        error::Error,
        sync::Mutex,
        time::{Duration, Instant},
    },
};

const INDEX_TTL: Duration = Duration::from_secs(60 * 60);
const MANIFEST_TTL: Duration = Duration::from_secs(60 * 60);

/// How long a failure is remembered, so a host that is down doesn't slow
/// every page that lists its plugins.
const FAILURE_TTL: Duration = Duration::from_secs(5 * 60);

/// For finding and reading one manifest, however many addresses that takes,
/// or for one index file.
const MANIFEST_TIMEOUT: Duration = Duration::from_secs(10);

const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(60);

/// The largest manifest or index file that is read.
const MAX_TEXT_BYTES: usize = 1024 * 1024;

const MAX_REDIRECTS: usize = 10;

/// The one index format version this build understands.
const INDEX_SCHEMA: u32 = 1;

#[derive(Debug, Clone)]
pub struct IndexConfig {
    /// Base URL of the index files; `None` turns the community index off.
    pub index_url: Option<String>,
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

/// A listed plugin. Everything else about it is in its manifest.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
pub struct CommunityEntry {
    pub id: String,
    /// Kept as text, so one entry that isn't a valid URL doesn't make the
    /// whole index unreadable.
    pub url: String,
}

/// `index/removed.json`
#[derive(Debug, Clone, Deserialize)]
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

/// The latest release of a plugin, as described by the manifest in it.
#[derive(Debug, Clone)]
pub struct PublishedPlugin {
    pub url: PluginUrl,
    pub manifest: PluginManifest,
    /// The manifest exactly as downloaded.
    pub manifest_text: String,
    /// Of `manifest_text`. It covers the plugin file too, whose own hash is
    /// in the manifest.
    pub manifest_sha256: String,
    /// The platform the manifest was found with.
    platform: Platform,
}

/// Something read before, and when to read it again.
struct Cached<T> {
    expires: Instant,
    value: T,
}

impl<T: Clone> Cached<T> {
    fn new(value: T, ttl: Duration) -> Self {
        Cached {
            expires: Instant::now() + ttl,
            value,
        }
    }

    fn fresh(&self) -> Option<T> {
        (Instant::now() < self.expires).then(|| self.value.clone())
    }
}

/// `HostError` can't be cloned, so a remembered failure keeps its text.
type CachedManifest = Result<PublishedPlugin, (FailureKind, String)>;

#[derive(Debug, Clone, Copy)]
enum FailureKind {
    InvalidInput,
    External,
}

pub struct IndexClient {
    config: IndexConfig,
    http: reqwest::Client,
    community: Mutex<Option<Cached<CommunityIndex>>>,
    removed: Mutex<Option<Cached<RemovedList>>>,
    manifests: Mutex<HashMap<PluginUrl, Cached<CachedManifest>>>,
}

/// A file as a server answered it, telling "there isn't one" apart from
/// "something went wrong", which is an error.
enum Answer {
    Text(String),
    Missing,
}

impl IndexClient {
    pub fn new(config: impl Into<IndexConfig>) -> Self {
        let config = config.into();
        let http = reqwest::Client::builder()
            .user_agent(&config.user_agent)
            .redirect(redirect::Policy::custom(follow_secure_redirects))
            .build()
            // The default client would follow insecure redirects.
            .expect("the HTTP client could not be created");
        IndexClient {
            config,
            http,
            community: Mutex::default(),
            removed: Mutex::default(),
            manifests: Mutex::default(),
        }
    }

    pub fn is_enabled(&self) -> bool {
        self.config.index_url.is_some()
    }

    /// The community index, or the last copy that could be read.
    pub async fn community(&self) -> HostResult<CommunityIndex> {
        self.index_file(
            "community.json",
            &self.community,
            |index: &CommunityIndex| index.schema,
        )
        .await
    }

    pub async fn removed(&self) -> HostResult<Vec<RemovedEntry>> {
        self.index_file("removed.json", &self.removed, |list: &RemovedList| {
            list.schema
        })
        .await
        .map(|list| list.removed)
    }

    /// The latest release of the plugin at `url`. The answer is remembered for
    /// an hour, and a failure for five minutes.
    pub async fn latest(&self, url: &PluginUrl) -> HostResult<PublishedPlugin> {
        let cached = self
            .manifests
            .lock()
            .unwrap()
            .get(url)
            .and_then(Cached::fresh);
        match cached {
            Some(Ok(published)) => Ok(published),
            Some(Err((FailureKind::InvalidInput, message))) => {
                Err(HostError::InvalidInput(message))
            }
            Some(Err((FailureKind::External, message))) => {
                Err(HostError::ExternalApiError(message))
            }
            None => self.latest_now(url).await,
        }
    }

    /// As [`Self::latest`], but always asks the plugin's host.
    pub async fn latest_now(&self, url: &PluginUrl) -> HostResult<PublishedPlugin> {
        let result = self.find_latest(url).await;
        let cached = match &result {
            Ok(published) => Cached::new(Ok(published.clone()), MANIFEST_TTL),
            Err(HostError::InvalidInput(message)) => Cached::new(
                Err((FailureKind::InvalidInput, message.clone())),
                FAILURE_TTL,
            ),
            Err(HostError::ExternalApiError(message)) => {
                Cached::new(Err((FailureKind::External, message.clone())), FAILURE_TTL)
            }
            Err(other) => Cached::new(Err((FailureKind::External, other.to_string())), FAILURE_TTL),
        };
        self.manifests.lock().unwrap().insert(url.clone(), cached);
        result
    }

    async fn find_latest(&self, url: &PluginUrl) -> HostResult<PublishedPlugin> {
        let known = Platform::of_known_host(url);
        let platforms = match &known {
            Some(platform) => std::slice::from_ref(platform),
            None => &SELF_HOSTED[..],
        };

        let deadline = Instant::now() + MANIFEST_TIMEOUT;
        let mut tried = Vec::new();
        for platform in platforms {
            let address = platform.latest_file(url, MANIFEST_FILE);
            // Forgejo and Gitea have the same layout.
            if tried.contains(&address) {
                continue;
            }
            let answer = self.get_text(&address, deadline).await?;
            tried.push(address);
            let Answer::Text(text) = answer else {
                continue;
            };
            let manifest = PluginManifest::parse(&text).map_err(|e| match e {
                HostError::InvalidInput(reason) => {
                    HostError::InvalidInput(format!("the latest release of {url} has an {reason}"))
                }
                other => other,
            })?;
            return Ok(PublishedPlugin {
                url: url.clone(),
                manifest,
                manifest_sha256: sha256_hex(text.as_bytes()),
                manifest_text: text,
                platform: *platform,
            });
        }
        Err(HostError::InvalidInput(format!(
            "the latest release of {url} has no {MANIFEST_FILE}, or it isn't public"
        )))
    }

    /// Downloads the `plugin.wasm` a manifest describes, from that version's
    /// own release: "latest" may have moved on since the manifest was read.
    /// Anything larger than [`MAX_PLUGIN_BYTES`] is refused. The file still has
    /// to be checked, which [`crate::PluginRuntime::load`] does.
    pub async fn download(&self, published: &PublishedPlugin) -> HostResult<Vec<u8>> {
        let PublishedPlugin { url, manifest, .. } = published;
        let version = &manifest.version;
        let address = published.platform.version_file(url, version, PLUGIN_FILE)?;
        let response = self
            .get(&address, Instant::now() + DOWNLOAD_TIMEOUT)
            .await?;
        let status = response.status();
        if is_missing(status) || (status.is_success() && is_html(&response)) {
            return Err(HostError::InvalidInput(format!(
                "the {version} release of {url} has no {PLUGIN_FILE}, or it isn't public"
            )));
        }
        check_status(&address, status)?;
        read_limited(response, &address, MAX_PLUGIN_BYTES)
            .await?
            .ok_or_else(|| {
                HostError::InvalidInput(format!(
                    "{PLUGIN_FILE} in the {version} release of {url} is larger than the {} MB plugin limit",
                    MAX_PLUGIN_BYTES / (1024 * 1024)
                ))
            })
    }

    /// Reads an index file, or gives the last copy when that fails.
    async fn index_file<T>(
        &self,
        file: &str,
        cache: &Mutex<Option<Cached<T>>>,
        schema: impl Fn(&T) -> u32,
    ) -> HostResult<T>
    where
        T: Clone + serde::de::DeserializeOwned,
    {
        let base = self.config.index_url.as_deref().ok_or_else(|| {
            HostError::InvalidInput("the community plugin index is turned off".to_string())
        })?;
        if let Some(value) = cache.lock().unwrap().as_ref().and_then(Cached::fresh) {
            return Ok(value);
        }

        let address = format!("{}/{}", base.trim_end_matches('/'), file);
        let result = self
            .get_text(&address, Instant::now() + MANIFEST_TIMEOUT)
            .await
            .and_then(|answer| match answer {
                Answer::Text(text) => parse_index_file(file, &text, schema),
                Answer::Missing => Err(HostError::ExternalApiError(format!(
                    "the plugin index has no {file} at {address}"
                ))),
            });

        let mut cache = cache.lock().unwrap();
        match result {
            Ok(value) => {
                *cache = Some(Cached::new(value.clone(), INDEX_TTL));
                Ok(value)
            }
            Err(e) => match cache.as_mut() {
                Some(last) => {
                    warn!("Using the last copy of the plugin index's {file}: {e}");
                    last.expires = Instant::now() + FAILURE_TTL;
                    Ok(last.value.clone())
                }
                None => Err(e),
            },
        }
    }

    async fn get(&self, address: &str, deadline: Instant) -> HostResult<Response> {
        let url = Url::parse(address)
            .map_err(|e| HostError::InvalidInput(format!("'{address}' is not a valid URL: {e}")))?;
        check_secure(&url)?;
        self.http
            .get(url)
            .timeout(deadline.saturating_duration_since(Instant::now()))
            .send()
            .await
            .map_err(|e| request_failed(address, &e))
    }

    async fn get_text(&self, address: &str, deadline: Instant) -> HostResult<Answer> {
        let response = self.get(address, deadline).await?;
        let status = response.status();
        // Self-hosted GitLab sends an unknown address to its sign-in page,
        // with a success status.
        if is_missing(status) || (status.is_success() && is_html(&response)) {
            return Ok(Answer::Missing);
        }
        check_status(address, status)?;
        let bytes = read_limited(response, address, MAX_TEXT_BYTES)
            .await?
            .ok_or_else(|| {
                HostError::InvalidInput(format!(
                    "{address} is larger than the {} MB limit",
                    MAX_TEXT_BYTES / (1024 * 1024)
                ))
            })?;
        let text = String::from_utf8(bytes)
            .map_err(|_| HostError::InvalidInput(format!("{address} is not a text file")))?;
        if looks_like_html(&text) {
            return Ok(Answer::Missing);
        }
        Ok(Answer::Text(text))
    }
}

/// Applies the rule for addresses to every hop. A plain HTTP hop to this
/// computer is only for something that started on this computer.
fn follow_secure_redirects(attempt: redirect::Attempt) -> redirect::Action {
    if attempt.previous().len() > MAX_REDIRECTS {
        return attempt.error("too many redirects");
    }
    let from_loopback = attempt.previous().first().is_some_and(is_loopback);
    let next = attempt.url();
    if next.scheme() == "https" || (from_loopback && check_secure(next).is_ok()) {
        attempt.follow()
    } else {
        attempt.error("it redirects to an insecure address")
    }
}

/// The platform answered that there is no such file, or not for the public.
fn is_missing(status: StatusCode) -> bool {
    matches!(
        status,
        StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN | StatusCode::NOT_FOUND
    )
}

fn check_status(address: &str, status: StatusCode) -> HostResult<()> {
    if status.is_success() {
        Ok(())
    } else {
        Err(HostError::ExternalApiError(format!(
            "could not fetch {address}: {status}"
        )))
    }
}

fn is_html(response: &Response) -> bool {
    response
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.trim().to_ascii_lowercase().starts_with("text/html"))
}

fn looks_like_html(text: &str) -> bool {
    let start: String = text
        .trim_start_matches('\u{feff}')
        .trim_start()
        .chars()
        .take(14)
        .collect::<String>()
        .to_ascii_lowercase();
    start.starts_with("<!doctype html") || start.starts_with("<html")
}

/// The body, or `None` if it is larger than `limit`. Reading stops there.
async fn read_limited(
    mut response: Response,
    address: &str,
    limit: usize,
) -> HostResult<Option<Vec<u8>>> {
    if response
        .content_length()
        .is_some_and(|length| length > limit as u64)
    {
        return Ok(None);
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|e| request_failed(address, &e))?
    {
        if bytes.len() + chunk.len() > limit {
            return Ok(None);
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(Some(bytes))
}

/// reqwest's own message leaves out the cause, such as a refused redirect.
fn request_failed(address: &str, error: &reqwest::Error) -> HostError {
    if error.is_timeout() {
        return HostError::ExternalApiError(format!(
            "could not fetch {address}: the host didn't answer in time"
        ));
    }
    let mut cause: &dyn Error = error;
    while let Some(source) = cause.source() {
        cause = source;
    }
    HostError::ExternalApiError(format!("could not fetch {address}: {cause}"))
}

fn parse_index_file<T: serde::de::DeserializeOwned>(
    file: &str,
    text: &str,
    schema: impl Fn(&T) -> u32,
) -> HostResult<T> {
    let value: T = serde_json::from_str(text).map_err(|e| {
        HostError::ExternalApiError(format!("the plugin index's {file} is invalid: {e}"))
    })?;
    match schema(&value) {
        INDEX_SCHEMA => Ok(value),
        found => Err(HostError::ExternalApiError(format!(
            "the plugin index's {file} uses schema {found}, but this version of hedjr reads schema {INDEX_SCHEMA}; update hedjr"
        ))),
    }
}

#[cfg(test)]
mod tests {
    use {
        super::*,
        crate::test_server::{Reply, Server},
        std::sync::{Arc, Mutex},
    };

    #[tokio::test]
    async fn the_last_copy_of_the_index_is_used_while_it_cannot_be_read() {
        const INDEX: &str =
            r#"{"schema": 1, "plugins": [{"id": "my-bank", "url": "https://github.com/you/p"}]}"#;
        let reply = Arc::new(Mutex::new(Reply::ok(INDEX)));
        let served = Arc::clone(&reply);
        let server = Server::start(move |_| served.lock().unwrap().clone());
        let client = IndexClient::new(IndexConfig {
            index_url: Some(server.base.clone()),
            user_agent: "test".to_string(),
        });
        client.community().await.unwrap();

        for (i, broken) in [Reply::status(503), Reply::ok("{"), Reply::status(404)]
            .into_iter()
            .enumerate()
        {
            *reply.lock().unwrap() = broken;
            client.community.lock().unwrap().as_mut().unwrap().expires = Instant::now();
            let index = client.community().await.unwrap();
            assert_eq!(index.plugins[0].id, "my-bank");
            assert_eq!(server.requests().len(), i + 2, "it was asked for again");
        }

        *reply.lock().unwrap() = Reply::ok(r#"{"schema": 1, "plugins": []}"#);
        client.community.lock().unwrap().as_mut().unwrap().expires = Instant::now();
        assert!(client.community().await.unwrap().plugins.is_empty());
    }
}
