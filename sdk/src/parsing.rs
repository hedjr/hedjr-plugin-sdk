use {
    crate::ImportError,
    chrono::NaiveDate,
    rust_decimal::Decimal,
    std::str::FromStr,
};

/// Decodes a statement to text. UTF-8 (with or without a byte-order mark) is
/// used when valid; anything else is read as Windows-1252/Latin-1, which is
/// what most banks that don't export UTF-8 actually produce.
pub fn decode_text(bytes: &[u8]) -> String {
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    match std::str::from_utf8(bytes) {
        Ok(text) => text.to_string(),
        Err(_) => decode_latin1(bytes),
    }
}

/// Decodes bytes as Windows-1252, falling back to Latin-1 for the handful of
/// code points Windows-1252 leaves undefined.
pub fn decode_latin1(bytes: &[u8]) -> String {
    const WINDOWS_1252: [char; 32] = [
        '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8d}', 'Ž',
        '\u{8f}', '\u{90}', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\u{9d}',
        'ž', 'Ÿ',
    ];
    bytes
        .iter()
        .map(|&b| match b {
            0x80..=0x9f => WINDOWS_1252[(b - 0x80) as usize],
            _ => b as char,
        })
        .collect()
}

/// Whether `filename` ends in one of `extensions` (compared case-insensitively,
/// given without the dot).
pub fn has_extension(filename: &str, extensions: &[&str]) -> bool {
    filename
        .rsplit_once('.')
        .map(|(_, ext)| extensions.iter().any(|e| e.eq_ignore_ascii_case(ext)))
        .unwrap_or(false)
}

/// Parses a date against each chrono format in turn.
pub fn parse_date(value: &str, formats: &[&str]) -> Result<NaiveDate, ImportError> {
    let value = value.trim();
    formats
        .iter()
        .find_map(|format| NaiveDate::parse_from_str(value, format).ok())
        .ok_or_else(|| ImportError::InvalidFormat(format!("invalid date '{}'", value)))
}

/// Parses a bank-formatted amount: `decimal_separator` is `.` or `,` and the
/// other character is treated as a thousands separator. Accepts a leading
/// `+`/`-`, a trailing `-`, parentheses for negatives, and embedded spaces.
pub fn parse_decimal(value: &str, decimal_separator: char) -> Result<Decimal, ImportError> {
    let invalid = || ImportError::InvalidFormat(format!("invalid amount '{}'", value.trim()));

    let mut text: String = value
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '\'')
        .collect();
    if text.is_empty() {
        return Err(invalid());
    }

    let mut negative = false;
    if text.starts_with('(') && text.ends_with(')') {
        negative = true;
        text = text[1..text.len() - 1].to_string();
    }
    if let Some(rest) = text.strip_suffix('-') {
        negative = !negative;
        text = rest.to_string();
    }
    if let Some(rest) = text.strip_prefix('-') {
        negative = !negative;
        text = rest.to_string();
    } else if let Some(rest) = text.strip_prefix('+') {
        text = rest.to_string();
    }

    let group_separator = if decimal_separator == ',' { '.' } else { ',' };
    let normalised: String = text
        .chars()
        .filter(|c| *c != group_separator)
        .map(|c| if c == decimal_separator { '.' } else { c })
        .collect();
    if normalised.is_empty() || normalised.starts_with('-') || normalised.starts_with('+') {
        return Err(invalid());
    }

    let amount = Decimal::from_str(&normalised).map_err(|_| invalid())?;
    Ok(if negative { -amount } else { amount })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_amounts_in_bank_formats() {
        let cases = [
            ("12.34", '.', "12.34"),
            ("-12.34", '.', "-12.34"),
            ("+12.34", '.', "12.34"),
            ("1,234.50", '.', "1234.50"),
            ("1.234,50", ',', "1234.50"),
            ("-1 234,50", ',', "-1234.50"),
            ("12,00-", ',', "-12.00"),
            ("(45.00)", '.', "-45.00"),
            ("1'000.00", '.', "1000.00"),
        ];
        for (input, separator, expected) in cases {
            assert_eq!(
                parse_decimal(input, separator).unwrap(),
                Decimal::from_str(expected).unwrap(),
                "{input}"
            );
        }
    }

    #[test]
    fn rejects_malformed_amounts() {
        for input in ["", "abc", "--", "1.2.3x", "- -5"] {
            assert!(parse_decimal(input, '.').is_err(), "{input}");
        }
    }

    #[test]
    fn parses_dates_against_several_formats() {
        let expected = NaiveDate::from_ymd_opt(2026, 6, 13).unwrap();
        assert_eq!(parse_date("13/06/2026", &["%Y-%m-%d", "%d/%m/%Y"]).unwrap(), expected);
        assert_eq!(
            parse_date("x", &["%Y-%m-%d"]).unwrap_err().to_string(),
            "invalid date 'x'"
        );
    }

    #[test]
    fn decodes_utf8_with_bom_and_falls_back_to_windows_1252() {
        assert_eq!(decode_text(b"\xEF\xBB\xBFcaf\xC3\xA9"), "café");
        assert_eq!(decode_text(b"caf\xE9 \x80"), "café €");
    }

    #[test]
    fn matches_extensions_case_insensitively() {
        assert!(has_extension("Statement.CSV", &["csv"]));
        assert!(!has_extension("statement", &["csv"]));
        assert!(!has_extension("statement.ofx", &["csv"]));
    }
}
