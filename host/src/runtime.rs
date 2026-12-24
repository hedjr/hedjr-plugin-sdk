//! Compiles and runs plugin components in a sandbox.
//!
//! Every call gets a fresh instance in a fresh store, so nothing a plugin
//! does can leak into the next call or another user's import. Guests get
//! WASI only because Rust's standard library imports it: there are no
//! preopened directories, sockets, environment variables or arguments, and
//! stdout is discarded. Stderr is captured and logged, so a plugin's panic
//! message ends up in hedjr.log.

use {
    crate::{
        is_valid_isin, HostError, HostResult, ImportOption, ImportedTradeKind, OptionKind,
        OptionValue, ParsedTrade, ParsedTransaction, PluginKind, PluginManifest, API_VERSION,
        MAX_PLUGIN_BYTES,
    },
    chrono::NaiveDate,
    log::warn,
    rust_decimal::Decimal,
    sha2::{Digest, Sha256},
    std::{
        collections::HashMap,
        str::FromStr,
        sync::{Arc, Mutex, OnceLock, Weak},
    },
    wasmtime::{
        component::{Component, Linker, ResourceTable},
        Config, Engine, Store, StoreLimits, StoreLimitsBuilder, Trap,
    },
    wasmtime_wasi::{p2::pipe::MemoryOutputPipe, WasiCtx, WasiCtxView, WasiView},
};

mod bindings {
    wasmtime::component::bindgen!({
        world: "bank-transaction-import",
        path: "../sdk/wit",
    });
}

/// The trade importer world. Generated on its own, so its copy of the shared
/// types is distinct from the transaction importer's.
mod trade_bindings {
    wasmtime::component::bindgen!({
        world: "investment-trade-import",
        path: "../sdk/wit",
    });
}

use bindings::hedjr::plugin::types as wit;
use trade_bindings::hedjr::plugin::types as trade_wit;

/// How far a plugin instance's memory may grow. A 20 MB statement is copied
/// into the guest and decoded to text, so this leaves ample headroom while
/// still stopping a guest that allocates without bound.
pub const MEMORY_LIMIT_BYTES: usize = 256 * 1024 * 1024;

/// Fuel is spent per WebAssembly instruction. Parsing a large statement
/// takes a few hundred million; a plugin still running after this many is
/// stuck, and is stopped after a few seconds rather than holding a worker
/// thread forever.
pub const PARSE_FUEL: u64 = 20_000_000_000;

/// Reading options and detection are expected to be trivial.
pub const QUICK_FUEL: u64 = 1_000_000_000;

/// How much of a file `detect` is shown.
pub const DETECT_HEAD_BYTES: usize = 4096;

const STDERR_CAPACITY: usize = 64 * 1024;

struct PluginState {
    wasi: WasiCtx,
    table: ResourceTable,
    limits: StoreLimits,
}

impl WasiView for PluginState {
    fn ctx(&mut self) -> WasiCtxView<'_> {
        WasiCtxView {
            ctx: &mut self.wasi,
            table: &mut self.table,
        }
    }
}

pub struct PluginRuntime {
    engine: Engine,
    linker: Linker<PluginState>,
    parse_fuel: u64,
    /// Compiled plugins still in use, by file hash. Every install of the same
    /// file shares one, whatever its manifest says.
    compiled: Mutex<HashMap<String, Weak<CompiledPlugin>>>,
}

/// A compiled plugin, pre-linked against the world it implements.
enum Pre {
    Transactions(bindings::BankTransactionImportPre<PluginState>),
    Trades(trade_bindings::InvestmentTradeImportPre<PluginState>),
}

/// The code of a plugin, ready to be instantiated. Static information
/// (extensions, options) is read once, when it is compiled.
pub struct CompiledPlugin {
    pub sha256: String,
    pub kind: PluginKind,
    pub extensions: Vec<String>,
    pub options: Vec<ImportOption>,
    pre: Pre,
}

/// A plugin whose file matches its manifest. The manifest is the only source
/// of its id, name, version and other details.
#[derive(Clone)]
pub struct LoadedPlugin {
    pub manifest: PluginManifest,
    pub code: Arc<CompiledPlugin>,
}

impl std::fmt::Debug for LoadedPlugin {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LoadedPlugin")
            .field("id", &self.manifest.id)
            .field("version", &self.manifest.version)
            .field("kind", &self.code.kind)
            .field("sha256", &self.code.sha256)
            .finish()
    }
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{:02x}", b))
        .collect()
}

