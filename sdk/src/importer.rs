use crate::{ImportError, Metadata, Options, OptionSpec, Row, TradeRow};

/// A transaction importer. Every function is a pure transformation: the
/// plugin has no filesystem, network, clock or environment access.
pub trait BankTransactionImporter {
    fn metadata() -> Metadata;

    /// Shown in the import dialog's format picker.
    fn name() -> String;

    /// Lower-case extensions without the dot, e.g. `["csv"]`.
    fn file_extensions() -> Vec<String>;

    fn options() -> Vec<OptionSpec> {
        Vec::new()
    }

    /// Confidence (0-100) that this importer reads the file, given its name
    /// and up to its first 4096 bytes. Return 0 for files that aren't yours;
    /// reserve high scores for content you positively recognise.
    fn detect(filename: &str, head: &[u8]) -> u8;

    fn parse(data: &[u8], options: &Options) -> Result<Vec<Row>, ImportError>;
}

/// A trade importer: reads a broker's statement into trades. Like
/// [`BankTransactionImporter`], every function is a pure transformation.
pub trait InvestmentTradeImporter {
    fn metadata() -> Metadata;

    /// Shown in the trade import dialog's format picker.
    fn name() -> String;

    /// Lower-case extensions without the dot, e.g. `["csv"]`.
    fn file_extensions() -> Vec<String>;

    fn options() -> Vec<OptionSpec> {
        Vec::new()
    }

    /// Confidence (0-100) that this importer reads the file, as for
    /// [`BankTransactionImporter::detect`].
    fn detect(filename: &str, head: &[u8]) -> u8;

    fn parse(data: &[u8], options: &Options) -> Result<Vec<TradeRow>, ImportError>;
}
