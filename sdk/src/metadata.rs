/// Builds a [`Metadata`](crate::Metadata) from the crate's `Cargo.toml`.
///
/// Call it in `metadata()` with only the display name:
///
/// ```ignore
/// fn metadata() -> Metadata {
///     hedjr_plugin_sdk::metadata!(name: "My Bank CSV")
/// }
/// ```
///
/// The `id` is derived from the crate name, which must be
/// `hedjr-plugin-<id>`; every other field is read from `Cargo.toml` at compile
/// time, so the metadata and the crate never drift apart:
///
/// | Field | Source | Note |
/// |---|---|---|
/// | `id` | crate `name` | Must be `hedjr-plugin-<id>`; the prefix is stripped. |
/// | `name` | the macro argument | Shown in the import dialog's format picker. |
/// | `version` | `version` | Must match the release tag the plugin is published under. |
/// | `description` | `description` | |
/// | `author` | `authors` | Several authors are shown comma-separated. |
/// | `homepage` | `homepage` | Unset becomes `None`. |
/// | `license` | `license` | Unset becomes `None`. |
#[macro_export]
macro_rules! metadata {
    (name: $name:expr $(,)?) => {
        $crate::Metadata {
            id: $crate::__metadata::id_from_crate_name(env!("CARGO_PKG_NAME")),
            name: $name.to_string(),
            version: env!("CARGO_PKG_VERSION").to_string(),
            description: env!("CARGO_PKG_DESCRIPTION").to_string(),
            author: $crate::__metadata::authors(env!("CARGO_PKG_AUTHORS")),
            homepage: $crate::__metadata::optional(env!("CARGO_PKG_HOMEPAGE")),
            license: $crate::__metadata::optional(env!("CARGO_PKG_LICENSE")),
        }
    };
}

/// Implementation details of [`metadata!`], not public API.
#[doc(hidden)]
pub mod __metadata {
    /// The plugin id is the crate name without the `hedjr-plugin-` prefix.
    pub fn id_from_crate_name(crate_name: &str) -> String {
        match crate_name.strip_prefix("hedjr-plugin-") {
            Some(id) if !id.is_empty() => id.to_string(),
            _ => panic!(
                "crate name '{crate_name}' must be 'hedjr-plugin-<id>' so the plugin id can be derived"
            ),
        }
    }

    /// Cargo lists `authors` colon-separated; show them comma-separated.
    pub fn authors(value: &str) -> String {
        value.replace(':', ", ")
    }

    /// Cargo sets `CARGO_PKG_HOMEPAGE` and `CARGO_PKG_LICENSE` to an empty
    /// string when they are unset; `Metadata` uses `None` for those.
    pub fn optional(value: &str) -> Option<String> {
        if value.is_empty() {
            None
        } else {
            Some(value.to_string())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::__metadata;

    #[test]
    fn the_id_is_the_crate_name_without_its_prefix() {
        assert_eq!(
            __metadata::id_from_crate_name("hedjr-plugin-ynab-csv"),
            "ynab-csv"
        );
        assert_eq!(__metadata::id_from_crate_name("hedjr-plugin-ofx"), "ofx");
    }

    #[test]
    #[should_panic(expected = "must be 'hedjr-plugin-<id>'")]
    fn a_crate_name_without_the_prefix_is_rejected() {
        __metadata::id_from_crate_name("my-bank");
    }

    #[test]
    #[should_panic(expected = "must be 'hedjr-plugin-<id>'")]
    fn a_crate_name_that_is_only_the_prefix_is_rejected() {
        __metadata::id_from_crate_name("hedjr-plugin-");
    }

    #[test]
    fn authors_are_comma_separated() {
        assert_eq!(
            __metadata::authors("John Doe:Jane Smith"),
            "John Doe, Jane Smith"
        );
        assert_eq!(__metadata::authors("hedjr"), "hedjr");
        assert_eq!(__metadata::authors(""), "");
    }

    #[test]
    fn an_unset_homepage_or_license_is_none() {
        assert_eq!(__metadata::optional(""), None);
        assert_eq!(__metadata::optional("MIT"), Some("MIT".to_string()));
    }

    #[test]
    fn the_macro_reads_everything_but_name_from_cargo_toml() {
        // This crate's own Cargo.toml is the source: its name is
        // "hedjr-plugin-sdk", and it has a version, a description and a
        // license, but no authors or homepage.
        let metadata = crate::metadata!(name: "My Bank CSV");
        assert_eq!(metadata.id, "sdk");
        assert_eq!(metadata.name, "My Bank CSV");
        assert_eq!(metadata.version, env!("CARGO_PKG_VERSION"));
        assert_eq!(metadata.description, env!("CARGO_PKG_DESCRIPTION"));
        assert_eq!(metadata.author, "");
        assert_eq!(metadata.homepage, None);
        assert_eq!(metadata.license.as_deref(), Some("MIT OR Apache-2.0"));
    }
}
