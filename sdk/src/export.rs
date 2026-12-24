/// Implements the component exports for a
/// [`BankTransactionImporter`](crate::BankTransactionImporter). Call it
/// once, at the crate root of the plugin. It expands to nothing on non-wasm
/// targets.
#[macro_export]
macro_rules! export_bank_transaction_importer {
    ($importer:ty) => {
        #[cfg(target_arch = "wasm32")]
        const _: () = {
            use $crate::bindings::{
                hedjr::plugin::types as wit,
                exports::hedjr::plugin::{bank_transaction_importer, plugin},
            };

            pub struct HedjrPluginExport;

            impl plugin::Guest for HedjrPluginExport {
                fn metadata() -> wit::PluginMetadata {
                    $crate::__export::metadata(<$importer as $crate::BankTransactionImporter>::metadata())
                }
            }

            impl bank_transaction_importer::Guest for HedjrPluginExport {
                fn name() -> String {
                    <$importer as $crate::BankTransactionImporter>::name()
                }

                fn file_extensions() -> Vec<String> {
                    <$importer as $crate::BankTransactionImporter>::file_extensions()
                }

                fn options() -> Vec<wit::OptionSpec> {
                    <$importer as $crate::BankTransactionImporter>::options()
                        .into_iter()
                        .map($crate::__export::option_spec)
                        .collect()
                }

                fn detect(filename: String, head: Vec<u8>) -> u8 {
                    <$importer as $crate::BankTransactionImporter>::detect(&filename, &head)
                }

                fn parse(
                    data: Vec<u8>,
                    options: Vec<wit::OptionValue>,
                ) -> Result<Vec<wit::ParsedTransaction>, wit::ImportError> {
                    let options = $crate::__export::options(options);
                    $crate::__export::rows(<$importer as $crate::BankTransactionImporter>::parse(&data, &options))
                }
            }

            $crate::bindings::export!(HedjrPluginExport with_types_in $crate::bindings);
        };
    };
}

/// Implements the component exports for an
/// [`InvestmentTradeImporter`](crate::InvestmentTradeImporter), as
/// [`export_bank_transaction_importer!`] does for a
/// [`BankTransactionImporter`](crate::BankTransactionImporter).
#[macro_export]
macro_rules! export_investment_trade_importer {
    ($importer:ty) => {
        #[cfg(target_arch = "wasm32")]
        const _: () = {
            use $crate::bindings::trade::{
                hedjr::plugin::types as wit, exports::hedjr::plugin::investment_trade_importer,
            };

            pub struct HedjrPluginExport;

            impl investment_trade_importer::Guest for HedjrPluginExport {
                fn metadata() -> wit::PluginMetadata {
                    $crate::__export::trade::metadata(
                        <$importer as $crate::InvestmentTradeImporter>::metadata(),
                    )
                }

                fn name() -> String {
                    <$importer as $crate::InvestmentTradeImporter>::name()
                }

                fn file_extensions() -> Vec<String> {
                    <$importer as $crate::InvestmentTradeImporter>::file_extensions()
                }

                fn options() -> Vec<wit::OptionSpec> {
                    <$importer as $crate::InvestmentTradeImporter>::options()
                        .into_iter()
                        .map($crate::__export::trade::option_spec)
                        .collect()
                }

                fn detect(filename: String, head: Vec<u8>) -> u8 {
                    <$importer as $crate::InvestmentTradeImporter>::detect(&filename, &head)
                }

                fn parse(
                    data: Vec<u8>,
                    options: Vec<wit::OptionValue>,
                ) -> Result<Vec<wit::ParsedTrade>, wit::ImportError> {
                    let options = $crate::__export::trade::options(options);
                    $crate::__export::trade::rows(
                        <$importer as $crate::InvestmentTradeImporter>::parse(&data, &options),
                    )
                }
            }

            $crate::bindings::trade::export!(
                HedjrPluginExport with_types_in $crate::bindings::trade
            );
        };
    };
}

#[cfg(target_arch = "wasm32")]
#[doc(hidden)]
pub mod __export {
    use crate::{bindings::hedjr::plugin::types as wit, ImportError, Metadata, OptionKind, OptionSpec, Options, Row};