impl PluginRuntime {
    pub fn new() -> HostResult<Self> {
        Self::with_parse_fuel(PARSE_FUEL)
    }

    /// A runtime whose parse calls stop after `parse_fuel`. Tests use a small
    /// budget so a spinning plugin is stopped in milliseconds.
    pub fn with_parse_fuel(parse_fuel: u64) -> HostResult<Self> {
        let mut config = Config::new();
        config.wasm_component_model(true);
        config.consume_fuel(true);
        let engine = Engine::new(&config)
            .map_err(|e| HostError::PluginError(format!("could not start plugin runtime: {e}")))?;

        let mut linker = Linker::new(&engine);
        // Rust 1.100 and newer compile `std::process::exit` in a plugin into the
        // `exit-with-code` import, which wasmtime keeps behind this switch. Left
        // off, every plugin built with a current toolchain fails to load. A
        // plugin that does call it still only ends its own call, as `exit` does.
        let mut options = wasmtime_wasi::p2::bindings::sync::LinkOptions::default();
        options.cli_exit_with_code(true);
        wasmtime_wasi::p2::add_to_linker_with_options_sync(&mut linker, &options)
            .map_err(|e| HostError::PluginError(format!("could not start plugin runtime: {e}")))?;

        Ok(PluginRuntime {
            engine,
            linker,
            parse_fuel,
            compiled: Mutex::default(),
        })
    }

    /// The process-wide runtime. Compiled plugins are tied to the engine that
    /// compiled them, so everything outside tests shares this one.
    pub fn global() -> HostResult<Arc<PluginRuntime>> {
        static RUNTIME: OnceLock<Result<Arc<PluginRuntime>, String>> = OnceLock::new();
        RUNTIME
            .get_or_init(|| {
                PluginRuntime::new()
                    .map(Arc::new)
                    .map_err(|e| e.to_string())
            })
            .clone()
            .map_err(HostError::PluginError)
    }

    /// Checks a `plugin.wasm` against its manifest and loads it. Everything
    /// that runs a plugin gets it from here, so no check can be skipped: the
    /// api and the size first, then the hash, and only then is the file
    /// compiled and its kind compared.
    pub fn load(&self, manifest: &PluginManifest, bytes: &[u8]) -> HostResult<LoadedPlugin> {
        manifest.check_api(API_VERSION)?;
        check_size(bytes)?;
        let sha256 = sha256_hex(bytes);
        if sha256 != manifest.sha256 {
            return Err(HostError::InvalidInput(format!(
                "the plugin file of '{}' {} doesn't match its manifest: its sha256 is {sha256}, \
                 but the manifest says {}",
                manifest.id, manifest.version, manifest.sha256
            )));
        }
        let code = self.compile_as(&manifest.id, sha256, bytes)?;
        if code.kind != manifest.kind {
            return Err(HostError::InvalidInput(format!(
                "the manifest of '{}' says it imports {}, but the plugin imports {}",
                manifest.id, manifest.kind, code.kind
            )));
        }
        Ok(LoadedPlugin {
            manifest: manifest.clone(),
            code,
        })
    }

    /// Compiles a plugin that has no manifest yet, in order to write one.
    pub fn compile(&self, bytes: &[u8]) -> HostResult<Arc<CompiledPlugin>> {
        check_size(bytes)?;
        self.compile_as("<new plugin>", sha256_hex(bytes), bytes)
    }

    fn compile_as(
        &self,
        plugin_id: &str,
        sha256: String,
        bytes: &[u8],
    ) -> HostResult<Arc<CompiledPlugin>> {
        let known = self.compiled.lock().unwrap().get(&sha256).cloned();
        if let Some(code) = known.and_then(|code| code.upgrade()) {
            return Ok(code);
        }
        let code = Arc::new(self.compile_component(plugin_id, sha256, bytes)?);
        let mut compiled = self.compiled.lock().unwrap();
        // Another thread may have compiled the same file in the meantime.
        if let Some(first) = compiled.get(&code.sha256).and_then(|code| code.upgrade()) {
            return Ok(first);
        }
        compiled.retain(|_, code| code.strong_count() > 0);
        compiled.insert(code.sha256.clone(), Arc::downgrade(&code));
        Ok(code)
    }

