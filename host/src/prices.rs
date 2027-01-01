//! Checks what a price plugin returns. Plugins are untrusted, and a wrong price
//! would end up in someone's net worth.

use {
    crate::{Listing, PriceHistory},
    chrono::NaiveDate,
    rust_decimal::Decimal,
    std::{collections::BTreeMap, str::FromStr},
};

const MAX_LISTINGS: usize = 50;
const MAX_PRICES: usize = 20_000;

/// No unit of a security costs this much in any currency. It also keeps what is
/// calculated with a price from overflowing.
const TOO_HIGH: Decimal = Decimal::from_parts(0xd4a5_1000, 0xe8, 0, false, 0);

/// Listings as the plugin returns them, with the price as text. One without an
/// id can't be asked for later, so it's left out.
pub(crate) fn check_listings(
    listings: Vec<(Listing, Option<String>)>,
) -> Result<Vec<Listing>, String> {
    if listings.len() > MAX_LISTINGS {
        return Err(format!(
            "the plugin returned {} listings, but at most {MAX_LISTINGS} are allowed",
            listings.len()
        ));
    }
    Ok(listings
        .into_iter()
        .filter(|(listing, _)| !listing.id.trim().is_empty())
        .map(|(listing, last_price)| {
            let symbol = filled(Some(listing.symbol)).unwrap_or_else(|| listing.id.clone());
            Listing {
                name: filled(Some(listing.name)).unwrap_or_else(|| symbol.clone()),
                symbol,
                exchange: filled(listing.exchange),
                security_type: filled(listing.security_type),
                currency: filled(listing.currency),
                last_price: last_price.and_then(|price| parse_price(&price)),
                id: listing.id,
            }
        })
        .collect())
}

/// The prices that can be right, and why the others were dropped.
pub(crate) fn check_history(
    currency: &str,
    prices: Vec<(String, String)>,
    start: NaiveDate,
    end: NaiveDate,
) -> Result<(PriceHistory, Vec<String>), String> {
    if prices.len() > MAX_PRICES {
        return Err(format!(
            "the plugin returned {} prices, but at most {MAX_PRICES} are allowed",
            prices.len()
        ));
    }
    let Some(currency) = filled(Some(currency.to_string())) else {
        return Err("the plugin returned prices without a currency".to_string());
    };
    let mut dropped = Vec::new();
    // Sorted, and when a date is there twice, the later one counts.
    let mut kept = BTreeMap::new();
    for (date, price) in prices {
        let Some(day) = parse_date(&date) else {
            dropped.push(format!("the invalid date '{date}'"));
            continue;
        };
        if day < start || day > end {
            dropped.push(format!("{day}, which isn't from {start} to {end}"));
            continue;
        }
        let Some(price) = parse_price(&price) else {
            dropped.push(format!("the impossible price '{price}' of {day}"));
            continue;
        };
        kept.insert(day, price);
    }
    let history = PriceHistory {
        currency,
        prices: kept.into_iter().collect(),
    };
    Ok((history, dropped))
}

fn filled(text: Option<String>) -> Option<String> {
    text.map(|text| text.trim().to_string())
        .filter(|text| !text.is_empty())
}

fn parse_price(text: &str) -> Option<Decimal> {
    Decimal::from_str(text.trim())
        .ok()
        .filter(|price| *price > Decimal::ZERO && *price < TOO_HIGH)
}

