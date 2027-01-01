//! What plugins offer in the import dialog, and the rows they return.

use {
    chrono::NaiveDate,
    rust_decimal::Decimal,
    serde::{Deserialize, Serialize},
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum OptionKind {
    Text,
    Boolean,
    Select { choices: Vec<String> },
}

/// A setting an importer declares, rendered in the import dialog.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportOption {
    pub key: String,
    pub label: String,
    pub kind: OptionKind,
    pub default_value: Option<String>,
    pub help: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OptionValue {
    pub key: String,
    pub value: String,
}

/// Which world a plugin implements.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PluginKind {
    /// Bank statements into transactions.
    Transactions,
    /// Broker statements into investment trades.
    Trades,
    /// hedjr's notifications to a service outside the app.
    Notifications,
    /// Securities and their daily prices, from a source outside the app.
    Prices,
}

impl PluginKind {
    /// What a plugin of this kind does, to follow "the plugin".
    pub fn does(self) -> &'static str {
        match self {
            PluginKind::Transactions => "imports transactions",
            PluginKind::Trades => "imports trades",
            PluginKind::Notifications => "sends notifications",
            PluginKind::Prices => "fetches prices",
        }
    }

    /// Whether plugins of this kind can ask hedjr to make web requests, and so
    /// have settings.
    pub fn has_network_access(self) -> bool {
        match self {
            PluginKind::Notifications | PluginKind::Prices => true,
            PluginKind::Transactions | PluginKind::Trades => false,
        }
    }
}

impl std::fmt::Display for PluginKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            PluginKind::Transactions => "transactions",
            PluginKind::Trades => "trades",
            PluginKind::Notifications => "notifications",
            PluginKind::Prices => "prices",
        })
    }
}

/// How urgent a message is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Priority {
    Low,
    Normal,
    High,
}

/// One finished message for a notification plugin. It's all a plugin gets,
/// besides its own settings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message {
    /// Starts with the name of the space in brackets.
    pub title: String,
    pub text: String,
    /// The type, such as "Budget".
    pub label: String,
    /// One emoji, as a character.
    pub emoji: String,
    pub priority: Priority,
}

/// One place where a security trades, as a price plugin returns it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listing {
    /// The source's own id, to ask for the prices with.
    pub id: String,
    pub symbol: String,
    pub name: String,
    pub exchange: Option<String>,
    /// As the source calls it, such as "ETF".
    pub security_type: Option<String>,
    /// Exactly as the source gives it: "GBp" isn't "GBP".
    pub currency: Option<String>,
    pub last_price: Option<Decimal>,
}

/// Checked closing prices, oldest first, with each date once.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PriceHistory {
    pub currency: String,
    pub prices: Vec<(NaiveDate, Decimal)>,
}

/// One statement row as read by an importer plugin, before it is matched to a
/// payee, category and existing transactions.
#[derive(Debug, PartialEq)]
pub struct ParsedTransaction {
    pub date: NaiveDate,
    pub payee_name: Option<String>,
    pub memo: Option<String>,
    pub total: Decimal,
}

/// What a row of a broker's statement does, as a trade importer reports it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ImportedTradeKind {
    Buy,
    Sell,
    Dividend,
    /// A dividend spent on new units straight away, recorded as a dividend
    /// and a buy on the same day.
    ReinvestedDividend,
    SharesIn,
    SharesOut,
}

/// One validated row from a trade importer. Every decimal is unsigned.
#[derive(Clone, Debug, PartialEq)]
pub struct ParsedTrade {
    pub date: NaiveDate,
    pub kind: ImportedTradeKind,
    pub isin: Option<String>,
    pub symbol: Option<String>,
    pub security_name: String,
    pub quantity: Decimal,
    /// The broker's quoted price, stored as is.
    pub price: Option<Decimal>,
    /// The money moved, fees excluded; the dividend, for a reinvestment.
    pub amount: Decimal,
    pub fee: Option<Decimal>,
    pub external_id: Option<String>,
}

/// Whether an ISIN is well formed: two letters, nine letters or digits, and
/// a check digit that matches (ISO 6166, Luhn over the letters as numbers).
pub fn is_valid_isin(isin: &str) -> bool {
    let bytes = isin.as_bytes();
    if bytes.len() != 12
        || !bytes[..2].iter().all(u8::is_ascii_uppercase)
        || !bytes[2..11]
            .iter()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
        || !bytes[11].is_ascii_digit()
    {
        return false;
    }
    let digits: Vec<u32> = bytes
        .iter()
        .flat_map(|b| {
            if b.is_ascii_digit() {
                vec![u32::from(b - b'0')]
            } else {
                let n = u32::from(b - b'A') + 10;
                vec![n / 10, n % 10]
            }
        })
        .collect();
    let sum: u32 = digits
        .iter()
        .rev()
        .enumerate()
        .map(|(i, d)| {
            if i % 2 == 1 {
                let doubled = d * 2;
                doubled / 10 + doubled % 10
            } else {
                *d
            }
        })
        .sum();
    sum % 10 == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn isin_check_digit() {
        assert!(is_valid_isin("IE00BK5BQT80"));
        assert!(is_valid_isin("US0378331005"));
        assert!(is_valid_isin("IE00B4L5Y983"));
        assert!(!is_valid_isin("IE00BK5BQT81"));
        assert!(!is_valid_isin("AAPL"));
    }
}
