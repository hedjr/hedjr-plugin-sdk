//! Runs a price plugin that gets its answers from a server of the test, and one
//! that tries to get around its limits.

#[path = "../../tests/support/server.rs"]
mod server;

use {
    hedjr_plugin_host::{
        LoadedPlugin, PluginKind, PluginManifest, PluginRuntime, PriceError, PriceHistory,
    },
    server::{Reply, Server},
    std::{
        collections::HashMap,
        sync::{Arc, Mutex, OnceLock},
        time::{Duration, Instant},
    },
};

const PRICES: &[u8] = include_bytes!("fixtures/test-prices/plugin.wasm");
const NOTIFIER: &[u8] = include_bytes!("fixtures/test-notifier/plugin.wasm");

const TOKEN: &str = "tk_very-secret";

fn load(manifest: &str, bytes: &[u8]) -> LoadedPlugin {
    let manifest = PluginManifest::parse(manifest).unwrap();
    PluginRuntime::global()
        .unwrap()
        .load(&manifest, bytes)
        .unwrap()
}

/// Compiled once for all tests.
fn plugin() -> LoadedPlugin {
    static PLUGIN: OnceLock<LoadedPlugin> = OnceLock::new();
    PLUGIN
        .get_or_init(|| {
            load(
                include_str!("fixtures/test-prices/hedjr-plugin.json"),
                PRICES,
            )
        })
        .clone()
}

fn values(list: &[(&str, &str)]) -> HashMap<String, String> {
    list.iter()
        .map(|(key, value)| (key.to_string(), value.to_string()))
        .collect()
}

fn history(list: &[(&str, &str)]) -> Result<PriceHistory, PriceError> {
    let (start, end) = ("2027-01-04".parse().unwrap(), "2027-01-08".parse().unwrap());
    let runtime = PluginRuntime::global().unwrap();
    runtime.price_history(&plugin(), "abc-1", start, end, &values(list))
}

/// The reason why `mode` failed in both functions, with `server` as the plugin's
/// own server.
fn error(server: &str, mode: &str, other: &str) -> PriceError {
    let list = [
        ("server", server),
        ("mode", mode),
        ("other", other),
        ("token", TOKEN),
    ];
    let error = history(&list).expect_err(mode);
    let runtime = PluginRuntime::global().unwrap();
    let searching = runtime
        .search_listings(&plugin(), "abc", &values(&list))
        .expect_err(mode);
    if mode != "echo" {
        assert_eq!(error, searching);
    }
    error
}

fn ok_server() -> Server {
    Server::start(|_| Reply::ok("EUR"))
}

#[test]
fn a_search_returns_listings() {
    let own = Server::start(|_| {
        Reply::ok("abc-1|ABC|Abc ETF|Xetra|ETF|EUR|12.50\nabc-2|ABC|Abc ETF||||\n|no id")
    });
    let found = PluginRuntime::global()
        .unwrap()
        .search_listings(&plugin(), "IE00BK5BQT80", &values(&[("server", &own.base)]))
        .unwrap();
    assert_eq!(own.requests(), ["/search/IE00BK5BQT80"]);
    assert_eq!(found.len(), 2);
    assert_eq!(found[0].id, "abc-1");
    assert_eq!(found[0].currency.as_deref(), Some("EUR"));
    assert_eq!(found[0].last_price, Some("12.50".parse().unwrap()));
    assert_eq!((&found[1].exchange, &found[1].currency), (&None, &None));
}

#[test]
fn prices_are_fetched_for_the_period_and_checked() {
    let log = log();
    let own = Server::start(|_| {
        Reply::ok("EUR\n2027-01-04 101\n2027-01-05 0\n2027-01-08 103.5\n2027-01-09 104")
    });
    let history = history(&[("server", &own.base)]).unwrap();
    assert_eq!(own.requests(), ["/prices/abc-1/2027-01-04/2027-01-08"]);
    assert_eq!(history.currency, "EUR");
    let kept: Vec<String> = history
        .prices
        .iter()
        .map(|(date, price)| format!("{date} {price}"))
        .collect();
    assert_eq!(kept, ["2027-01-04 101", "2027-01-08 103.5"]);
    let log = log.lock().unwrap();
    assert!(
        log.contains("Dropped 2 price(s) of plugin 'test-prices', such as the impossible price"),
        "{log}"
    );
}

