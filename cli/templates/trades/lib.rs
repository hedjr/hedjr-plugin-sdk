//! Reads broker statements into investment trades.
//!
//! This is a working example for a file with the columns Date, Type, ISIN,
//! Name, Units, Amount and Fee. Replace the header, the columns and the
//! formats with your broker's.

use hedjr_plugin_sdk::{
    decode_text, has_extension, parse_date, parse_decimal, ImportError, InvestmentTradeImporter,
    Options, TradeKind, TradeRow,
};

pub struct Importer;

/// The first line of every file this plugin reads.
const HEADER: &str = "Date,Type,ISIN,Name,Units,Amount,Fee";

impl InvestmentTradeImporter for Importer {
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

    fn parse(data: &[u8], _options: &Options) -> Result<Vec<TradeRow>, ImportError> {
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
            // Every number is without a sign: the kind of trade says which way
            // the money went.
            let number = |text: &str| parse_decimal(text, '.').map_err(|e| invalid(e.to_string()));

            // For fields that can be quoted, use the `csv` crate instead.
            let columns: Vec<&str> = line.split(',').map(str::trim).collect();
            let [date, kind, isin, name, units, amount, fee] = columns[..] else {
                return Err(invalid(format!(
                    "expected 7 columns, found {}",
                    columns.len()
                )));
            };
            rows.push(TradeRow {
                date: parse_date(date, &["%Y-%m-%d"]).map_err(|e| invalid(e.to_string()))?,
                kind: match kind {
                    "Buy" => TradeKind::Buy,
                    "Sell" => TradeKind::Sell,
                    "Dividend" => TradeKind::Dividend,
                    other => return Err(invalid(format!("unknown type '{other}'"))),
                },
                isin: Some(isin.to_string()),
                symbol: None,
                security_name: name.to_string(),
                quantity: number(units)?,
                price: None,
                // What the units were worth, without the fee.
                amount: number(amount)?,
                fee: Some(number(fee)?),
                // If your broker gives each trade a number, put it here, so that
                // importing overlapping files adds nothing twice.
                external_id: None,
            });
        }
        Ok(rows)
    }
}

hedjr_plugin_sdk::export_investment_trade_importer!(Importer);
