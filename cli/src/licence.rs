//! The community index's rule for licences: anyone has to be able to take over
//! a listed plugin, so it needs a licence that OSI has approved.

use {
    anyhow::{bail, Result},
    spdx::Expression,
};

/// Fails unless OSI-approved licences alone satisfy `license`, an SPDX
/// expression such as `MIT OR Apache-2.0`.
pub fn check_listable(license: &str) -> Result<()> {
    const RULE: &str = "a plugin in the community index needs an OSI-approved open-source \
                        licence, such as 'MIT OR Apache-2.0'. Other plugins can only be run as \
                        local plugins";

    let expression = match Expression::parse(license) {
        Ok(expression) => expression,
        Err(e) => bail!(
            "the licence '{license}' is not a valid SPDX licence expression ({}): {RULE}",
            e.reason
        ),
    };
    let approved = expression.evaluate(|requirement| {
        requirement
            .license
            .id()
            .is_some_and(|license| license.is_osi_approved())
            && requirement
                .addition
                .as_ref()
                .is_none_or(|exception| exception.id().is_some())
    });
    if !approved {
        bail!("the licence '{license}' can't be listed: {RULE}");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn licences_osi_approved_can_be_listed() {
        for license in [
            "MIT",
            "MIT OR Apache-2.0",
            "GPL-3.0-or-later",
            "GPL-3.0-only WITH Classpath-exception-2.0",
            "MIT OR CC-BY-NC-4.0",
        ] {
            check_listable(license).unwrap_or_else(|e| panic!("{license}: {e}"));
        }
    }

    #[test]
    fn others_and_unknown_ones_cannot() {
        for license in [
            "CC-BY-NC-4.0",
            "MIT AND CC-BY-NC-4.0",
            "My Licence",
            "Proprietary",
            "LicenseRef-mine",
            "",
        ] {
            let error = check_listable(license).expect_err(license).to_string();
            assert!(error.contains(&format!("'{license}'")), "{error}");
            assert!(error.contains("OSI-approved"), "{error}");
        }
    }
}
