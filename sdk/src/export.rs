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
                exports::hedjr::plugin::bank_transaction_importer, hedjr::plugin::types as wit,
            };

            pub struct HedjrPluginExport;

            impl bank_transaction_importer::Guest for HedjrPluginExport {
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
                    $crate::__export::rows(<$importer as $crate::BankTransactionImporter>::parse(
                        &data, &options,
                    ))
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
                exports::hedjr::plugin::investment_trade_importer, hedjr::plugin::types as wit,
            };

            pub struct HedjrPluginExport;

            impl investment_trade_importer::Guest for HedjrPluginExport {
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

/// Implements the component exports for a [`Notifier`](crate::Notifier), as
/// [`export_bank_transaction_importer!`] does for a
/// [`BankTransactionImporter`](crate::BankTransactionImporter).
#[macro_export]
macro_rules! export_notifier {
    ($notifier:ty) => {
        #[cfg(target_arch = "wasm32")]
        const _: () = {
            use $crate::bindings::notification::exports::hedjr::plugin::notifier as wit;

            pub struct HedjrPluginExport;

            impl wit::Guest for HedjrPluginExport {
                fn send(
                    message: wit::Message,
                    settings: Vec<wit::SettingValue>,
                ) -> Result<(), String> {
                    <$notifier as $crate::Notifier>::send(
                        &$crate::__export::notification::message(message),
                        &$crate::__export::notification::settings(settings),
                        &$crate::__export::notification::Hedjr,
                    )
                }
            }

            $crate::bindings::notification::export!(
                HedjrPluginExport with_types_in $crate::bindings::notification
            );
        };
    };
}

/// Implements the component exports for a [`PriceSource`](crate::PriceSource), as
/// [`export_bank_transaction_importer!`] does for a
/// [`BankTransactionImporter`](crate::BankTransactionImporter).
#[macro_export]
macro_rules! export_price_source {
    ($source:ty) => {
        #[cfg(target_arch = "wasm32")]
        const _: () = {
            use $crate::bindings::prices::exports::hedjr::plugin::price_source as wit;

            pub struct HedjrPluginExport;

            impl wit::Guest for HedjrPluginExport {
                fn search(
                    query: String,
                    settings: Vec<wit::SettingValue>,
                ) -> Result<Vec<wit::Listing>, wit::PriceError> {
                    $crate::__export::prices::listings(<$source as $crate::PriceSource>::search(
                        &query,
                        &$crate::__export::prices::settings(settings),
                        &$crate::__export::prices::Hedjr,
                    ))
                }

                fn history(
                    listing: String,
                    start: String,
                    end: String,
                    settings: Vec<wit::SettingValue>,
                ) -> Result<wit::PriceHistory, wit::PriceError> {
                    $crate::__export::prices::history(<$source as $crate::PriceSource>::history(
                        &listing,
                        $crate::__export::prices::date(&start)?,
                        $crate::__export::prices::date(&end)?,
                        &$crate::__export::prices::settings(settings),
                        &$crate::__export::prices::Hedjr,
                    ))
                }
            }

            $crate::bindings::prices::export!(
                HedjrPluginExport with_types_in $crate::bindings::prices
            );
        };
    };
}

/// The web client of a plugin in hedjr. Each world has its own copy of the
/// generated types, which are in scope as `wit_http`.
#[cfg(target_arch = "wasm32")]
macro_rules! hedjr_client {
    () => {
        /// Asks hedjr to make the request.
        pub struct Hedjr;

        impl HttpClient for Hedjr {
            fn send(&self, request: Request) -> Result<Response, HttpError> {
                let request = wit_http::Request {
                    method: match request.method {
                        Method::Get => wit_http::Method::Get,
                        Method::Post => wit_http::Method::Post,
                        Method::Put => wit_http::Method::Put,
                        Method::Patch => wit_http::Method::Patch,
                        Method::Delete => wit_http::Method::Delete,
                    },
                    url: request.url,
                    headers: request.headers,
                    body: request.body,
                };
                match wit_http::send(&request) {
                    Ok(response) => Ok(Response {
                        status: response.status,
                        headers: response.headers,
                        body: response.body,
                    }),
                    Err(wit_http::HttpError::Refused(reason)) => Err(HttpError::Refused(reason)),
                    Err(wit_http::HttpError::Failed(reason)) => Err(HttpError::Failed(reason)),
                    Err(wit_http::HttpError::TimedOut) => Err(HttpError::TimedOut),
                }
            }
        }
    };
}

#[cfg(target_arch = "wasm32")]
#[doc(hidden)]
pub mod __export {
    use crate::{
        bindings::hedjr::plugin::types as wit, ImportError, OptionKind, OptionSpec, Options, Row,
    };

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
            Err(ImportError::InvalidFormat(message)) => {
                Err(wit::ImportError::InvalidFormat(message))
            }
            Err(ImportError::Unsupported(message)) => Err(wit::ImportError::Unsupported(message)),
        }
    }

    /// The same conversions for the trade importer world's copy of the types.
    pub mod trade {
        use crate::{
            bindings::trade::hedjr::plugin::types as wit, ImportError, OptionKind, OptionSpec,
            Options, TradeKind, TradeRow,
        };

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
                Err(ImportError::Unsupported(message)) => {
                    Err(wit::ImportError::Unsupported(message))
                }
            }
        }
    }

    pub mod notification {
        use crate::{
            bindings::notification::{
                exports::hedjr::plugin::notifier as wit, hedjr::plugin::http as wit_http,
            },
            HttpClient, HttpError, Message, Method, Priority, Request, Response, Settings,
        };

        pub fn message(message: wit::Message) -> Message {
            Message {
                title: message.title,
                text: message.text,
                label: message.label,
                emoji: message.emoji,
                priority: match message.priority {
                    wit::Priority::Low => Priority::Low,
                    wit::Priority::Normal => Priority::Normal,
                    wit::Priority::High => Priority::High,
                },
            }
        }

        pub fn settings(values: Vec<wit::SettingValue>) -> Settings {
            Settings::new(values.into_iter().map(|v| (v.key, v.value)))
        }

        hedjr_client!();
    }

    /// The same for the price world.
    pub mod prices {
        use crate::{
            bindings::prices::{
                exports::hedjr::plugin::price_source as wit, hedjr::plugin::http as wit_http,
            },
            chrono::NaiveDate,
            HttpClient, HttpError, Listing, Method, PriceError, PriceHistory, Request, Response,
            Settings,
        };

        pub fn settings(values: Vec<wit::SettingValue>) -> Settings {
            Settings::new(values.into_iter().map(|v| (v.key, v.value)))
        }

        fn error(error: PriceError) -> wit::PriceError {
            match error {
                PriceError::Listing(reason) => wit::PriceError::Listing(reason),
                PriceError::Unavailable(reason) => wit::PriceError::Unavailable(reason),
            }
        }

        pub fn listings(
            result: Result<Vec<Listing>, PriceError>,
        ) -> Result<Vec<wit::Listing>, wit::PriceError> {
            let listing = |listing: Listing| wit::Listing {
                id: listing.id,
                symbol: listing.symbol,
                name: listing.name,
                exchange: listing.exchange,
                security_type: listing.security_type,
                currency: listing.currency,
                last_price: listing.last_price.map(|price| price.to_string()),
            };
            result
                .map(|listings| listings.into_iter().map(listing).collect())
                .map_err(error)
        }

        /// hedjr always gives a valid date.
        pub fn date(text: &str) -> Result<NaiveDate, wit::PriceError> {
            NaiveDate::parse_from_str(text, "%Y-%m-%d")
                .map_err(|e| wit::PriceError::Listing(format!("invalid date '{text}': {e}")))
        }

        pub fn history(
            result: Result<PriceHistory, PriceError>,
        ) -> Result<wit::PriceHistory, wit::PriceError> {
            result
                .map(|history| wit::PriceHistory {
                    currency: history.currency,
                    prices: history
                        .prices
                        .into_iter()
                        .map(|daily| wit::DailyPrice {
                            date: daily.date.format("%Y-%m-%d").to_string(),
                            price: daily.price.to_string(),
                        })
                        .collect(),
                })
                .map_err(error)
        }

        hedjr_client!();
    }
}
