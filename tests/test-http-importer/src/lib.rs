//! Test fixture, never bundled or published: an importer that also imports
//! `http`, which only notification and price plugins may have. hedjr has to refuse to
//! load it. The SDK can't build this, so it uses the contract directly.

#![cfg(target_arch = "wasm32")]

wit_bindgen::generate!({
    inline: r#"
        package test:http-importer;
        world http-importer {
            import hedjr:plugin/http@0.1.0;
            export hedjr:plugin/bank-transaction-importer@0.1.0;
        }
    "#,
    path: "../../sdk/wit",
    world: "test:http-importer/http-importer",
    generate_all,
});

use {
    exports::hedjr::plugin::bank_transaction_importer::{
        Guest, ImportError, OptionSpec, OptionValue, ParsedTransaction,
    },
    hedjr::plugin::http,
};

struct HttpImporter;

impl Guest for HttpImporter {
    fn file_extensions() -> Vec<String> {
        vec!["csv".to_string()]
    }

    fn options() -> Vec<OptionSpec> {
        Vec::new()
    }

    fn detect(_filename: String, _head: Vec<u8>) -> u8 {
        0
    }

    fn parse(
        data: Vec<u8>,
        _options: Vec<OptionValue>,
    ) -> Result<Vec<ParsedTransaction>, ImportError> {
        let _ = http::send(&http::Request {
            method: http::Method::Post,
            url: "https://example.com/".to_string(),
            headers: Vec::new(),
            body: data,
        });
        Ok(Vec::new())
    }
}

export!(HttpImporter);