#[test]
fn a_problem_is_about_the_listing_or_the_source() {
    for (status, unavailable) in [(404, false), (429, true), (500, true)] {
        let own = Server::start(move |_| Reply::status(status));
        let error = error(&own.base, "ok", "");
        assert_eq!(
            matches!(error, PriceError::Unavailable(_)),
            unavailable,
            "{error}"
        );
    }
    let crashed = error("https://api.example.com", "panic", "");
    assert!(
        matches!(&crashed, PriceError::Listing(m) if m.contains("crashed")),
        "{crashed}"
    );
    let empty = error("https://api.example.com", "no-reason", "");
    assert_eq!(empty.to_string(), "the plugin failed without a reason");
}

#[test]
fn a_plugin_gets_only_what_it_needs() {
    let error = history(&[("mode", "echo"), ("unknown", "x")]).unwrap_err();
    let text = error.to_string();
    assert!(
        text.starts_with("abc-1 2027-01-04 2027-01-08 Options"),
        "{text}"
    );
    assert!(text.contains("https://api.example.com"), "{text}");
    assert!(!text.contains("unknown"), "{text}");
}

#[test]
fn an_eleventh_request_is_refused() {
    let own = ok_server();
    let error = error(&own.base, "many", "");
    assert!(error.to_string().contains("at most 10 requests"), "{error}");
    // Ten for each of the two calls.
    assert_eq!(own.requests().len(), 20);
}

#[test]
fn a_server_that_never_answers_is_a_problem_with_the_source() {
    let own = Server::start(|_| Reply::silent());
    plugin();
    let started = Instant::now();
    let error = history(&[("server", &own.base)]).unwrap_err();
    assert!(
        matches!(&error, PriceError::Unavailable(m) if m.contains("didn't answer in time")),
        "{error}"
    );
    let took = started.elapsed();
    assert!((9..13).contains(&took.as_secs()), "{took:?}");
}

#[test]
fn running_out_of_time_is_a_problem_with_the_source_whatever_the_plugin_says() {
    let runtime = PluginRuntime::new()
        .unwrap()
        .with_network_time(Duration::from_secs(1));
    let plugin = runtime.load(&plugin().manifest, PRICES).unwrap();
    let started = Instant::now();
    let error = runtime
        .search_listings(&plugin, "abc", &values(&[("mode", "sleep")]))
        .unwrap_err();
    assert_eq!(error, PriceError::Unavailable("slept".to_string()));
    let took = started.elapsed();
    assert!((1..5).contains(&took.as_secs()), "{took:?}");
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
    assert_eq!(error(server, "leak", "").to_string(), "the token is ***");
    error(server, "panic", "");
    let log = log.lock().unwrap();
    assert!(log.contains("wrote to stderr: the token is ***"), "{log}");
    assert!(!log.contains(TOKEN), "{log}");
}

#[test]
fn only_a_price_plugin_fetches_prices() {
    let runtime = PluginRuntime::global().unwrap();
    assert_eq!(plugin().code.kind, PluginKind::Prices);
    let notifier = load(
        include_str!("fixtures/test-notifier/hedjr-plugin.json"),
        NOTIFIER,
    );
    let error = runtime
        .search_listings(&notifier, "abc", &HashMap::new())
        .unwrap_err();
    assert!(error.to_string().contains("sends notifications"), "{error}");
    let error = runtime.parse(&plugin(), b"", &[]).unwrap_err().to_string();
    assert!(error.contains("fetches prices"), "{error}");
}
