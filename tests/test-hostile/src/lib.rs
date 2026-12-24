//! Test fixture, never bundled or published. The `mode` option makes `parse`
//! spin forever, allocate without bound, or panic, so the host's fuel and
//! memory limits and its trap handling can be tested against a real
//! component.

use hedjr_plugin_sdk::{
    rust_decimal::Decimal, BankTransactionImporter, ImportError, Metadata, OptionSpec, Options, Row,
};

pub struct Hostile;

impl BankTransactionImporter for Hostile {
    fn metadata() -> Metadata {
        Metadata {
            id: "test-hostile".to_string(),
            name: "Hostile test plugin".to_string(),
            version: env!("CARGO_PKG_VERSION").to_string(),
            description: env!("CARGO_PKG_DESCRIPTION").to_string(),
            author: "hedjr".to_string(),
            homepage: None,
            license: None,
        }
    }

    fn name() -> String {
        "Hostile".to_string()
    }

    fn file_extensions() -> Vec<String> {
        vec!["hostile".to_string()]
    }

    fn options() -> Vec<OptionSpec> {
        vec![OptionSpec::select(
            "mode",
            "Mode",
            &["ok", "loop", "alloc", "panic", "bad-row"],
            "ok",
        )]
    }

    fn detect(filename: &str, _head: &[u8]) -> u8 {
        if filename == "loop.hostile" {
            spin();
        }
        0
    }

    fn parse(_data: &[u8], options: &Options) -> Result<Vec<Row>, ImportError> {
        match options.get_or("mode", "ok") {
            "loop" => spin(),
            "alloc" => {
                let mut hoard: Vec<Vec<u8>> = Vec::new();
                loop {
                    hoard.push(vec![1u8; 16 * 1024 * 1024]);
                }
            }
            "panic" => panic!("hostile plugin panicked on purpose"),
            "bad-row" => Ok(vec![Row {
                date: hedjr_plugin_sdk::chrono::NaiveDate::MAX,
                amount: Decimal::MAX,
                payee: None,
                memo: None,
                external_id: None,
            }]),
            _ => Ok(Vec::new()),
        }
    }
}

fn spin() -> ! {
    let mut counter: u64 = 0;
    loop {
        counter = std::hint::black_box(counter.wrapping_add(1));
    }
}

hedjr_plugin_sdk::export_bank_transaction_importer!(Hostile);
