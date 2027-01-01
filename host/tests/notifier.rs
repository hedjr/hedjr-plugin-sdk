//! Runs notification plugins that try to get around their limits.

#[path = "../../tests/support/server.rs"]
mod server;

use {
    hedjr_plugin_host::{
        LoadedPlugin, Message, NotifyError, OptionValue, PluginManifest, PluginRuntime, Priority,
    },
    server::{Reply, Server},
    std::{
        collections::HashMap,
        sync::{Arc, Mutex, OnceLock},
        time::{Duration, Instant},
    },
};

const NOTIFIER: &[u8] = include_bytes!("fixtures/test-notifier/plugin.wasm");
const HOSTILE: &[u8] = include_bytes!("fixtures/test-hostile/plugin.wasm");
const HTTP_IMPORTER: &[u8] = include_bytes!("fixtures/test-http-importer/plugin.wasm");

const TOKEN: &str = "tk_very-secret";

fn load(manifest: &str, bytes: &[u8]) -> LoadedPlugin {
    let manifest = PluginManifest::parse(manifest).unwrap();
    PluginRuntime::global()
        .unwrap()
        .load(&manifest, bytes)
        .unwrap()
}

/// Compiled once for all tests.
fn notifier() -> LoadedPlugin {
    static PLUGIN: OnceLock<LoadedPlugin> = OnceLock::new();
    PLUGIN
        .get_or_init(|| {
            load(
                include_str!("fixtures/test-notifier/hedjr-plugin.json"),
                NOTIFIER,
            )
        })
        .clone()
}

fn message() -> Message {
    Message {
        title: "[Household] Food:Groceries is over budget".to_string(),
        text: "Overspent by EUR 12.50.".to_string(),
        label: "Budget".to_string(),
        emoji: "🚨".to_string(),
        priority: Priority::High,
    }
}

fn send(values: &[(&str, &str)]) -> Result<(), NotifyError> {
    let values: HashMap<String, String> = values
        .iter()
        .map(|(key, value)| (key.to_string(), value.to_string()))
        .collect();
    PluginRuntime::global()
        .unwrap()
        .notify(&notifier(), &message(), &values)
}

/// The reason why `mode` failed, with `server` as the plugin's own server.
fn error(server: &str, mode: &str, other: &str) -> String {
    let error = send(&[
        ("server", server),
        ("mode", mode),
        ("other", other),
        ("token", TOKEN),
    ])
    .expect_err(mode);
    assert!(!error.timed_out, "{mode}: {error}");
    error.message
}

fn ok_server() -> Server {
    Server::start(|_| Reply::ok("ok"))
}

#[test]
fn a_message_is_sent_to_the_users_server() {
    let own = ok_server();
    send(&[("server", &format!("{}/topic", own.base))]).unwrap();
    assert_eq!(own.requests(), ["/topic"]);

    let refusing = Server::start(|_| Reply::status(403));
    let error = send(&[("server", &refusing.base)]).unwrap_err();
    assert!(
        error.message.contains("status 403") && !error.timed_out,
        "{error}"
    );
}

#[test]
fn a_plugin_gets_the_message_and_its_own_settings_only() {
    let error = send(&[("mode", "echo"), ("other", "  "), ("unknown", "x")]).unwrap_err();
    for expected in ["[Household] Food", "Overspent", "\"Budget\"", "🚨", "High"] {
        assert!(error.message.contains(expected), "{expected}: {error}");
    }
    // The default of what is empty, and nothing for what has none.
    assert!(error.message.contains("https://api.example.com"), "{error}");
    for unexpected in ["\"other\"", "\"token\"", "unknown"] {
        assert!(!error.message.contains(unexpected), "{unexpected}: {error}");
    }
}

#[test]
fn a_fixed_server_ignores_what_was_entered() {
    let mut plugin = notifier();
    plugin.manifest.settings[0].editable = Some(false);
    let own = ok_server();
    let values = HashMap::from([
        ("server".to_string(), own.base.clone()),
        ("mode".to_string(), "request".to_string()),
        ("other".to_string(), own.base.clone()),
    ]);
    let error = PluginRuntime::global()
        .unwrap()
        .notify(&plugin, &message(), &values)
        .unwrap_err();
    assert!(
        error.message.contains("isn't one of the plugin's servers"),
        "{error}"
    );
    assert!(own.requests().is_empty());
}

#[test]
fn neither_kind_of_plugin_can_connect_or_look_up_a_name_itself() {
    let target = ok_server();
    let address = target.base.trim_start_matches("http://").to_string();
    assert!(error(&target.base, "connect", &address).starts_with("not connected"));
    // This name is always known, so only the sandbox can make it fail.
    assert!(error(&target.base, "look-up", "localhost:80").starts_with("not found"));

    let runtime = PluginRuntime::global().unwrap();
    let hostile = load(
        include_str!("fixtures/test-hostile/hedjr-plugin.json"),
        HOSTILE,
    );
    for (mode, data, expected) in [
        ("connect", address.as_str(), "not connected"),
        ("look-up", "localhost:80", "not found"),
    ] {
        let options = [OptionValue {
            key: "mode".to_string(),
            value: mode.to_string(),
        }];
        let error = runtime
            .parse(&hostile, data.as_bytes(), &options)
            .unwrap_err()
            .to_string();
        assert!(error.contains(expected), "{error}");
    }
    assert!(target.requests().is_empty());
}

