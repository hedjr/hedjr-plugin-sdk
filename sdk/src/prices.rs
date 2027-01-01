//! Price plugins: looking up securities and fetching their daily prices.

use {
    crate::{HttpClient, HttpError, Settings},
    chrono::NaiveDate,
    rust_decimal::Decimal,
    std::fmt,
};

/// A price plugin. hedjr calls [`search`](Self::search) when a user looks up a
/// security, and [`history`](Self::history) once a day for each security.
///
/// `http` is the only way to reach the network, and only reaches the plugin's
/// settings of the type `server`. Each call can make at most 10 requests, and
/// take at most 30 seconds.
pub trait PriceSource {
    /// Listings that match a name, ticker or ISIN, at most 50. None is an empty
    /// list, not an error.
    fn search(
        query: &str,
        settings: &Settings,
        http: &dyn HttpClient,
    ) -> Result<Vec<Listing>, PriceError>;

    /// Closing prices from `start` up to and including `end`, which is today or
    /// earlier. `listing` is the [`Listing::id`] the user chose.
    ///
    /// Leave out days without a price. hedjr drops prices that are zero or less,
    /// or outside the period.
    fn history(
        listing: &str,
        start: NaiveDate,
        end: NaiveDate,
        settings: &Settings,
        http: &dyn HttpClient,
    ) -> Result<PriceHistory, PriceError>;
}

/// One place where a security trades. The same ETF usually has several, each
/// with its own currency.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listing {
    /// The source's own id. hedjr stores it, and gives it to
    /// [`PriceSource::history`], so it has to keep its meaning.
    pub id: String,
    pub symbol: String,
    pub name: String,
    pub exchange: Option<String>,
    /// As the source calls it, such as "ETF".
    pub security_type: Option<String>,
    /// The ISO 4217 code, such as "EUR". Without it, users can't choose the
    /// listing.
    pub currency: Option<String>,
    /// With it, hedjr can warn when this isn't the security the user has.
    pub last_price: Option<Decimal>,
}

/// The price of one unit at the end of a day, in the exchange's time zone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DailyPrice {
    pub date: NaiveDate,
    pub price: Decimal,
}

/// The answer to [`PriceSource::history`], in any order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PriceHistory {
    /// The ISO 4217 code, such as "EUR". hedjr refuses prices in another currency
    /// than the security's, so don't call pence pounds.
    pub currency: String,
    pub prices: Vec<DailyPrice>,
}

/// Why there are no listings or prices. hedjr shows the text to the user, so say
/// what they can do about it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PriceError {
    /// Only this listing has a problem, for example because it's gone. hedjr goes
    /// on with the next one.
    Listing(String),
    /// The source can't be used now, for example because it refuses the API key or
    /// wants fewer requests. hedjr doesn't ask it for others until the next day.
    Unavailable(String),
}

impl fmt::Display for PriceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (PriceError::Listing(reason) | PriceError::Unavailable(reason)) = self;
        f.write_str(reason)
    }
}

impl std::error::Error for PriceError {}

/// Without an answer, the source can't be used.
impl From<HttpError> for PriceError {
    fn from(error: HttpError) -> Self {
        PriceError::Unavailable(error.to_string())
    }
}

#[cfg(test)]
mod tests {
    use {
        super::*,
        crate::{parse_date, parse_decimal, Method, Request, Response, TestClient},
    };

    struct Example;

    fn get(url: String, settings: &Settings, http: &dyn HttpClient) -> Result<String, PriceError> {
        let key = settings.get_or("key", "");
        let response = http.send(Request::get(url).header("X-Key", key))?;
        match response.status {
            200 => Ok(response.text()),
            404 => Err(PriceError::Listing("it's gone".to_string())),
            status => Err(PriceError::Unavailable(format!("status {status}"))),
        }
    }

    impl PriceSource for Example {
        fn search(
            query: &str,
            settings: &Settings,
            http: &dyn HttpClient,
        ) -> Result<Vec<Listing>, PriceError> {
            let url = format!("https://api.example.com/search/{query}");
            let text = get(url, settings, http)?;
            Ok(text
                .lines()
                .map(|symbol| Listing {
                    id: symbol.to_string(),
                    symbol: symbol.to_string(),
                    name: symbol.to_string(),
                    exchange: None,
                    security_type: None,
                    currency: Some("EUR".to_string()),
                    last_price: None,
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
            let url = format!("https://api.example.com/prices/{listing}/{start}/{end}");
            let text = get(url, settings, http)?;
            Ok(PriceHistory {
                currency: "EUR".to_string(),
                prices: text
                    .lines()
                    .filter_map(|line| line.split_once(','))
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

    fn history(
        answer: Result<Response, HttpError>,
    ) -> (Result<PriceHistory, PriceError>, Vec<Request>) {
        let http = TestClient::new([answer]);
        let day = |day| NaiveDate::from_ymd_opt(2027, 1, day).unwrap();
        let settings = Settings::new([("key", "secret")]);
        let result = Example::history("ABC", day(4), day(5), &settings, &http);
        (result, http.requests())
    }

    #[test]
    fn a_test_sees_the_requests_and_chooses_the_answers() {
        let http = TestClient::new([Ok(Response::new(200, "ABC\nABD"))]);
        let found = Example::search("ab", &Settings::default(), &http).unwrap();
        assert_eq!(found.len(), 2);
        assert_eq!(found[1].id, "ABD");

        let (result, requests) = history(Ok(Response::new(200, "2027-01-04,12.5\n")));
        assert_eq!(result.unwrap().prices[0].price.to_string(), "12.5");
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0].method, Method::Get);
        assert_eq!(
            requests[0].url,
            "https://api.example.com/prices/ABC/2027-01-04/2027-01-05"
        );
        assert_eq!(
            requests[0].headers,
            [("X-Key".to_string(), "secret".to_string())]
        );
    }

    #[test]
    fn a_refusal_and_no_answer_are_about_the_source() {
        let (result, requests) = history(Ok(Response::new(429, "")));
        assert_eq!(
            result,
            Err(PriceError::Unavailable("status 429".to_string()))
        );
        assert_eq!(requests.len(), 1);
        let (result, _) = history(Err(HttpError::TimedOut));
        assert!(matches!(result, Err(PriceError::Unavailable(_))));
        let (result, _) = history(Ok(Response::new(404, "")));
        assert!(matches!(result, Err(PriceError::Listing(_))));
    }
}
