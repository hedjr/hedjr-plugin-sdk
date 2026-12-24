//! A plugin project's URL, and where each platform keeps its release files.

use {
    crate::{manifest::validate_version, HostError, HostResult},
    reqwest::Url,
    serde::{Serialize, Serializer},
    std::{fmt, str::FromStr},
};

/// The address of a plugin's project, such as
/// `https://codeberg.org/you/hedjr-plugin-my-bank`.
///
/// It is normalised, so two spellings of the same address are equal. Paths are
/// compared exactly, because on some hosts two paths that differ only by case
/// are different projects.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct PluginUrl(Url);

impl FromStr for PluginUrl {
    type Err = HostError;

    fn from_str(input: &str) -> HostResult<Self> {
        let input = input.trim();
        let refuse = |reason: &str| Err(HostError::InvalidInput(format!("'{input}' {reason}")));

        if !input.contains("://") {
            return refuse("is not a full URL; give the project's https:// address");
        }
        if input.contains(|c: char| c.is_whitespace() || c.is_control()) {
            return refuse("is not a valid URL");
        }
        let Ok(mut url) = Url::parse(input) else {
            return refuse("is not a valid URL");
        };
        check_secure(&url)?;
        if !url.username().is_empty() || url.password().is_some() {
            // Not repeated in the message, which may end up in a log.
            return Err(HostError::InvalidInput(
                "a plugin's URL can't contain a user name or password".to_string(),
            ));
        }
        if url.query().is_some() || url.fragment().is_some() {
            return refuse("can't contain a query or a fragment");
        }

        let path = url.path().trim_end_matches('/');
        let path = path.strip_suffix(".git").unwrap_or(path);
        let path = path.trim_end_matches('/').to_string();
        if path.is_empty() {
            return refuse("is the address of a site, not of a project");
        }
        url.set_path(&path);
        Ok(PluginUrl(url))
    }
}

impl fmt::Display for PluginUrl {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0.as_str())
    }
}

impl Serialize for PluginUrl {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.0.as_str())
    }
}

/// Software that hosts projects and their releases.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Platform {
    GitHub,
    GitLab,
    Forgejo,
    Gitea,
}

impl Platform {
    /// The platform a well-known host runs. Others are recognised by trying
    /// [`SELF_HOSTED`]. The name has to match exactly, so
    /// `github.com.example.org` isn't taken for GitHub.
    pub fn of_known_host(url: &PluginUrl) -> Option<Platform> {
        match url.0.host_str()? {
            "github.com" => Some(Platform::GitHub),
            "gitlab.com" => Some(Platform::GitLab),
            "codeberg.org" => Some(Platform::Forgejo),
            "gitea.com" => Some(Platform::Gitea),
            _ => None,
        }
    }

    /// Where a file in the latest release is.
    pub fn latest_file(self, project: &PluginUrl, file: &str) -> String {
        match self {
            Platform::GitHub => format!("{project}/releases/latest/download/{file}"),
            Platform::GitLab => {
                format!("{project}/-/releases/permalink/latest/downloads/{file}")
            }
            Platform::Forgejo | Platform::Gitea => {
                format!("{project}/releases/download/latest/{file}")
            }
        }
    }

    /// Where a file in the release of `version` is.
    pub fn version_file(
        self,
        project: &PluginUrl,
        version: &str,
        file: &str,
    ) -> HostResult<String> {
        validate_version(version)?;
        Ok(match self {
            Platform::GitLab => format!("{project}/-/releases/{version}/downloads/{file}"),
            Platform::GitHub | Platform::Forgejo | Platform::Gitea => {
                format!("{project}/releases/download/{version}/{file}")
            }
        })
    }
}

/// The platforms people host themselves, in the order they are tried. GitHub
/// isn't one: its layout is only used for github.com.
pub const SELF_HOSTED: [Platform; 3] = [Platform::Forgejo, Platform::Gitea, Platform::GitLab];

pub(crate) fn is_loopback(url: &Url) -> bool {
    match url.host_str() {
        Some("localhost") | Some("[::1]") => true,
        Some(host) => host
            .parse::<std::net::Ipv4Addr>()
            .is_ok_and(|address| address.is_loopback()),
        None => false,
    }
}

