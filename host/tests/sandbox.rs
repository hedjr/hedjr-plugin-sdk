//! Runs plugins that misbehave on request, to test the sandbox's limits.

#[path = "../../tests/support/server.rs"]
mod server;

use {
    hedjr_plugin_host::{
        HostError, LoadedPlugin, OptionValue, PluginKind, PluginManifest, PluginRuntime,
        PriceError, MAX_PLUGIN_BYTES,
    },
    server::{Reply, Server},
    std::{collections::HashMap, sync::Arc},
};

/// Built from `tests/test-hostile` by `just fixtures`.
const HOSTILE: &[u8] = include_bytes!("fixtures/test-hostile/plugin.wasm");

fn manifest() -> PluginManifest {
    PluginManifest::parse(include_str!("fixtures/test-hostile/hedjr-plugin.json")).unwrap()
}

fn hostile_plugin() -> (PluginRuntime, LoadedPlugin) {
    // A small parse budget so a spinning plugin is stopped in milliseconds.
    let runtime = PluginRuntime::with_parse_fuel(200_000_000).unwrap();
    let plugin = runtime.load(&manifest(), HOSTILE).unwrap();
    (runtime, plugin)
}

fn mode(value: &str) -> [OptionValue; 1] {
    [OptionValue {
        key: "mode".to_string(),
        value: value.to_string(),
    }]
}

#[test]
fn a_well_behaved_call_succeeds() {
    let (runtime, plugin) = hostile_plugin();
    assert_eq!(plugin.manifest.id, "test-hostile");
    assert!(runtime.parse(&plugin, b"", &mode("ok")).unwrap().is_empty());
}

#[test]
fn a_plugin_that_never_finishes_is_stopped() {
    let (runtime, plugin) = hostile_plugin();
    let error = runtime.parse(&plugin, b"", &mode("loop")).unwrap_err();
    assert!(
        matches!(&error, HostError::PluginError(m) if m.contains("ran for too long")),
        "{error}"
    );
}

#[test]
fn a_plugin_that_allocates_without_bound_is_stopped() {
    let (runtime, plugin) = hostile_plugin();
    let error = runtime.parse(&plugin, b"", &mode("alloc")).unwrap_err();
    assert!(
        matches!(&error, HostError::PluginError(m) if m.contains("test-hostile")),
        "{error}"
    );
}

#[test]
fn a_panicking_plugin_is_reported_rather_than_taking_the_server_down() {
    let (runtime, plugin) = hostile_plugin();
    let error = runtime.parse(&plugin, b"", &mode("panic")).unwrap_err();
    assert!(
        matches!(&error, HostError::PluginError(m) if m.contains("crashed")),
        "{error}"
    );
    // The runtime is still usable afterwards.
    assert!(runtime.parse(&plugin, b"", &mode("ok")).is_ok());
}

#[test]
fn rows_that_break_the_contract_are_rejected() {
    let (runtime, plugin) = hostile_plugin();
    let error = runtime.parse(&plugin, b"", &mode("bad-row")).unwrap_err();
    assert!(
        matches!(&error, HostError::ParserError(m) if m.contains("invalid date")),
        "{error}"
    );
}

#[test]
fn a_plugin_that_hangs_while_detecting_just_does_not_recognise_the_file() {
    let (runtime, plugin) = hostile_plugin();
    assert_eq!(runtime.detect(&plugin, "loop.hostile", b""), 0);
}

/// `manifest` with the hash of `bytes`, so that only the file itself is wrong.
fn manifest_for(bytes: &[u8]) -> PluginManifest {
    PluginManifest {
        sha256: hedjr_plugin_host::runtime::sha256_hex(bytes),
        ..manifest()
    }
}

#[test]
fn files_that_are_not_plugins_are_rejected() {
    let runtime = PluginRuntime::global().unwrap();
    let bytes = b"definitely not wasm";
    assert!(matches!(
        runtime.load(&manifest_for(bytes), bytes),
        Err(HostError::PluginError(_))
    ));
}

#[test]
fn a_file_that_differs_from_its_manifest_is_never_compiled() {
    let runtime = PluginRuntime::global().unwrap();
    // Not a plugin at all, so compiling it would give another error.
    let error = runtime
        .load(&manifest(), b"replaced")
        .unwrap_err()
        .to_string();
    assert!(error.contains("doesn't match its manifest"), "{error}");
}