/// Exactly YYYY-MM-DD: chrono's %Y alone also accepts signed years of any
/// length, such as "+262142-12-31".
pub(crate) fn parse_date(date: &str) -> Option<NaiveDate> {
    let well_formed = date.len() == 10
        && date.chars().enumerate().all(|(i, c)| {
            if i == 4 || i == 7 {
                c == '-'
            } else {
                c.is_ascii_digit()
            }
        });
    well_formed
        .then(|| NaiveDate::parse_from_str(date, "%Y-%m-%d").ok())
        .flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(text: &str) -> NaiveDate {
        text.parse().unwrap()
    }

    fn check(prices: &[(&str, &str)]) -> (Vec<(NaiveDate, Decimal)>, Vec<String>) {
        let prices = prices
            .iter()
            .map(|(date, price)| (date.to_string(), price.to_string()))
            .collect();
        // Today is 8 January.
        let (history, dropped) =
            check_history("EUR", prices, day("2027-01-04"), day("2027-01-08")).unwrap();
        (history.prices, dropped)
    }

    fn listing(id: &str) -> Listing {
        Listing {
            id: id.to_string(),
            symbol: String::new(),
            name: String::new(),
            exchange: None,
            security_type: None,
            currency: None,
            last_price: None,
        }
    }

    #[test]
    fn the_limit_on_prices_is_a_trillion() {
        assert_eq!(TOO_HIGH, Decimal::from(1_000_000_000_000_u64));
    }

    #[test]
    fn prices_in_the_period_are_kept_in_order() {
        let (kept, dropped) = check(&[
            ("2027-01-08", "103.5"),
            ("2027-01-04", "101"),
            ("2027-01-05", "102"),
            ("2027-01-05", "102.25"),
        ]);
        let expected = [
            (day("2027-01-04"), "101"),
            (day("2027-01-05"), "102.25"),
            (day("2027-01-08"), "103.5"),
        ]
        .map(|(date, price)| (date, price.parse().unwrap()));
        assert_eq!(kept, expected);
        assert!(dropped.is_empty());
    }

    #[test]
    fn a_wrong_day_is_dropped_without_the_others() {
        for (date, price, expected) in [
            ("2027-01-09", "103", "2027-01-09, which isn't from"),
            ("2027-01-03", "103", "2027-01-03, which isn't from"),
            ("2027-02-30", "103", "invalid date '2027-02-30'"),
            ("5-1-2027", "103", "invalid date"),
            ("+12027-01-05", "103", "invalid date"),
            ("", "103", "invalid date ''"),
            ("2027-01-05", "0", "impossible price '0' of 2027-01-05"),
            ("2027-01-05", "-1", "impossible price"),
            ("2027-01-05", "NaN", "impossible price 'NaN'"),
            ("2027-01-05", "inf", "impossible price"),
            ("2027-01-05", "", "impossible price"),
            ("2027-01-05", "1000000000000", "impossible price"),
        ] {
            let (kept, dropped) = check(&[("2027-01-04", "101"), (date, price)]);
            assert_eq!(kept.len(), 1, "{date} {price}");
            assert_eq!(dropped.len(), 1, "{date} {price}");
            assert!(dropped[0].contains(expected), "{}", dropped[0]);
        }
    }

    #[test]
    fn too_much_is_refused_as_a_whole() {
        let prices = |count| vec![("2027-01-05".to_string(), "1".to_string()); count];
        let (start, end) = (day("2027-01-04"), day("2027-01-08"));
        check_history("EUR", prices(20_000), start, end).unwrap();
        let error = check_history("EUR", prices(20_001), start, end).unwrap_err();
        assert!(error.contains("at most 20000"), "{error}");

        let listings = |count| vec![(listing("a"), None); count];
        assert_eq!(check_listings(listings(50)).unwrap().len(), 50);
        let error = check_listings(listings(51)).unwrap_err();
        assert!(error.contains("at most 50"), "{error}");
    }

    #[test]
    fn prices_need_a_currency() {
        let (start, end) = (day("2027-01-04"), day("2027-01-08"));
        let error = check_history(" ", Vec::new(), start, end).unwrap_err();
        assert!(error.contains("without a currency"), "{error}");
        // Pence aren't pounds.
        let (history, _) = check_history("GBp", Vec::new(), start, end).unwrap();
        assert_eq!(history.currency, "GBp");
    }

    #[test]
    fn listings_are_completed_or_left_out() {
        let full = Listing {
            symbol: " ABC ".to_string(),
            currency: Some(" ".to_string()),
            exchange: Some("Xetra".to_string()),
            ..listing("abc-1")
        };
        let found = check_listings(vec![
            (listing(" "), None),
            (listing("only-id"), Some("-5".to_string())),
            (full, Some("12.5".to_string())),
        ])
        .unwrap();
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].symbol, "only-id");
        assert_eq!(found[0].name, "only-id");
        assert_eq!(found[0].last_price, None);
        assert_eq!((&*found[1].symbol, &*found[1].name), ("ABC", "ABC"));
        assert_eq!(found[1].currency, None);
        assert_eq!(found[1].exchange.as_deref(), Some("Xetra"));
        assert_eq!(found[1].last_price, Some("12.5".parse().unwrap()));
    }
}
