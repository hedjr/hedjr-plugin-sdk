//! Loads, checks, runs and downloads hedjr plugins: WebAssembly components
//! that implement the contract in `sdk/wit/`.
//!
//! hedjr and the `hedjr-plugin` tool both use this crate, so they accept and
//! refuse the same plugins. It isn't meant as a stable interface for others.

mod error;
pub mod index;
pub mod manifest;
mod network;
mod permissions;
mod prices;
pub mod runtime;
mod settings;
mod types;
pub mod url;

#[cfg(test)]
#[path = "../../tests/support/server.rs"]
mod test_server;

pub use {
    self::url::PluginUrl,
    error::{HostError, HostResult},
    // The version of the contract in `sdk/wit/` this host implements.
    hedjr_plugin_sdk::API_VERSION,
    index::{IndexClient, IndexConfig, PublishedPlugin},
    manifest::{AuthorManifest, PluginManifest, MANIFEST_FILE, PLUGIN_FILE},
    permissions::{
        manifest_hosts, new_hosts, permissions, Permissions, ServerPermission, SettingPermission,
    },
    runtime::{CompiledPlugin, LoadedPlugin, NotifyError, PluginRuntime, PriceError},
    settings::{check_user_server, Setting, SettingType},
    types::*,
};

/// The largest plugin file that will be installed.
pub const MAX_PLUGIN_BYTES: usize = 20 * 1024 * 1024;

/// The ids of the plugins built into hedjr, which no other plugin may use.
/// A test in hedjr fails if this differs from the plugins it bundles.
pub const CORE_PLUGIN_IDS: [&str; 4] = ["ynab-csv", "ofx", "ntfy", "yahoo-prices"];

/// Plugin ids that would collide with API routes under `/api/plugins/`.
const RESERVED_IDS: [&str; 3] = ["community", "install", "updates"];

/// Ids are lower-case letters, digits and hyphens, so they are safe in URLs
/// and never mistaken for one another by case.
pub fn validate_plugin_id(id: &str) -> HostResult<()> {
    let valid = (2..=64).contains(&id.len())
        && id.starts_with(|c: char| c.is_ascii_lowercase() || c.is_ascii_digit())
        && id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
    if !valid {
        return Err(HostError::InvalidInput(format!(
            "'{id}' is not a valid plugin id: use 2-64 lower-case letters, digits and hyphens"
        )));
    }
    if RESERVED_IDS.contains(&id) {
        return Err(HostError::InvalidInput(format!(
            "'{id}' is reserved and can't be used as a plugin id"
        )));
    }
    Ok(())
}

/// Whether an id belongs to a plugin built into hedjr.
pub fn is_core_plugin_id(id: &str) -> bool {
    CORE_PLUGIN_IDS.contains(&id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plugin_ids_are_url_safe_and_unambiguous() {
        for id in ["my-bank", "ing-nl-csv", "a1"] {
            assert!(validate_plugin_id(id).is_ok(), "{id}");
        }
        for id in [
            "x", "My-Bank", "-bank", "bank_csv", "bank.csv", "install", "",
        ] {
            assert!(validate_plugin_id(id).is_err(), "{id}");
        }
    }
}
