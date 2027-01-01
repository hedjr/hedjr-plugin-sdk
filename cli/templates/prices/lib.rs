//! Looks up securities and fetches their daily prices.
//!
//! This is a working example for a source that answers with lines of CSV:
//!
//! - `/search?q=abc` with `id,symbol,name,exchange,currency,last price`
//! - `/prices/abc-1?from=2027-01-04&to=2027-01-08` with `date,currency,price`
//!
//! api.example.com doesn't exist, so replace the requests and the reading of the
//! answers with what your source does, and the `settings` in hedjr-plugin.json with
//! what it needs.

use hedjr_plugin_sdk::{
    chrono::NaiveDate, parse_date, parse_decimal, DailyPrice, HttpClient, Listing, PriceError,
    PriceHistory, PriceSource, Request, Settings,
};

pub struct Plugin;

impl PriceSource for Plugin {
    /// hedjr calls this when a user looks up a name, a ticker or an ISIN.
    fn search(
        query: &str,
        settings: &Settings,
        http: &dyn HttpClient,
    ) -> Result<Vec<Listing>, PriceError> {
        let text = get(&format!("/search?q={}", encode(query)), settings, http)?;
        let listing = |line: &str| {
            let mut fields = line.split(',').map(|field| field.trim().to_string());
            Some(Listing {
                // hedjr stores this, and gives it to `history`.
                id: fields.next()?,
                symbol: fields.next()?,
                name: fields.next()?,
                exchange: fields.next(),
                currency: fields.next(),
                // With a price, hedjr can warn about the wrong listing.
                last_price: fields.next().and_then(|p| parse_decimal(&p, '.').ok()),
                security_type: None,
            })
        };
        Ok(text.lines().filter_map(listing).collect())
    }

    /// hedjr calls this once a day for each security, with both days included.
    fn history(
        listing: &str,
        start: NaiveDate,
        end: NaiveDate,
        settings: &Settings,
        http: &dyn HttpClient,
    ) -> Result<PriceHistory, PriceError> {
        let path = format!("/prices/{}?from={start}&to={end}", encode(listing));
        let text = get(&path, settings, http)?;

        let mut currency = None;
        let mut prices = Vec::new();
        for line in text.lines() {
            let fields: Vec<&str> = line.split(',').collect();
            let &[date, unit, price] = fields.as_slice() else {
                continue;
            };
            // Leave out a day without a price.
            let (Ok(date), Ok(price)) =
                (parse_date(date, &["%Y-%m-%d"]), parse_decimal(price, '.'))
            else {
                continue;
            };
            currency = Some(unit.to_string());
            prices.push(DailyPrice { date, price });
        }
        // hedjr checks that this is the currency of the security.
        let currency = currency.ok_or_else(|| {
            PriceError::Listing("The source has no prices for these days.".to_string())
        })?;
        Ok(PriceHistory { currency, prices })
    }
}

/// Requests can only go to a setting of the type `server`.
fn get(path: &str, settings: &Settings, http: &dyn HttpClient) -> Result<String, PriceError> {
    // The keys are those in hedjr-plugin.json.
    let server = settings.get_or("server", "");
    let key = settings.get_or("key", "");
    let request = Request::get(format!("{server}{path}")).header("X-Api-Key", key);
    let response = http.send(request)?;
    match response.status {
        200..=299 => Ok(response.text()),
        // Only this listing has a problem, so hedjr goes on with the next one.
        404 => Err(PriceError::Listing(
            "The source doesn't know this listing.".to_string(),
        )),
        // hedjr stops asking until the next day.
        status => Err(PriceError::Unavailable(format!(
            "The source refused the request with status {status}."
        ))),
    }
}

/// Text from a user can have characters that mean something in an address.
fn encode(text: &str) -> String {
    text.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                char::from(b).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}

hedjr_plugin_sdk::export_price_source!(Plugin);