    pub fn metadata(m: Metadata) -> wit::PluginMetadata {
        wit::PluginMetadata {
            id: m.id,
            name: m.name,
            version: m.version,
            description: m.description,
            author: m.author,
            homepage: m.homepage,
            license: m.license,
        }
    }

    pub fn option_spec(o: OptionSpec) -> wit::OptionSpec {
        wit::OptionSpec {
            key: o.key,
            label: o.label,
            kind: match o.kind {
                OptionKind::Text => wit::OptionKind::Text,
                OptionKind::Boolean => wit::OptionKind::Boolean,
                OptionKind::Select(choices) => wit::OptionKind::Select(choices),
            },
            default_value: o.default_value,
            help: o.help,
        }
    }

    pub fn options(values: Vec<wit::OptionValue>) -> Options {
        Options::new(values.into_iter().map(|v| (v.key, v.value)))
    }

    pub fn rows(
        result: Result<Vec<Row>, ImportError>,
    ) -> Result<Vec<wit::ParsedTransaction>, wit::ImportError> {
        match result {
            Ok(rows) => Ok(rows
                .into_iter()
                .map(|row| wit::ParsedTransaction {
                    date: row.date.format("%Y-%m-%d").to_string(),
                    amount: row.amount.to_string(),
                    payee: row.payee,
                    memo: row.memo,
                    external_id: row.external_id,
                })
                .collect()),
            Err(ImportError::InvalidFormat(message)) => Err(wit::ImportError::InvalidFormat(message)),
            Err(ImportError::Unsupported(message)) => Err(wit::ImportError::Unsupported(message)),
        }
    }

    /// The same conversions for the trade importer world's copy of the types.
    pub mod trade {
        use crate::{
            bindings::trade::hedjr::plugin::types as wit, ImportError, Metadata, OptionKind,
            OptionSpec, Options, TradeKind, TradeRow,
        };

        pub fn metadata(m: Metadata) -> wit::PluginMetadata {
            wit::PluginMetadata {
                id: m.id,
                name: m.name,
                version: m.version,
                description: m.description,
                author: m.author,
                homepage: m.homepage,
                license: m.license,
            }
        }

        pub fn option_spec(o: OptionSpec) -> wit::OptionSpec {
            wit::OptionSpec {
                key: o.key,
                label: o.label,
                kind: match o.kind {
                    OptionKind::Text => wit::OptionKind::Text,
                    OptionKind::Boolean => wit::OptionKind::Boolean,
                    OptionKind::Select(choices) => wit::OptionKind::Select(choices),
                },
                default_value: o.default_value,
                help: o.help,
            }
        }

        pub fn options(values: Vec<wit::OptionValue>) -> Options {
            Options::new(values.into_iter().map(|v| (v.key, v.value)))
        }

        pub fn rows(
            result: Result<Vec<TradeRow>, ImportError>,
        ) -> Result<Vec<wit::ParsedTrade>, wit::ImportError> {
            match result {
                Ok(rows) => Ok(rows
                    .into_iter()
                    .map(|row| wit::ParsedTrade {
                        date: row.date.format("%Y-%m-%d").to_string(),
                        kind: match row.kind {
                            TradeKind::Buy => wit::TradeKind::Buy,
                            TradeKind::Sell => wit::TradeKind::Sell,
                            TradeKind::Dividend => wit::TradeKind::Dividend,
                            TradeKind::ReinvestedDividend => wit::TradeKind::ReinvestedDividend,
                            TradeKind::SharesIn => wit::TradeKind::SharesIn,
                            TradeKind::SharesOut => wit::TradeKind::SharesOut,
                        },
                        isin: row.isin,
                        symbol: row.symbol,
                        security_name: row.security_name,
                        quantity: row.quantity.to_string(),
                        price: row.price.map(|p| p.to_string()),
                        amount: row.amount.to_string(),
                        fee: row.fee.map(|f| f.to_string()),
                        external_id: row.external_id,
                    })
                    .collect()),
                Err(ImportError::InvalidFormat(message)) => {
                    Err(wit::ImportError::InvalidFormat(message))
                }
                Err(ImportError::Unsupported(message)) => Err(wit::ImportError::Unsupported(message)),
            }
        }
    }
}
