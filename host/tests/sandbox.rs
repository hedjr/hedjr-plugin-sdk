//! Runs a plugin that misbehaves on request, to test the sandbox's limits.

use hedjr_plugin_host::{HostError, LoadedPlugin, OptionValue, PluginRuntime};

/// Built from `tests/test-hostile` by `just fixtures`.
const HOSTILE: &[u8] = include_bytes!("fixtures/test-hostile.wasm");

fn hostile_plugin() -> (PluginRuntime, LoadedPlugin) {
    // A small parse budget so a spinning plugin is stopped in milliseconds.
    let runtime = PluginRuntime::with_parse_fuel(200_000_000).unwrap();
    let plugin = runtime.load(HOSTILE).unwrap();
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
    assert_eq!(plugin.metadata.id, "test-hostile");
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

#[test]
fn files_that_are_not_plugins_are_rejected() {
    let runtime = PluginRuntime::global().unwrap();
    assert!(matches!(
        runtime.load(b"definitely not wasm"),
        Err(HostError::PluginError(_))
    ));
}