    /// Compiles `bytes`, checks that it is a component implementing one of
    /// the importer worlds with no imports beyond WASI, and reads its static
    /// information.
    fn compile_component(
        &self,
        plugin_id: &str,
        sha256: String,
        bytes: &[u8],
    ) -> HostResult<CompiledPlugin> {
        let component = Component::new(&self.engine, bytes)
            .map_err(|e| HostError::PluginError(format!("not a valid plugin component: {e:#}")))?;
        let instance_pre = self.linker.instantiate_pre(&component).map_err(|e| {
            HostError::PluginError(format!(
                "plugin needs host capabilities hedjr does not provide: {e:#}"
            ))
        })?;
        let pre = match bindings::BankTransactionImportPre::new(instance_pre.clone()) {
            Ok(pre) => Pre::Transactions(pre),
            Err(transactions_error) => {
                match trade_bindings::InvestmentTradeImportPre::new(instance_pre) {
                    Ok(pre) => Pre::Trades(pre),
                    Err(trades_error) => {
                        return Err(HostError::PluginError(format!(
                            "plugin implements neither the hedjr:plugin importer nor the trade \
                         importer interface (api 0.1): {transactions_error:#}; {trades_error:#}"
                        )))
                    }
                }
            }
        };

        let (extensions, options) = match &pre {
            Pre::Transactions(pre) => self.call(plugin_id, QUICK_FUEL, |store| {
                let instance = pre.instantiate(&mut *store)?;
                let importer = instance.hedjr_plugin_bank_transaction_importer();
                let extensions = importer.call_file_extensions(&mut *store)?;
                let options = importer.call_options(&mut *store)?;
                Ok((
                    extensions,
                    options.into_iter().map(import_option).collect::<Vec<_>>(),
                ))
            })?,
            Pre::Trades(pre) => self.call(plugin_id, QUICK_FUEL, |store| {
                let instance = pre.instantiate(&mut *store)?;
                let importer = instance.hedjr_plugin_investment_trade_importer();
                let extensions = importer.call_file_extensions(&mut *store)?;
                let options = importer.call_options(&mut *store)?;
                Ok((
                    extensions,
                    options
                        .into_iter()
                        .map(trade_import_option)
                        .collect::<Vec<_>>(),
                ))
            })?,
        };

        Ok(CompiledPlugin {
            sha256,
            kind: match pre {
                Pre::Transactions(_) => PluginKind::Transactions,
                Pre::Trades(_) => PluginKind::Trades,
            },
            extensions: extensions
                .into_iter()
                .map(|e| e.trim_start_matches('.').to_ascii_lowercase())
                .collect(),
            options,
            pre,
        })
    }

    /// The plugin's confidence (0-100) that it reads this file. A plugin that
    /// fails here is logged and treated as not recognising the file, so one
    /// broken plugin can't stop auto-detection for every other format.
    pub fn detect(&self, plugin: &LoadedPlugin, filename: &str, data: &[u8]) -> u8 {
        let head = &data[..data.len().min(DETECT_HEAD_BYTES)];
        let id = &plugin.manifest.id;
        let score = match &plugin.code.pre {
            Pre::Transactions(pre) => self.call(id, QUICK_FUEL, |store| {
                let instance = pre.instantiate(&mut *store)?;
                instance
                    .hedjr_plugin_bank_transaction_importer()
                    .call_detect(&mut *store, filename, head)
            }),
            Pre::Trades(pre) => self.call(id, QUICK_FUEL, |store| {
                let instance = pre.instantiate(&mut *store)?;
                instance
                    .hedjr_plugin_investment_trade_importer()
                    .call_detect(&mut *store, filename, head)
            }),
        };
        match score {
            Ok(score) => score.min(100),
            Err(e) => {
                warn!("Plugin '{}' failed to detect '{}': {e}", id, filename);
                0
            }
        }
    }

