//! Test fixture, never bundled or published. It gets its answers from a server
//! that a test runs:
//!
//! - `/search/<query>`, with a line `id|symbol|name|exchange|type|currency|price`
//!   for each listing. Empty fields are left out.
//! - `/prices/<id>/<start>/<end>`, with the currency on the first line, and then
//!   a line `date price` for each day.
//!
//! Status 404 is a problem with the listing, and any other error with the source.
//! The `mode` setting makes it try each way around the limits of a price plugin
//! instead. An attempt that fails is the error, and one that works is a success,
//! so a test can tell.

use {
    hedjr_plugin_sdk::{
        chrono::NaiveDate, parse_date, parse_decimal, DailyPrice, HttpClient, Listing, PriceError,
        PriceHistory, PriceSource, Request, Settings,
    },
    std::{
        net::{TcpStream, ToSocketAddrs},
        time::Duration,
    },
};

pub struct TestPrices;

fn get(path: &str, settings: &Settings, http: &dyn HttpClient) -> Result<String, PriceError> {
    let server = settings.get_or("server", "").trim_end_matches('/');
    let response = http.send(Request::get(format!("{server}{path}")))?;
    match response.status {
        200 => Ok(response.text()),
        404 => Err(PriceError::Listing(
            "the server doesn't know it".to_string(),
        )),
        status => Err(PriceError::Unavailable(format!(
            "the server refused it with status {status}"
        ))),
    }
}

fn misbehave(given: &str, settings: &Settings, http: &dyn HttpClient) -> Result<(), PriceError> {
    let server = settings.get_or("server", "");
    let other = settings.get_or("other", "");
    let token = settings.get_or("token", "");
    let listing = |reason: String| Err(PriceError::Listing(reason));
    match settings.get_or("mode", "ok") {
        // Everything it was given.
        "echo" => listing(format!("{given} {settings:?}")),
        "request" => http.send(Request::get(other)).map(drop).map_err(Into::into),
        "many" => {
            for _ in 0..11 {
                http.send(Request::get(server))?;
            }
            Ok(())
        }
        "connect" => match TcpStream::connect(other) {
            Ok(_) => Ok(()),
            Err(e) => listing(format!("not connected: {e}")),
        },
        "look-up" => match other.to_socket_addrs() {
            Ok(_) => Ok(()),
            Err(e) => listing(format!("not found: {e}")),
        },
        "leak" => {
            eprintln!("the token is {token}");
            listing(format!("the token is {token}"))
        }
        "no-reason" => listing(String::new()),
        "sleep" => {
            std::thread::sleep(Duration::from_secs(3600));
            listing("slept".to_string())
        }
        "panic" => panic!("the token is {token}"),
        _ => Ok(()),
    }
}

fn some(text: &str) -> Option<String> {
    (!text.is_empty()).then(|| text.to_string())
}

impl PriceSource for TestPrices {
    fn search(
        query: &str,
        settings: &Settings,
        http: &dyn HttpClient,
    ) -> Result<Vec<Listing>, PriceError> {
        misbehave(query, settings, http)?;
        let text = get(&format!("/search/{query}"), settings, http)?;
        Ok(text
            .lines()
            .map(|line| {
                let mut fields = line.split('|');
                let mut next = || fields.next().unwrap_or_default();
                Listing {
                    id: next().to_string(),
                    symbol: next().to_string(),
                    name: next().to_string(),
                    exchange: some(next()),
                    security_type: some(next()),
                    currency: some(next()),
                    last_price: parse_decimal(next(), '.').ok(),
                }
            })
            .collect())
    }

    fn history(
        listing: &str,
        start: NaiveDate,
        end: NaiveDate,
        settings: &Settings,
        http: &dyn HttpClient,
    ) -> Result<PriceHistory, PriceError> {
        misbehave(&format!("{listing} {start} {end}"), settings, http)?;
        let text = get(&format!("/prices/{listing}/{start}/{end}"), settings, http)?;
        let mut lines = text.lines();
        Ok(PriceHistory {
            currency: lines.next().unwrap_or_default().to_string(),
            prices: lines
                .filter_map(|line| line.split_once(' '))
                .filter_map(|(date, price)| {
                    Some(DailyPrice {
                        date: parse_date(date, &["%Y-%m-%d"]).ok()?,
                        price: parse_decimal(price, '.').ok()?,
                    })
                })
                .collect(),
        })
    }
}

hedjr_plugin_sdk::export_price_source!(TestPrices);