/// Plugins are only ever downloaded over HTTPS. Plain HTTP is accepted for
/// loopback addresses so tests and local mirrors work.
pub(crate) fn check_secure(url: &Url) -> HostResult<()> {
    if url.scheme() == "https" || (url.scheme() == "http" && is_loopback(url)) {
        Ok(())
    } else {
        Err(HostError::InvalidInput(format!(
            "'{}' is not an https:// address, and plugins are only downloaded over a secure connection",
            url.origin().ascii_serialization()
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn url(text: &str) -> PluginUrl {
        text.parse().unwrap()
    }

    fn error(text: &str) -> String {
        text.parse::<PluginUrl>().unwrap_err().to_string()
    }

    #[test]
    fn spellings_of_the_same_address_are_equal() {
        for text in [
            "https://github.com/you/plugin",
            "https://GitHub.com/you/plugin.git/",
            "https://github.com:443/you/plugin/",
            " https://github.com/you/plugin.git ",
        ] {
            assert_eq!(
                url(text).to_string(),
                "https://github.com/you/plugin",
                "{text}"
            );
        }
        assert_ne!(
            url("https://github.com/you/Plugin"),
            url("https://github.com/you/plugin")
        );
        assert_eq!(
            url("https://git.example.org:8443/a/b/c").to_string(),
            "https://git.example.org:8443/a/b/c"
        );
    }

    #[test]
    fn anything_but_a_plain_secure_address_is_refused() {
        assert!(error("you/plugin").contains("https://"));
        assert!(error("github.com/you/plugin").contains("https://"));
        assert!(error("http://example.com/you/plugin").contains("secure"));
        for text in [
            "http://localhost.evil.com/x",
            "file:///etc/passwd",
            "https://example.com",
            "https://example.com/.git",
            "https://example.com/a?b=c",
            "https://example.com/a?",
            "https://example.com/a#b",
            "https://example.com/a b",
            "https://",
        ] {
            error(text);
        }
        let message = error("https://user:secret@example.com/you/plugin");
        assert!(
            message.contains("password") && !message.contains("secret"),
            "{message}"
        );
        error("https://user@example.com/you/plugin");
    }

    #[test]
    fn plain_http_is_for_loopback_only() {
        for text in [
            "http://127.0.0.1:8080/x",
            "http://localhost/x",
            "http://[::1]:9/x",
        ] {
            assert_eq!(url(text).to_string(), text);
        }
        error("http://192.168.1.2/x");
    }

    #[test]
    fn known_hosts_use_their_platforms_layout() {
        for (project, latest, version) in [
            (
                "https://github.com/you/p",
                "https://github.com/you/p/releases/latest/download/f",
                "https://github.com/you/p/releases/download/1.0.0/f",
            ),
            (
                "https://gitlab.com/you/p",
                "https://gitlab.com/you/p/-/releases/permalink/latest/downloads/f",
                "https://gitlab.com/you/p/-/releases/1.0.0/downloads/f",
            ),
            (
                "https://codeberg.org/you/p",
                "https://codeberg.org/you/p/releases/download/latest/f",
                "https://codeberg.org/you/p/releases/download/1.0.0/f",
            ),
            (
                "https://gitea.com/you/p",
                "https://gitea.com/you/p/releases/download/latest/f",
                "https://gitea.com/you/p/releases/download/1.0.0/f",
            ),
        ] {
            let project = url(project);
            let platform = Platform::of_known_host(&project).unwrap();
            assert_eq!(platform.latest_file(&project, "f"), latest);
            assert_eq!(
                platform.version_file(&project, "1.0.0", "f").unwrap(),
                version
            );
        }
    }

    #[test]
    fn a_similar_host_name_is_not_a_known_host() {
        for text in [
            "https://github.com.example.org/you/p",
            "https://www.github.com/you/p",
            "https://notgitlab.com/you/p",
        ] {
            assert_eq!(Platform::of_known_host(&url(text)), None, "{text}");
        }
    }
}