    pub fn parse(
        &self,
        plugin: &LoadedPlugin,
        data: &[u8],
        options: &[OptionValue],
    ) -> HostResult<Vec<ParsedTransaction>> {
        let Pre::Transactions(pre) = &plugin.code.pre else {
            return Err(HostError::InvalidInput(format!(
                "'{}' imports trades, not transactions",
                plugin.manifest.name
            )));
        };
        let options: Vec<wit::OptionValue> = options
            .iter()
            .map(|o| wit::OptionValue {
                key: o.key.clone(),
                value: o.value.clone(),
            })
            .collect();

        let rows = self.call(&plugin.manifest.id, self.parse_fuel, |store| {
            let instance = pre.instantiate(&mut *store)?;
            instance
                .hedjr_plugin_bank_transaction_importer()
                .call_parse(&mut *store, data, &options)
        })?;

        match rows {
            Ok(rows) => rows
                .into_iter()
                .map(|row| parsed_transaction(&plugin.manifest.id, row))
                .collect(),
            Err(wit::ImportError::InvalidFormat(message))
            | Err(wit::ImportError::Unsupported(message)) => Err(HostError::ParserError(message)),
        }
    }

    pub fn parse_trades(
        &self,
        plugin: &LoadedPlugin,
        data: &[u8],
        options: &[OptionValue],
    ) -> HostResult<Vec<ParsedTrade>> {
        let Pre::Trades(pre) = &plugin.code.pre else {
            return Err(HostError::InvalidInput(format!(
                "'{}' imports transactions, not trades",
                plugin.manifest.name
            )));
        };
        let options: Vec<trade_wit::OptionValue> = options
            .iter()
            .map(|o| trade_wit::OptionValue {
                key: o.key.clone(),
                value: o.value.clone(),
            })
            .collect();

        let rows = self.call(&plugin.manifest.id, self.parse_fuel, |store| {
            let instance = pre.instantiate(&mut *store)?;
            instance
                .hedjr_plugin_investment_trade_importer()
                .call_parse(&mut *store, data, &options)
        })?;

        match rows {
            Ok(rows) => rows
                .into_iter()
                .map(|row| parsed_trade(&plugin.manifest.id, row))
                .collect(),
            Err(trade_wit::ImportError::InvalidFormat(message))
            | Err(trade_wit::ImportError::Unsupported(message)) => {
                Err(HostError::ParserError(message))
            }
        }
    }

    /// Runs `f` against a fresh store, which it instantiates the plugin in.
    fn call<R>(
        &self,
        plugin_id: &str,
        fuel: u64,
        f: impl FnOnce(&mut Store<PluginState>) -> wasmtime::Result<R>,
    ) -> HostResult<R> {
        let stderr = MemoryOutputPipe::new(STDERR_CAPACITY);
        let wasi = WasiCtx::builder().stderr(stderr.clone()).build();
        let limits = StoreLimitsBuilder::new()
            .memory_size(MEMORY_LIMIT_BYTES)
            .trap_on_grow_failure(true)
            .build();
        let mut store = Store::new(
            &self.engine,
            PluginState {
                wasi,
                table: ResourceTable::new(),
                limits,
            },
        );
        store.limiter(|state| &mut state.limits);
        store
            .set_fuel(fuel)
            .map_err(|e| HostError::PluginError(format!("could not run plugin: {e}")))?;

        let result = f(&mut store);

        let output = stderr.contents();
        if !output.is_empty() {
            warn!(
                "Plugin '{}' wrote to stderr: {}",
                plugin_id,
                String::from_utf8_lossy(&output).trim_end()
            );
        }

        result.map_err(|e| describe_failure(plugin_id, e))
    }
}

fn check_size(bytes: &[u8]) -> HostResult<()> {
    if bytes.len() > MAX_PLUGIN_BYTES {
        return Err(HostError::InvalidInput(format!(
            "the plugin file is larger than the {} MB limit",
            MAX_PLUGIN_BYTES / (1024 * 1024)
        )));
    }
    Ok(())
}

fn describe_failure(plugin_id: &str, error: wasmtime::Error) -> HostError {
    let message = match error.downcast_ref::<Trap>() {
        Some(Trap::OutOfFuel) => "ran for too long and was stopped".to_string(),
        Some(Trap::UnreachableCodeReached) => "crashed".to_string(),
        Some(trap) => format!("crashed ({trap})"),
        None if format!("{error:#}").contains("memory") => {
            "used too much memory and was stopped".to_string()
        }
        None => format!("failed: {error:#}"),
    };
    HostError::PluginError(format!("plugin '{plugin_id}' {message}"))
}

