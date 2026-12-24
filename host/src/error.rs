/// Why a plugin couldn't be loaded, run or downloaded. hedjr converts each
/// variant to its own error of the same name, so the messages must match.
#[derive(thiserror::Error, Debug)]
pub enum HostError {
    #[error("invalid input: {}", .0)]
    InvalidInput(String),

    #[error("parsing failed: {}", .0)]
    ParserError(String),

    #[error("external API error: {0}")]
    ExternalApiError(String),

    #[error("{0}")]
    PluginError(String),
}

pub type HostResult<T> = Result<T, HostError>;
