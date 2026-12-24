//! Rust SDK for writing hedjr plugins.
//!
//! A plugin is a WebAssembly component implementing a world in `wit/`:
//! `bank-transaction-import` for bank statements, `investment-trade-import`
//! for broker statements. This crate hides the generated bindings behind
//! plain Rust types: implement [`BankTransactionImporter`] (or
//! [`InvestmentTradeImporter`]) for a type, then call
//! [`export_bank_transaction_importer!`] (or
//! [`export_investment_trade_importer!`]) once.
//!
//! ```ignore
//! use hedjr_plugin_sdk::{BankTransactionImporter, ImportError, Metadata, Options, Row};
//!
//! pub struct MyBank;
//!
//! impl BankTransactionImporter for MyBank {
//!     fn metadata() -> Metadata {
//!         hedjr_plugin_sdk::metadata!(name: "My Bank CSV")
//!     }
//!     fn name() -> String { "My Bank CSV".into() }
//!     fn file_extensions() -> Vec<String> { vec!["csv".into()] }
//!     fn detect(filename: &str, head: &[u8]) -> u8 { /* ... */ }
//!     fn parse(data: &[u8], options: &Options) -> Result<Vec<Row>, ImportError> { /* ... */ }
//! }
//!
//! hedjr_plugin_sdk::export_bank_transaction_importer!(MyBank);
//! ```
//!
//! Build with `cargo build --release --target wasm32-wasip2`. The bindings
//! are only generated for `wasm32`, so the same crate also builds natively
//! and its parsing can be unit-tested with a plain `cargo test`.

pub use {chrono, rust_decimal};

#[cfg(target_arch = "wasm32")]
#[doc(hidden)]
pub mod bindings;

mod export;
mod importer;
mod metadata;
mod parsing;
mod types;

pub use {
    importer::{BankTransactionImporter, InvestmentTradeImporter},
    parsing::{decode_latin1, decode_text, has_extension, parse_date, parse_decimal},
    types::{ImportError, Metadata, OptionKind, OptionSpec, Options, Row, TradeKind, TradeRow},
};

#[doc(hidden)]
#[cfg(target_arch = "wasm32")]
pub use export::__export;

// Implementation details of the `metadata!` macro, which plugins call from
// their own crate, so the macro can reach them.
#[doc(hidden)]
pub use metadata::__metadata;

/// The version of the plugin contract this SDK implements.
pub const API_VERSION: &str = "0.1";
