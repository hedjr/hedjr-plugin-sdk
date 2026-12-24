//! Reads bank statements into transactions.
//!
//! This is a working example for a file with the columns Date, Payee and
//! Amount. Replace the header, the columns and the formats with your bank's.

use hedjr_plugin_sdk::{
    decode_text, has_extension, parse_date, parse_decimal, BankTransactionImporter, ImportError,
    Options, Row,
};

pub struct Importer;

/// The first line of every file this plugin reads.
const HEADER: &str = "Date,Payee,Amount";

impl BankTransactionImporter for Importer {
    fn file_extensions() -> Vec<String> {
        vec!["csv".into()]
    }

    /// How certain it is that this plugin reads the file, from 0 to 100. Only
    /// claim files you recognise: hedjr asks every plugin.
    fn detect(filename: &str, head: &[u8]) -> u8 {
        let text = decode_text(head);
        let recognised = text.lines().next().map(str::trim) == Some(HEADER);
        if has_extension(filename, &["csv"]) && recognised {
            90
        } else {
            0
        }
    }

    fn parse(data: &[u8], _options: &Options) -> Result<Vec<Row>, ImportError> {
        let text = decode_text(data);
        let mut rows = Vec::new();
        for (index, line) in text.lines().enumerate().skip(1) {
            if line.trim().is_empty() {
                continue;
            }
            // Users see these messages, so name the line.
            let invalid = |reason: String| {
                ImportError::InvalidFormat(format!("line {}: {reason}", index + 1))
            };

            // For fields that can be quoted, use the `csv` crate instead.
            let columns: Vec<&str> = line.split(',').map(str::trim).collect();
            let [date, payee, amount] = columns[..] else {
                return Err(invalid(format!(
                    "expected 3 columns, found {}",
                    columns.len()
                )));
            };
            rows.push(Row {
                date: parse_date(date, &["%Y-%m-%d"]).map_err(|e| invalid(e.to_string()))?,
                // Money in is positive, money out is negative.
                amount: parse_decimal(amount, '.').map_err(|e| invalid(e.to_string()))?,
                payee: Some(payee.to_string()).filter(|payee| !payee.is_empty()),
                memo: None,
                external_id: None,
            });
        }
        Ok(rows)
    }
}

hedjr_plugin_sdk::export_bank_transaction_importer!(Importer);
