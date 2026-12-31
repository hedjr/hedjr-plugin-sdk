//! Rust SDK for writing hedjr plugins.
//!
//! A plugin is a WebAssembly component implementing a world in `wit/`:
//! `bank-transaction-import` for bank statements, `investment-trade-import`
//! for broker statements, and `notification-delivery` for sending
//! notifications. This crate hides the generated bindings behind plain Rust
//! types: implement [`BankTransactionImporter`], [`InvestmentTradeImporter`] or
//! [`Notifier`] for a type, then call [`export_bank_transaction_importer!`],
//! [`export_investment_trade_importer!`] or [`export_notifier!`] once.
//!
//! ```ignore
//! use hedjr_plugin_sdk::{BankTransactionImporter, ImportError, Options, Row};
//!
//! pub struct MyBank;
//!
//! impl BankTransactionImporter for MyBank {
//!     fn file_extensions() -> Vec<String> { vec!["csv".into()] }
//!     fn detect(filename: &str, head: &[u8]) -> u8 { /* ... */ }
//!     fn parse(data: &[u8], options: &Options) -> Result<Vec<Row>, ImportError> { /* ... */ }
//! }
//!
//! hedjr_plugin_sdk::export_bank_transaction_importer!(MyBank);
//! ```
//!
//! The plugin's id, name, version and other details aren't written in code.
//! They are in `hedjr-plugin.json`, next to `Cargo.toml`.
//!
//! Build with `cargo build --release --target wasm32-wasip2`. The bindings
//! are only generated for `wasm32`, so the same crate also builds natively
//! and can be unit-tested with a plain `cargo test`. A [`Notifier`] gets its web
//! client as an argument, so a test can pass a [`TestClient`].

pub use {chrono, rust_decimal};

#[cfg(target_arch = "wasm32")]
#[doc(hidden)]
pub mod bindings;

mod export;
mod importer;
mod notifier;
mod parsing;
mod types;

pub use {
    importer::{BankTransactionImporter, InvestmentTradeImporter},
    notifier::{
        HttpClient, HttpError, Message, Method, Notifier, Priority, Request, Response, Settings,
        TestClient,
    },
    parsing::{decode_latin1, decode_text, has_extension, parse_date, parse_decimal},
    types::{ImportError, OptionKind, OptionSpec, Options, Row, TradeKind, TradeRow},
};

#[doc(hidden)]
#[cfg(target_arch = "wasm32")]
pub use export::__export;

/// The version of the plugin contract this SDK implements.
pub const API_VERSION: &str = "0.1";
