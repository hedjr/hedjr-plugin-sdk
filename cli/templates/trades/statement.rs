//! Runs the importer on a statement, without WebAssembly or hedjr.

use {
    hedjr_plugin_sdk::{InvestmentTradeImporter, Options, TradeKind},
    @@crate@@::Importer,
};

const STATEMENT: &[u8] = b"Date,Type,ISIN,Name,Units,Amount,Fee\n\
    2026-06-01,Buy,IE00BK5BQT80,World Fund,2.5,300.00,1.00\n\
    2026-06-25,Dividend,IE00BK5BQT80,World Fund,0,4.20,0\n";

#[test]
fn recognises_its_own_statements_only() {
    assert!(Importer::detect("statement.csv", STATEMENT) > 0);
    assert_eq!(Importer::detect("statement.pdf", STATEMENT), 0);
    assert_eq!(Importer::detect("other.csv", b"Booked,Total\n"), 0);
}

#[test]
fn reads_every_row() {
    let rows = Importer::parse(STATEMENT, &Options::default()).unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].kind, TradeKind::Buy);
    assert_eq!(rows[0].security_name, "World Fund");
    assert_eq!(rows[0].amount.to_string(), "300.00");
}

#[test]
fn names_the_line_that_is_wrong() {
    let error = Importer::parse(
        b"Date,Type,ISIN,Name,Units,Amount,Fee\n2026-06-01,Gift,X,Fund,1,1,0\n",
        &Options::default(),
    )
    .unwrap_err();
    assert!(error.to_string().starts_with("line 2:"), "{error}");
}
