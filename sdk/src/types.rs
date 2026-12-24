use {
    chrono::NaiveDate,
    rust_decimal::Decimal,
    std::fmt,
};

/// Describes the plugin. `version` must match the release tag the plugin is
/// published under. Usually built with the `metadata!` macro, which takes only
/// `name`: `id` is derived from the crate name (`hedjr-plugin-<id>`) and the
/// rest is read from the crate's `Cargo.toml`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Metadata {
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: String,
    pub author: String,
    pub homepage: Option<String>,
    pub license: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OptionKind {
    Text,
    Boolean,
    Select(Vec<String>),
}

/// A setting shown in the import dialog when this importer is selected.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OptionSpec {
    pub key: String,
    pub label: String,
    pub kind: OptionKind,
    pub default_value: Option<String>,
    pub help: Option<String>,
}

impl OptionSpec {
    pub fn text(key: &str, label: &str, default_value: &str) -> Self {
        Self::new(key, label, OptionKind::Text, default_value)
    }

    pub fn boolean(key: &str, label: &str, default_value: bool) -> Self {
        Self::new(
            key,
            label,
            OptionKind::Boolean,
            if default_value { "true" } else { "false" },
        )
    }

    pub fn select(key: &str, label: &str, choices: &[&str], default_value: &str) -> Self {
        let choices = choices.iter().map(|c| c.to_string()).collect();
        Self::new(key, label, OptionKind::Select(choices), default_value)
    }

    pub fn with_help(mut self, help: &str) -> Self {
        self.help = Some(help.to_string());
        self
    }

    fn new(key: &str, label: &str, kind: OptionKind, default_value: &str) -> Self {
        OptionSpec {
            key: key.to_string(),
            label: label.to_string(),
            kind,
            default_value: Some(default_value.to_string()),
            help: None,
        }
    }
}

/// The option values chosen for one import. The host fills in each option's
/// default before calling the plugin, but a plugin should still not assume
/// every key is present.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Options {
    values: Vec<(String, String)>,
}

impl Options {
    pub fn new<K: Into<String>, V: Into<String>>(values: impl IntoIterator<Item = (K, V)>) -> Self {
        Options {
            values: values
                .into_iter()
                .map(|(k, v)| (k.into(), v.into()))
                .collect(),
        }
    }

    /// A copy in which every option in `specs` without a value has its
    /// default, so a plugin reads the same settings whether or not the host
    /// (or a test) filled them in.
    pub fn with_defaults(&self, specs: &[OptionSpec]) -> Options {
        let mut values = self.values.clone();
        for spec in specs {
            if let Some(default) = &spec.default_value {
                if self.get(&spec.key).is_none() {
                    values.push((spec.key.clone(), default.clone()));
                }
            }
        }
        Options { values }
    }

    pub fn get(&self, key: &str) -> Option<&str> {
        self.values
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }

    pub fn get_or<'a>(&'a self, key: &str, default: &'a str) -> &'a str {
        self.get(key).unwrap_or(default)
    }

    pub fn get_bool(&self, key: &str, default: bool) -> bool {
        match self.get(key).map(|v| v.trim().to_ascii_lowercase()) {
            Some(v) if v == "true" => true,
            Some(v) if v == "false" => false,
            _ => default,
        }
    }
}

/// One parsed statement row. `amount` is signed: inflows positive, outflows
/// negative.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub date: NaiveDate,
    pub amount: Decimal,
    pub payee: Option<String>,
    pub memo: Option<String>,
    pub external_id: Option<String>,
}

/// What a trade does. A reinvested dividend is a dividend spent on new units
/// straight away; hedjr records it as both.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TradeKind {
    Buy,
    Sell,
    Dividend,
    ReinvestedDividend,
    SharesIn,
    SharesOut,
}

/// One trade from a broker's statement. Every decimal is unsigned.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TradeRow {
    pub date: NaiveDate,
    pub kind: TradeKind,
    pub isin: Option<String>,
    /// A ticker, for formats that have one but no ISIN.
    pub symbol: Option<String>,
    pub security_name: String,
    /// Units bought, sold or moved; zero for a dividend.
    pub quantity: Decimal,
    /// Per unit, as the broker quotes it. hedjr derives the price it stores
    /// from `amount` and `quantity`, so cash comes out exact.
    pub price: Option<Decimal>,
    /// What the units traded were worth, fees excluded: the cost of a buy
    /// before costs, a sale's proceeds before costs, or the dividend itself.
    pub amount: Decimal,
    pub fee: Option<Decimal>,
    /// Stable across exports of the same trade, so importing a file twice
    /// adds nothing. A hash of the row will do.
    pub external_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImportError {
    /// The file is malformed or not in the format this importer reads.
    InvalidFormat(String),
    /// The file is valid but uses something this importer doesn't handle.
    Unsupported(String),
}

impl fmt::Display for ImportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ImportError::InvalidFormat(message) | ImportError::Unsupported(message) => {
                f.write_str(message)
            }
        }
    }
}

impl std::error::Error for ImportError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_boolean_options_with_a_default() {
        let options = Options::new([("a", "true"), ("b", "FALSE"), ("c", "maybe")]);
        assert!(options.get_bool("a", false));
        assert!(!options.get_bool("b", true));
        assert!(options.get_bool("c", true));
        assert!(!options.get_bool("missing", false));
    }
}
