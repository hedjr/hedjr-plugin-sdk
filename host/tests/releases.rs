//! Finds and downloads releases from a server on this computer.

#[path = "../../tests/support/server.rs"]
mod server;

use {
    hedjr_plugin_host::{
        index::PublishedPlugin, HostError, HostResult, IndexClient, IndexConfig, PluginRuntime,
        PluginUrl, MAX_PLUGIN_BYTES,
    },
    server::{Reply, Server},
    std::{
        sync::{
            atomic::{AtomicUsize, Ordering},
            Arc, Mutex,
        },
        time::{Duration, Instant},
    },
};

const WASM: &[u8] = include_bytes!("fixtures/test-hostile/plugin.wasm");
const MANIFEST: &str = include_str!("fixtures/test-hostile/hedjr-plugin.json");

const FORGEJO_LATEST: &str = "/you/plugin/releases/download/latest/hedjr-plugin.json";
const FORGEJO_WASM: &str = "/you/plugin/releases/download/0.1.0/plugin.wasm";
const GITLAB_LATEST: &str = "/you/plugin/-/releases/permalink/latest/downloads/hedjr-plugin.json";
const GITLAB_WASM: &str = "/you/plugin/-/releases/0.1.0/downloads/plugin.wasm";

fn client(index_url: Option<String>) -> IndexClient {
    IndexClient::new(IndexConfig {
        index_url,
        user_agent: "test".to_string(),
    })
}

fn project(server: &Server) -> PluginUrl {
    format!("{}/you/plugin", server.base).parse().unwrap()
}

async fn latest(server: &Server) -> HostResult<PublishedPlugin> {
    client(None).latest(&project(server)).await
}

#[tokio::test]
async fn a_self_hosted_forgejo_is_recognised() {
    let server = Server::start(|path| match path {
        FORGEJO_LATEST => Reply::ok(MANIFEST),
        FORGEJO_WASM => Reply::ok(WASM),
        _ => Reply::status(404),
    });
    let client = client(None);
    let published = client.latest(&project(&server)).await.unwrap();
    assert_eq!(published.manifest.id, "test-hostile");
    assert_eq!(published.manifest_text, MANIFEST);

    let bytes = client.download(&published).await.unwrap();
    PluginRuntime::global()
        .unwrap()
        .load(&published.manifest, &bytes)
        .unwrap();
    assert_eq!(server.requests(), [FORGEJO_LATEST, FORGEJO_WASM]);
}

#[tokio::test]
async fn a_self_hosted_gitlab_is_recognised_behind_its_sign_in_page() {
    let server = Server::start(|path| match path {
        FORGEJO_LATEST => Reply::redirect("/users/sign_in"),
        "/users/sign_in" => Reply::html(),
        GITLAB_LATEST => Reply::ok(MANIFEST),
        GITLAB_WASM => Reply::ok(WASM),
        _ => Reply::status(404),
    });
    let client = client(None);
    let published = client.latest(&project(&server)).await.unwrap();
    client.download(&published).await.unwrap();
    // Forgejo's and Gitea's shared address once, and never GitHub's.
    assert_eq!(
        server.requests(),
        [FORGEJO_LATEST, "/users/sign_in", GITLAB_LATEST, GITLAB_WASM]
    );
}

#[tokio::test]
async fn without_a_manifest_anywhere_that_is_what_is_reported() {
    for status in [401, 403, 404] {
        let server = Server::start(move |_| Reply::status(status));
        let error = latest(&server).await.unwrap_err();
        assert!(matches!(error, HostError::InvalidInput(_)), "{error}");
        assert!(
            error.to_string().contains("has no hedjr-plugin.json"),
            "{error}"
        );
        assert_eq!(server.requests(), [FORGEJO_LATEST, GITLAB_LATEST]);
    }
}

#[tokio::test]
async fn a_failing_host_stops_the_search() {
    let server = Server::start(|_| Reply::status(502));
    let error = latest(&server).await.unwrap_err();
    assert!(matches!(error, HostError::ExternalApiError(_)), "{error}");
    assert!(error.to_string().contains("502"), "{error}");
    assert_eq!(server.requests(), [FORGEJO_LATEST]);
}

#[tokio::test]
async fn a_host_that_never_answers_is_given_up_on() {
    let server = Server::start(|_| Reply::silent());
    let started = Instant::now();
    let error = latest(&server).await.unwrap_err();
    assert!(
        error.to_string().contains("didn't answer in time"),
        "{error}"
    );
    assert!(started.elapsed() < Duration::from_secs(12));
    assert_eq!(server.requests(), [FORGEJO_LATEST]);
}

#[tokio::test]
async fn a_redirect_to_an_insecure_address_is_not_followed() {
    // An address reserved for documentation, so nothing could answer anyway.
    let server = Server::start(|_| Reply::redirect("http://192.0.2.1/plugin"));
    let error = latest(&server).await.unwrap_err();
    assert!(error.to_string().contains("insecure address"), "{error}");
}

