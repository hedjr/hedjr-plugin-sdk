//! Runs the importer on a statement, without WebAssembly or hedjr.

use {
    hedjr_plugin_sdk::{BankTransactionImporter, Options},
    @@crate@@::Importer,
};

const STATEMENT: &[u8] = b"Date,Payee,Amount\n\
    2026-06-01,Corner Shop,-12.50\n\
    2026-06-25,Employer,2500.00\n";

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
    assert_eq!(rows[0].date.to_string(), "2026-06-01");
    assert_eq!(rows[0].payee.as_deref(), Some("Corner Shop"));
    assert_eq!(rows[0].amount.to_string(), "-12.50");
}

#[test]
fn names_the_line_that_is_wrong() {
    let error = Importer::parse(
        b"Date,Payee,Amount\nyesterday,Shop,-1.00\n",
        &Options::default(),
    )
    .unwrap_err();
    assert!(error.to_string().starts_with("line 2:"), "{error}");
}
