# hedjr-plugin-sdk

Rust SDK and WIT contract for writing hedjr importer plugins. hedjr itself is
closed source, but plugins are separate WebAssembly components built against
the public contract shipped in this crate, so anyone can write one without
access to the hedjr source.

- `wit/` — the WIT interfaces a plugin implements. This is the actual
  contract; the Rust bindings below just wrap it in plain types. Plugins
  written in other languages can take the `.wit` files from this crate's
  source (on docs.rs or in the downloaded crate).
- `src/` — the `hedjr-plugin-sdk` crate, which hides the generated
  `wit-bindgen` bindings behind [`BankTransactionImporter`], [`Row`],
  [`Options`], etc.

Questions, bugs and feature requests for the SDK go to
[this repository's issues](https://github.com/hedjr/hedjr-plugin-sdk/issues).

## Versioning

`API_VERSION` is the version of the plugin contract this SDK implements. hedjr
only loads plugins built against an api version it supports. Additive changes
to the contract keep the api version; anything else bumps it, together with a
new SDK release.

## Writing a plugin

```toml
[package]
name = "hedjr-plugin-my-bank"
version = "1.0.0"
description = "Reads My Bank's CSV exports"
authors = ["Your Name"]
homepage = "https://code.example.com/you/hedjr-plugin-my-bank"
license = "MIT"

[lib]
crate-type = ["cdylib", "rlib"]

[dependencies]
hedjr-plugin-sdk = "0.2"
```


```rust
use hedjr_plugin_sdk::{BankTransactionImporter, ImportError, Metadata, Options, Row};

pub struct MyBank;

impl BankTransactionImporter for MyBank {
    fn metadata() -> Metadata {
        hedjr_plugin_sdk::metadata!(name: "My Bank CSV")
    }
    fn name() -> String { "My Bank CSV".into() }
    fn file_extensions() -> Vec<String> { vec!["csv".into()] }
    fn detect(filename: &str, head: &[u8]) -> u8 { /* ... */ }
    fn parse(data: &[u8], options: &Options) -> Result<Vec<Row>, ImportError> { /* ... */ }
}

hedjr_plugin_sdk::export_bank_transaction_importer!(MyBank);
```

`metadata!` writes only the display `name`. The `id` is derived from the crate
name, which must be `hedjr-plugin-<id>` (`hedjr-plugin-my-bank` above gives id
`my-bank`), and `version`, `description`, `authors`, `homepage` and `license`
are read from `Cargo.toml` at compile time, so the plugin's metadata and its
crate never drift apart. An unset `homepage` or `license` becomes `None`, and
several authors are shown comma-separated.

Build with `cargo build --release --target wasm32-wasip2`. The generated
bindings only exist for `wasm32`, so the same crate also builds natively and
its parsing logic can be unit-tested with a plain `cargo test`.