#[tokio::test]
async fn a_redirect_on_this_computer_is_followed() {
    let storage = Server::start(|_| Reply::ok(MANIFEST));
    let target = format!("{}/object", storage.base);
    let server = Server::start(move |_| Reply::redirect(&target));
    assert_eq!(latest(&server).await.unwrap().manifest.id, "test-hostile");
}

#[tokio::test]
async fn endless_redirects_are_stopped() {
    let server = Server::start(|_| Reply::redirect("/again"));
    let error = latest(&server).await.unwrap_err();
    assert!(error.to_string().contains("too many redirects"), "{error}");
    assert_eq!(server.requests().len(), 11);
}

#[tokio::test]
async fn an_oversized_manifest_is_refused() {
    let server = Server::start(|_| Reply::ok(vec![b' '; 1024 * 1024 + 1]));
    let error = latest(&server).await.unwrap_err();
    assert!(
        error.to_string().contains("larger than the 1 MB limit"),
        "{error}"
    );
}

#[tokio::test]
async fn an_invalid_manifest_is_reported_with_the_reason() {
    let server = Server::start(|_| Reply::ok(MANIFEST.replace("\"license\"", "\"licence\"")));
    let error = latest(&server).await.unwrap_err();
    assert!(
        error.to_string().contains("'license' is required"),
        "{error}"
    );
}

#[tokio::test]
async fn manifests_and_failures_are_remembered() {
    let working = Server::start(|_| Reply::ok(MANIFEST));
    let failing = Server::start(|_| Reply::status(500));
    let client = client(None);
    for _ in 0..3 {
        client.latest(&project(&working)).await.unwrap();
        let error = client.latest(&project(&failing)).await.unwrap_err();
        assert!(matches!(error, HostError::ExternalApiError(_)), "{error}");
    }
    assert_eq!(working.requests().len(), 1);
    assert_eq!(failing.requests().len(), 1);

    client.latest_now(&project(&working)).await.unwrap();
    assert_eq!(working.requests().len(), 2);
}

#[tokio::test]
async fn an_oversized_or_missing_plugin_file_is_refused() {
    let server = Server::start(|path| match path {
        FORGEJO_LATEST => Reply::ok(MANIFEST),
        _ => Reply::ok(vec![0; MAX_PLUGIN_BYTES + 1]),
    });
    let published = latest(&server).await.unwrap();
    let error = client(None).download(&published).await.unwrap_err();
    assert!(error.to_string().contains("20 MB plugin limit"), "{error}");

    let server = Server::start(|path| match path {
        FORGEJO_LATEST => Reply::ok(MANIFEST),
        _ => Reply::status(404),
    });
    let published = latest(&server).await.unwrap();
    let error = client(None).download(&published).await.unwrap_err();
    assert!(error.to_string().contains("0.1.0 release"), "{error}");
    assert!(error.to_string().contains("has no plugin.wasm"), "{error}");
}

#[tokio::test]
async fn an_index_that_cannot_be_read_is_an_error_without_a_copy() {
    for body in [
        "{",
        r#"{"schema": 2, "plugins": []}"#,
        r#"{"schema": 1, "plugins": [{"id": "a"}]}"#,
    ] {
        let server = Server::start(move |_| Reply::ok(body));
        let error = client(Some(server.base.clone()))
            .community()
            .await
            .unwrap_err();
        assert!(matches!(error, HostError::ExternalApiError(_)), "{error}");
    }
    assert!(client(None).community().await.is_err());
}

#[tokio::test]
async fn index_files_are_read_from_the_index_address() {
    let body = Arc::new(Mutex::new(
        r#"{"schema": 1, "plugins": [{"id": "my-bank", "url": "https://github.com/you/p"}]}"#,
    ));
    let count = Arc::new(AtomicUsize::new(0));
    let (served, counted) = (Arc::clone(&body), Arc::clone(&count));
    let server = Server::start(move |path| {
        counted.fetch_add(1, Ordering::SeqCst);
        match path {
            "/index/community.json" => Reply::ok(*served.lock().unwrap()),
            "/index/removed.json" => {
                Reply::ok(r#"{"schema": 1, "removed": [{"id": "bad", "reason": "Broken"}]}"#)
            }
            _ => Reply::status(404),
        }
    });
    let client = client(Some(format!("{}/index/", server.base)));
    let index = client.community().await.unwrap();
    assert_eq!(index.plugins[0].id, "my-bank");
    assert_eq!(client.removed().await.unwrap()[0].reason, "Broken");

    *body.lock().unwrap() = "gone";
    assert_eq!(client.community().await.unwrap().plugins, index.plugins);
    assert_eq!(count.load(Ordering::SeqCst), 2);
}
