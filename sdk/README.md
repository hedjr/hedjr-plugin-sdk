# hedjr-plugin-sdk

Rust SDK and WIT contract for writing hedjr plugins. hedjr itself is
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

The quickest start is `hedjr-plugin init`, which creates a project with a working
example, tests and a release workflow. See
[Writing a plugin](https://hedjr.com/docs/writing-plugins.html) for the whole way
from there to a published plugin.

A plugin crate needs this in its `Cargo.toml`:

```toml
[package]
name = "hedjr-plugin-my-bank"
edition = "2021"
publish = false

[lib]
crate-type = ["cdylib", "rlib"]

[dependencies]
hedjr-plugin-sdk = "0.5"
```

and implements [`BankTransactionImporter`], [`InvestmentTradeImporter`],
[`Notifier`] or [`PriceSource`]. An importer looks like this:

```rust
use hedjr_plugin_sdk::{BankTransactionImporter, ImportError, Options, Row};

pub struct MyBank;

impl BankTransactionImporter for MyBank {
    fn file_extensions() -> Vec<String> { vec!["csv".into()] }
    fn detect(filename: &str, head: &[u8]) -> u8 { /* ... */ }
    fn parse(data: &[u8], options: &Options) -> Result<Vec<Row>, ImportError> { /* ... */ }
}

hedjr_plugin_sdk::export_bank_transaction_importer!(MyBank);
```

A notification plugin gets a finished message, its own settings, and a web client:

```rust
use hedjr_plugin_sdk::{HttpClient, Message, Notifier, Request, Settings};

pub struct MyService;

impl Notifier for MyService {
    fn send(message: &Message, settings: &Settings, http: &dyn HttpClient) -> Result<(), String> {
        let token = settings.get("token").ok_or("Enter a token first.")?;
        let response = http.send(
            Request::post("https://api.example.com/send")
                .header("Authorization", format!("Bearer {token}"))
                .body(format!("{}\n{}", message.title, message.text)),
        )?;
        if response.is_success() {
            Ok(())
        } else {
            Err(format!("The service refused the message with status {}.", response.status))
        }
    }
}

hedjr_plugin_sdk::export_notifier!(MyService);
```

A price plugin looks up securities and fetches their daily closing prices. It
gets what a user searched for, or the id of a listing and a period, and never how
many someone owns:

```rust
use hedjr_plugin_sdk::{
    chrono::NaiveDate, HttpClient, Listing, PriceError, PriceHistory, PriceSource, Settings,
};

pub struct MySource;

impl PriceSource for MySource {
    fn search(
        query: &str,
        settings: &Settings,
        http: &dyn HttpClient,
    ) -> Result<Vec<Listing>, PriceError> { /* ... */ }

    fn history(
        listing: &str,
        start: NaiveDate,
        end: NaiveDate,
        settings: &Settings,
        http: &dyn HttpClient,
    ) -> Result<PriceHistory, PriceError> { /* ... */ }
}

hedjr_plugin_sdk::export_price_source!(MySource);
```

Return [`PriceError::Unavailable`] when the source refuses requests, so that hedjr
stops asking, and [`PriceError::Listing`] when only one listing has a problem.

Both kinds can only connect to the settings of the type `server` in their
`hedjr-plugin.json`. A test can pass a [`TestClient`] with chosen answers instead of
the real web client.

A plugin's id, name, version, description, author and licence aren't in the code.
They are in `hedjr-plugin.json`, beside `Cargo.toml`:

```json
{
  "id": "my-bank",
  "name": "My Bank CSV",
  "version": "1.0.0",
  "description": "Imports CSV statements from My Bank",
  "author": "Alex Example",
  "license": "MIT OR Apache-2.0"
}
```

A notification plugin or a price plugin also has its `settings` there:

```json
"settings": [
  { "key": "server", "type": "server", "default": "https://api.example.com", "editable": false },
  { "key": "token", "label": "Access token", "type": "secret", "required": true }
]
```

Build with `cargo build --release --target wasm32-wasip2`. The generated
bindings only exist for `wasm32`, so the same crate also builds natively and
its parsing logic can be unit-tested with a plain `cargo test`.