#[test]
fn an_oversized_file_is_refused_before_its_hash_is_checked() {
    let runtime = PluginRuntime::global().unwrap();
    let bytes = vec![0; MAX_PLUGIN_BYTES + 1];
    let error = runtime.load(&manifest(), &bytes).unwrap_err().to_string();
    assert!(error.contains("20 MB limit"), "{error}");
}

#[test]
fn a_plugin_of_another_kind_than_its_manifest_says_is_refused() {
    let runtime = PluginRuntime::global().unwrap();
    let wrong = PluginManifest {
        kind: PluginKind::Trades,
        ..manifest()
    };
    let error = runtime.load(&wrong, HOSTILE).unwrap_err().to_string();
    assert!(
        error.contains("imports trades") && error.contains("imports transactions"),
        "{error}"
    );
}

#[test]
fn a_plugin_for_another_api_is_refused() {
    let runtime = PluginRuntime::global().unwrap();
    let newer = PluginManifest {
        api: "0.2".to_string(),
        ..manifest()
    };
    let error = runtime.load(&newer, HOSTILE).unwrap_err().to_string();
    assert!(error.contains("needs plugin api 0.2"), "{error}");
}

#[test]
fn identical_files_share_their_code_but_not_their_details() {
    let (runtime, first) = hostile_plugin();
    let renamed = PluginManifest {
        name: "Another name".to_string(),
        ..manifest()
    };
    let second = runtime.load(&renamed, HOSTILE).unwrap();
    assert!(Arc::ptr_eq(&first.code, &second.code));
    assert_eq!(first.manifest.name, "Hostile");
    assert_eq!(second.manifest.name, "Another name");
}

#[test]
fn identical_files_share_their_code_when_loaded_at_the_same_moment() {
    let runtime = PluginRuntime::new().unwrap();
    let start = std::sync::Barrier::new(4);
    let loaded: Vec<LoadedPlugin> = std::thread::scope(|scope| {
        let threads: Vec<_> = (0..4)
            .map(|_| {
                scope.spawn(|| {
                    start.wait();
                    runtime.load(&manifest(), HOSTILE).unwrap()
                })
            })
            .collect();
        threads.into_iter().map(|t| t.join().unwrap()).collect()
    });
    assert!(loaded
        .iter()
        .all(|plugin| Arc::ptr_eq(&plugin.code, &loaded[0].code)));
}

#[test]
fn a_price_plugin_reaches_nothing_but_its_own_server() {
    let (own, target) = (
        Server::start(|_| Reply::ok("EUR")),
        Server::start(|_| Reply::ok("EUR")),
    );
    let runtime = PluginRuntime::global().unwrap();
    let manifest =
        PluginManifest::parse(include_str!("fixtures/test-prices/hedjr-plugin.json")).unwrap();
    let plugin = runtime
        .load(
            &manifest,
            include_bytes!("fixtures/test-prices/plugin.wasm"),
        )
        .unwrap();
    let address = target.base.trim_start_matches("http://");
    for (mode, other, expected) in [
        ("connect", address, "not connected"),
        // This name is always known, so only the sandbox can make it fail.
        ("look-up", "localhost:80", "not found"),
        (
            "request",
            target.base.as_str(),
            "isn't one of the plugin's servers",
        ),
        (
            "request",
            "http://169.254.169.254/",
            "isn't one of the plugin's servers",
        ),
    ] {
        let values: HashMap<String, String> = [
            ("server", own.base.as_str()),
            ("mode", mode),
            ("other", other),
        ]
        .map(|(key, value)| (key.to_string(), value.to_string()))
        .into();
        let today = "2027-01-08".parse().unwrap();
        for error in [
            runtime
                .search_listings(&plugin, "abc", &values)
                .unwrap_err(),
            runtime
                .price_history(&plugin, "abc", today, today, &values)
                .unwrap_err(),
        ] {
            let (PriceError::Listing(text) | PriceError::Unavailable(text)) = &error;
            assert!(text.contains(expected), "{mode}: {text}");
        }
    }
    assert!(own.requests().is_empty() && target.requests().is_empty());
}