#[test]
fn a_request_to_anywhere_else_is_refused() {
    let (own, other) = (ok_server(), ok_server());
    for url in [
        other.base.as_str(),
        "http://169.254.169.254/",
        "https://api.example.com/",
    ] {
        let error = error(&own.base, "request", url);
        assert!(
            error.contains("isn't one of the plugin's servers"),
            "{url}: {error}"
        );
    }
    let error = error(&own.base, "host-header", "other.example.com");
    assert!(error.contains("'host'"), "{error}");
    assert!(own.requests().is_empty() && other.requests().is_empty());

    // A private address isn't reached through the plugin's own server either.
    let link_local = send(&[("server", "http://169.254.169.254")]).unwrap_err();
    assert!(
        link_local.message.contains("can't connect to"),
        "{link_local}"
    );
}

#[test]
fn a_redirect_elsewhere_cannot_be_followed() {
    let other = ok_server();
    let target = other.base.clone();
    let own = Server::start(move |_| Reply::redirect(&target));
    let error = error(&own.base, "follow", "");
    assert!(
        error.contains("isn't one of the plugin's servers"),
        "{error}"
    );
    assert_eq!(own.requests().len(), 1);
    assert!(other.requests().is_empty());
}

#[test]
fn an_eleventh_request_is_refused() {
    let own = ok_server();
    let error = error(&own.base, "many", "");
    assert!(error.contains("at most 10 requests"), "{error}");
    assert_eq!(own.requests().len(), 10);
}

#[test]
fn a_server_that_never_answers_runs_out_of_time() {
    let own = Server::start(|_| Reply::silent());
    notifier();
    let started = Instant::now();
    let error = send(&[("server", &own.base)]).unwrap_err();
    assert!(error.timed_out, "{error}");
    assert!(error.message.contains("didn't answer in time"), "{error}");
    let took = started.elapsed();
    assert!((9..13).contains(&took.as_secs()), "{took:?}");
}

#[test]
fn a_plugin_cannot_sleep_past_its_time() {
    let runtime = PluginRuntime::new()
        .unwrap()
        .with_network_time(Duration::from_secs(1));
    let plugin = runtime.load(&notifier().manifest, NOTIFIER).unwrap();
    let values = HashMap::from([("mode".to_string(), "sleep".to_string())]);
    let started = Instant::now();
    let error = runtime.notify(&plugin, &message(), &values).unwrap_err();
    assert!(error.timed_out && error.message == "slept", "{error}");
    let took = started.elapsed();
    assert!((1..5).contains(&took.as_secs()), "{took:?}");
}

#[test]
fn a_plugin_that_crashes_or_never_finishes_is_reported() {
    for (mode, expected) in [("panic", "crashed"), ("loop", "ran for too long")] {
        let error = error("https://api.example.com", mode, "");
        assert!(error.contains(expected), "{mode}: {error}");
    }
}

/// Everything logged by this test's process.
fn log() -> Arc<Mutex<String>> {
    struct Collect(Arc<Mutex<String>>);
    impl log::Log for Collect {
        fn enabled(&self, _: &log::Metadata) -> bool {
            true
        }
        fn log(&self, record: &log::Record) {
            let mut lines = self.0.lock().unwrap();
            lines.push_str(&format!("{}\n", record.args()));
        }
        fn flush(&self) {}
    }
    static LOG: OnceLock<Arc<Mutex<String>>> = OnceLock::new();
    Arc::clone(LOG.get_or_init(|| {
        let lines = Arc::<Mutex<String>>::default();
        log::set_boxed_logger(Box::new(Collect(Arc::clone(&lines)))).unwrap();
        log::set_max_level(log::LevelFilter::Warn);
        lines
    }))
}

#[test]
fn a_secret_is_in_neither_the_error_nor_the_log() {
    let log = log();
    let server = "https://api.example.com";
    assert_eq!(error(server, "leak", ""), "the token is ***");
    error(server, "panic", "");
    let log = log.lock().unwrap();
    assert!(log.contains("wrote to stderr: the token is ***"), "{log}");
    assert!(!log.contains(TOKEN), "{log}");

    // Nor is a part of it, where a long error is cut off.
    let late = error(server, "leak-late", "");
    assert_eq!(late, format!("{}***", "x".repeat(295)));
}

#[test]
fn long_errors_are_cut_off() {
    let other = "y".repeat(1000);
    let error = error("https://api.example.com", "echo", &other);
    assert_eq!(error.chars().count(), 300);
    assert!(error.ends_with('…'));
}

#[test]
fn an_importer_cannot_ask_for_web_requests() {
    let runtime = PluginRuntime::global().unwrap();
    let error = runtime.compile(HTTP_IMPORTER).err().unwrap().to_string();
    assert!(
        error.contains("only a notification plugin or a price plugin can do"),
        "{error}"
    );
}

#[test]
fn an_importer_cannot_send_and_a_notifier_cannot_import() {
    let runtime = PluginRuntime::global().unwrap();
    let hostile = load(
        include_str!("fixtures/test-hostile/hedjr-plugin.json"),
        HOSTILE,
    );
    let error = runtime
        .notify(&hostile, &message(), &HashMap::new())
        .unwrap_err();
    assert!(error.message.contains("imports transactions"), "{error}");
    let error = runtime
        .parse(&notifier(), b"", &[])
        .unwrap_err()
        .to_string();
    assert!(error.contains("sends notifications"), "{error}");
    assert_eq!(runtime.detect(&notifier(), "a.csv", b""), 0);
}
