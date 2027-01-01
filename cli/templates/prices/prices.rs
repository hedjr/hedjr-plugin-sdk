//! Looks up a security and fetches prices with answers chosen here, without
//! WebAssembly, hedjr or a network.

use {
    hedjr_plugin_sdk::{chrono::NaiveDate, PriceError, PriceSource, Response, Settings, TestClient},
    @@crate@@::Plugin,
};

fn settings() -> Settings {
    Settings::new([("server", "https://api.example.com"), ("key", "secret")])
}

fn day(day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2027, 1, day).unwrap()
}

#[test]
fn finds_listings() {
    let answer = "abc-1,ABC,Abc All-World ETF,Xetra,EUR,103.50\n";
    let http = TestClient::new([Ok(Response::new(200, answer))]);
    let listings = Plugin::search("all world", &settings(), &http).unwrap();

    assert_eq!(listings.len(), 1);
    assert_eq!(listings[0].id, "abc-1");
    assert_eq!(listings[0].currency.as_deref(), Some("EUR"));

    let requests = http.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(
        requests[0].url,
        "https://api.example.com/search?q=all%20world"
    );
    assert!(requests[0]
        .headers
        .contains(&("X-Api-Key".to_string(), "secret".to_string())));
}

#[test]
fn fetches_prices_and_leaves_out_days_without_one() {
    let answer = "2027-01-04,EUR,101.25\n2027-01-05,EUR,\n2027-01-06,EUR,103.5\n";
    let http = TestClient::new([Ok(Response::new(200, answer))]);
    let history = Plugin::history("abc-1", day(4), day(8), &settings(), &http).unwrap();

    assert_eq!(history.currency, "EUR");
    let prices: Vec<String> = history
        .prices
        .iter()
        .map(|daily| format!("{} {}", daily.date, daily.price))
        .collect();
    assert_eq!(prices, ["2027-01-04 101.25", "2027-01-06 103.5"]);
    assert_eq!(
        http.requests()[0].url,
        "https://api.example.com/prices/abc-1?from=2027-01-04&to=2027-01-08"
    );
}

#[test]
fn says_whether_the_source_or_the_listing_has_a_problem() {
    for (status, unavailable) in [(429, true), (404, false)] {
        let http = TestClient::new([Ok(Response::new(status, ""))]);
        let error = Plugin::history("abc-1", day(4), day(8), &settings(), &http).unwrap_err();
        assert_eq!(
            matches!(error, PriceError::Unavailable(_)),
            unavailable,
            "{error}"
        );
    }
}