fn trade_import_option(option: trade_wit::OptionSpec) -> ImportOption {
    ImportOption {
        key: option.key,
        label: option.label,
        kind: match option.kind {
            trade_wit::OptionKind::Text => OptionKind::Text,
            trade_wit::OptionKind::Boolean => OptionKind::Boolean,
            trade_wit::OptionKind::Select(choices) => OptionKind::Select { choices },
        },
        default_value: option.default_value,
        help: option.help,
    }
}

fn import_option(option: wit::OptionSpec) -> ImportOption {
    ImportOption {
        key: option.key,
        label: option.label,
        kind: match option.kind {
            wit::OptionKind::Text => OptionKind::Text,
            wit::OptionKind::Boolean => OptionKind::Boolean,
            wit::OptionKind::Select(choices) => OptionKind::Select { choices },
        },
        default_value: option.default_value,
        help: option.help,
    }
}

/// Plugins are untrusted, so every row is validated rather than assumed to
/// honour the contract.
fn parsed_transaction(
    plugin_id: &str,
    row: wit::ParsedTransaction,
) -> HostResult<ParsedTransaction> {
    let date = plugin_date(plugin_id, &row.date)?;
    let total = Decimal::from_str(&row.amount).map_err(|_| {
        HostError::ParserError(format!(
            "plugin '{plugin_id}' returned an invalid amount '{}'",
            row.amount
        ))
    })?;
    Ok(ParsedTransaction {
        date,
        payee_name: row.payee,
        memo: row.memo,
        total,
    })
}

fn plugin_date(plugin_id: &str, date: &str) -> HostResult<NaiveDate> {
    // Exactly YYYY-MM-DD: chrono's %Y alone also accepts signed years of any
    // length, such as "+262142-12-31".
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
        .ok_or_else(|| {
            HostError::ParserError(format!(
                "plugin '{plugin_id}' returned an invalid date '{date}'"
            ))
        })
}

/// An unsigned decimal from a plugin, or a parser error naming the field.
fn plugin_decimal(plugin_id: &str, field: &str, value: &str) -> HostResult<Decimal> {
    match Decimal::from_str(value.trim()) {
        Ok(d) if !d.is_sign_negative() => Ok(d),
        _ => Err(HostError::ParserError(format!(
            "plugin '{plugin_id}' returned an invalid {field} '{value}'"
        ))),
    }
}

/// Validates a trade row as strictly as a transaction row: plugins are
/// untrusted.
fn parsed_trade(plugin_id: &str, row: trade_wit::ParsedTrade) -> HostResult<ParsedTrade> {
    let date = plugin_date(plugin_id, &row.date)?;
    let security_name = row.security_name.trim().to_string();
    if security_name.is_empty() {
        return Err(HostError::ParserError(format!(
            "plugin '{plugin_id}' returned a trade on {date} without a security name"
        )));
    }
    let isin = row
        .isin
        .map(|i| i.trim().to_uppercase())
        .filter(|i| !i.is_empty());
    if let Some(isin) = &isin {
        if !is_valid_isin(isin) {
            return Err(HostError::ParserError(format!(
                "plugin '{plugin_id}' returned an invalid ISIN '{isin}'"
            )));
        }
    }
    let optional = |field: &str, value: Option<String>| {
        value
            .filter(|v| !v.trim().is_empty())
            .map(|v| plugin_decimal(plugin_id, field, &v))
            .transpose()
    };
    Ok(ParsedTrade {
        date,
        kind: match row.kind {
            trade_wit::TradeKind::Buy => ImportedTradeKind::Buy,
            trade_wit::TradeKind::Sell => ImportedTradeKind::Sell,
            trade_wit::TradeKind::Dividend => ImportedTradeKind::Dividend,
            trade_wit::TradeKind::ReinvestedDividend => ImportedTradeKind::ReinvestedDividend,
            trade_wit::TradeKind::SharesIn => ImportedTradeKind::SharesIn,
            trade_wit::TradeKind::SharesOut => ImportedTradeKind::SharesOut,
        },
        isin,
        symbol: row
            .symbol
            .map(|s| s.trim().to_uppercase())
            .filter(|s| !s.is_empty()),
        security_name,
        quantity: plugin_decimal(plugin_id, "quantity", &row.quantity)?,
        price: optional("price", row.price)?,
        amount: plugin_decimal(plugin_id, "amount", &row.amount)?,
        fee: optional("fee", row.fee)?,
        external_id: row.external_id.filter(|e| !e.trim().is_empty()),
    })
}
