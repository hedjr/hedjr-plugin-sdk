//! Compiles and runs plugin components in a sandbox.
//!
//! Every call gets a fresh instance in a fresh store, so nothing a plugin
//! does can leak into the next call or another user's import. Guests get
//! WASI only because Rust's standard library imports it: there are no
//! preopened directories, sockets, environment variables or arguments, and
//! stdout is discarded. Stderr is captured and logged, so a plugin's panic
//! message ends up in hedjr.log.
//!
//! Notification and price plugins get one more function, which asks hedjr to make
//! a web request. The rules for those are in `network.rs`.

use {
    crate::{
        is_valid_isin,
        network::{self, Access, AllowedServer},
        prices, HostError, HostResult, ImportOption, ImportedTradeKind, Listing, Message,
        OptionKind, OptionValue, ParsedTrade, ParsedTransaction, PluginKind, PluginManifest,
        PriceHistory, Priority, SettingType, API_VERSION, MAX_PLUGIN_BYTES,
    },
    chrono::NaiveDate,
    log::warn,
    rust_decimal::Decimal,
    sha2::{Digest, Sha256},
    std::{
        collections::HashMap,
        str::FromStr,
        sync::{Arc, Mutex, OnceLock, Weak},
        time::Duration,
    },
    wasmtime::{
        component::{Component, HasData, HasSelf, Linker, Resource, ResourceTable},
        Config, Engine, Store, StoreLimits, StoreLimitsBuilder, Trap,
    },
    wasmtime_wasi::{
        clocks::{WasiClocksCtxView, WasiClocksView},
        p2::{bindings::clocks::monotonic_clock, pipe::MemoryOutputPipe, DynPollable},
        WasiCtx, WasiCtxView, WasiView,
    },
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

/// The notification world, which imports `http`.
mod notification_bindings {
    wasmtime::component::bindgen!({
        world: "notification-delivery",
        path: "../sdk/wit",
    });
}

/// The price world. Its copy of `http` isn't used: an import is found by its name,
/// and the notification world's is the same.
mod price_bindings {
    wasmtime::component::bindgen!({
        world: "investment-prices",
        path: "../sdk/wit",
        with: { "hedjr:plugin/http": super::notification_bindings::hedjr::plugin::http },
    });
}

use bindings::hedjr::plugin::types as wit;
use notification_bindings::{
    exports::hedjr::plugin::notifier as notifier_wit, hedjr::plugin::http as http_wit,
};
use price_bindings::exports::hedjr::plugin::price_source as price_wit;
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

/// The longest error of a plugin with network access that is kept, in characters.
const MAX_ERROR_CHARS: usize = 300;

const STDERR_CAPACITY: usize = 64 * 1024;

struct PluginState {
    wasi: WasiCtx,
    table: ResourceTable,
    limits: StoreLimits,
    /// What a plugin may connect to during this call.
    access: Option<Access>,
}

impl WasiView for PluginState {
    fn ctx(&mut self) -> WasiCtxView<'_> {
        WasiCtxView {
            ctx: &mut self.wasi,
            table: &mut self.table,
        }
    }
}

impl http_wit::Host for PluginState {
    fn send(
        &mut self,
        request: http_wit::Request,
    ) -> Result<http_wit::Response, http_wit::HttpError> {
        let Some(access) = &mut self.access else {
            return Err(http_wit::HttpError::Refused(
                "web requests can only be made while hedjr uses the plugin".to_string(),
            ));
        };
        let request = network::Request {
            method: match request.method {
                http_wit::Method::Get => reqwest::Method::GET,
                http_wit::Method::Post => reqwest::Method::POST,
                http_wit::Method::Put => reqwest::Method::PUT,
                http_wit::Method::Patch => reqwest::Method::PATCH,
                http_wit::Method::Delete => reqwest::Method::DELETE,
            },
            url: request.url,
            headers: request.headers,
            body: request.body,
        };
        match access.send(request) {
            Ok(response) => Ok(http_wit::Response {
                status: response.status,
                headers: response.headers,
                body: response.body,
            }),
            Err(network::RequestError::Refused(reason)) => {
                Err(http_wit::HttpError::Refused(reason))
            }
            Err(network::RequestError::Failed(reason)) => Err(http_wit::HttpError::Failed(reason)),
            Err(network::RequestError::TimedOut) => Err(http_wit::HttpError::TimedOut),
        }
    }
}

/// The clock of a plugin with network access. Sleeping doesn't use instructions, so
/// without this a plugin could sleep past its time limit.
struct LimitedClock<'a> {
    clocks: WasiClocksCtxView<'a>,
    longest_sleep: Duration,
}

struct LimitedClocks;

impl HasData for LimitedClocks {
    type Data<'a> = LimitedClock<'a>;
}

impl LimitedClock<'_> {
    fn limit(&self, nanoseconds: u64) -> u64 {
        nanoseconds.min(u64::try_from(self.longest_sleep.as_nanos()).unwrap_or(u64::MAX))
    }
}

impl monotonic_clock::Host for LimitedClock<'_> {
    fn now(&mut self) -> wasmtime::Result<u64> {
        self.clocks.now()
    }

    fn resolution(&mut self) -> wasmtime::Result<u64> {
        self.clocks.resolution()
    }

    fn subscribe_instant(&mut self, when: u64) -> wasmtime::Result<Resource<DynPollable>> {
        let duration = when.saturating_sub(self.clocks.now()?);
        self.subscribe_duration(duration)
    }

    fn subscribe_duration(&mut self, duration: u64) -> wasmtime::Result<Resource<DynPollable>> {
        let duration = self.limit(duration);
        self.clocks.subscribe_duration(duration)
    }
}

/// Why a notification plugin couldn't send a message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotifyError {
    /// For the user, without the plugin's secrets.
    pub message: String,
    /// Whether the service or the plugin took too long, so that trying it again
    /// straight away would only wait as long again.
    pub timed_out: bool,
}

impl std::fmt::Display for NotifyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for NotifyError {}

/// Why a price plugin has no answer. The text is for the user, without the
/// plugin's secrets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PriceError {
    /// Only what was asked for has a problem.
    Listing(String),
    /// The source can't be used now, or took too long, so asking it for
    /// something else has no use either.
    Unavailable(String),
}

impl std::fmt::Display for PriceError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (PriceError::Listing(message) | PriceError::Unavailable(message)) = self;
        f.write_str(message)
    }
}

impl std::error::Error for PriceError {}

/// What a plugin with network access gets for one call, worked out from its
/// manifest and what the user filled in.
struct Prepared {
    access: Access,
    secrets: Vec<String>,
    /// By key, without those that have no value.
    settings: Vec<(String, String)>,
}

pub struct PluginRuntime {
    engine: Engine,
    linker: Linker<PluginState>,
    /// The same, and `http`. Only for plugins with network access.
    network_linker: Linker<PluginState>,
    parse_fuel: u64,
    network_time: Duration,
    /// Compiled plugins still in use, by file hash. Every install of the same
    /// file shares one, whatever its manifest says.
    compiled: Mutex<HashMap<String, Weak<CompiledPlugin>>>,
}

/// A compiled plugin, pre-linked against the world it implements.
enum Pre {
    Transactions(bindings::BankTransactionImportPre<PluginState>),
    Trades(trade_bindings::InvestmentTradeImportPre<PluginState>),
    Notifications(notification_bindings::NotificationDeliveryPre<PluginState>),
    Prices(price_bindings::InvestmentPricesPre<PluginState>),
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

        let failed = |e: wasmtime::Error| {
            HostError::PluginError(format!("could not start plugin runtime: {e}"))
        };
        let mut linker = Linker::new(&engine);
        // Rust 1.100 and newer compile `std::process::exit` in a plugin into the
        // `exit-with-code` import, which wasmtime keeps behind this switch. Left
        // off, every plugin built with a current toolchain fails to load. A
        // plugin that does call it still only ends its own call, as `exit` does.
        let mut options = wasmtime_wasi::p2::bindings::sync::LinkOptions::default();
        options.cli_exit_with_code(true);
        wasmtime_wasi::p2::add_to_linker_with_options_sync(&mut linker, &options)
            .map_err(failed)?;

        let mut network_linker = linker.clone();
        http_wit::add_to_linker::<_, HasSelf<_>>(&mut network_linker, |state| state)
            .map_err(failed)?;
        network_linker.allow_shadowing(true);
        monotonic_clock::add_to_linker::<_, LimitedClocks>(
            &mut network_linker,
            |state: &mut PluginState| LimitedClock {
                longest_sleep: state
                    .access
                    .as_ref()
                    .map(Access::remaining)
                    .unwrap_or_default(),
                clocks: state.clocks(),
            },
        )
        .map_err(failed)?;
        network_linker.allow_shadowing(false);

        Ok(PluginRuntime {
            engine,
            linker,
            network_linker,
            parse_fuel,
            network_time: network::TOTAL_TIME,
            compiled: Mutex::default(),
        })
    }

    /// This runtime with less time for a call that uses the network, so that a
    /// test doesn't have to wait for all of it.
    pub fn with_network_time(self, network_time: Duration) -> Self {
        PluginRuntime {
            network_time,
            ..self
        }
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
                "the manifest of '{}' says it {}, but the plugin {}",
                manifest.id,
                manifest.kind.does(),
                code.kind.does()
            )));
        }
        // Also for a manifest that was made here instead of read.
        manifest.check_settings()?;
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
    /// the worlds with no imports beyond WASI, or `http` for a notification or
    /// price plugin, and reads an importer's static information.
    fn compile_component(
        &self,
        plugin_id: &str,
        sha256: String,
        bytes: &[u8],
    ) -> HostResult<CompiledPlugin> {
        let component = Component::new(&self.engine, bytes)
            .map_err(|e| HostError::PluginError(format!("not a valid plugin component: {e:#}")))?;
        let unsupported = |e: wasmtime::Error| {
            HostError::PluginError(format!(
                "plugin needs host capabilities hedjr does not provide: {e:#}"
            ))
        };
        let with_network = self
            .network_linker
            .instantiate_pre(&component)
            .map_err(unsupported)?;
        let notifier = notification_bindings::NotificationDeliveryPre::new(with_network.clone());
        let pre = match (
            notifier,
            price_bindings::InvestmentPricesPre::new(with_network),
        ) {
            (Ok(pre), _) => Pre::Notifications(pre),
            (_, Ok(pre)) => Pre::Prices(pre),
            (Err(notifications_error), Err(prices_error)) => {
                // Only this linker is ever used for an importer.
                let instance_pre = self.linker.instantiate_pre(&component).map_err(|e| {
                    HostError::PluginError(format!(
                        "plugin wants to make web requests, which only a notification plugin or a \
                         price plugin can do: {e:#}"
                    ))
                })?;
                match bindings::BankTransactionImportPre::new(instance_pre.clone()) {
                    Ok(pre) => Pre::Transactions(pre),
                    Err(transactions_error) => {
                        match trade_bindings::InvestmentTradeImportPre::new(instance_pre) {
                            Ok(pre) => Pre::Trades(pre),
                            Err(trades_error) => {
                                return Err(HostError::PluginError(format!(
                                    "plugin implements none of the hedjr:plugin interfaces \
                                     (api {API_VERSION}): {transactions_error:#}; \
                                     {trades_error:#}; {notifications_error:#}; {prices_error:#}"
                                )))
                            }
                        }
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
            Pre::Notifications(_) | Pre::Prices(_) => (Vec::new(), Vec::new()),
        };

        Ok(CompiledPlugin {
            sha256,
            kind: match pre {
                Pre::Transactions(_) => PluginKind::Transactions,
                Pre::Trades(_) => PluginKind::Trades,
                Pre::Notifications(_) => PluginKind::Notifications,
                Pre::Prices(_) => PluginKind::Prices,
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
            Pre::Notifications(_) | Pre::Prices(_) => return 0,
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
                "'{}' {}, not transactions",
                plugin.manifest.name,
                plugin.code.kind.does()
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
                "'{}' {}, not trades",
                plugin.manifest.name,
                plugin.code.kind.does()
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

    /// Works out what a plugin with network access can connect to and gets.
    /// `values` has what the user filled in, by the setting's key; an empty value
    /// gets the default.
    fn prepare(
        &self,
        plugin: &LoadedPlugin,
        values: &HashMap<String, String>,
    ) -> HostResult<Prepared> {
        let mut servers = Vec::new();
        let mut secrets = Vec::new();
        let mut settings = Vec::new();
        for setting in &plugin.manifest.settings {
            let entered = values
                .get(&setting.key)
                .filter(|value| setting.is_editable() && !value.trim().is_empty());
            let Some(value) = entered.or(setting.default.as_ref()) else {
                continue;
            };
            match setting.kind {
                SettingType::Text => {}
                SettingType::Secret => secrets.push(value.clone()),
                SettingType::Server => {
                    let label = setting.label.as_deref().unwrap_or(&setting.key);
                    servers.push(AllowedServer {
                        url: crate::check_user_server(label, value)?,
                        from_manifest: entered.is_none(),
                    });
                }
            }
            settings.push((setting.key.clone(), value.clone()));
        }
        // A secret that contains another one is replaced first.
        secrets.sort_by_key(|secret| std::cmp::Reverse(secret.len()));
        Ok(Prepared {
            access: Access::new(servers, self.network_time),
            secrets,
            settings,
        })
    }

    /// Sends one message with a notification plugin. `values` has what the user
    /// filled in, by the setting's key; an empty value gets the default. What
    /// the plugin can connect to follows from those and its manifest, but
    /// whether the user agreed to that has to be checked before.
    ///
    /// This blocks, for up to 30 seconds.
    pub fn notify(
        &self,
        plugin: &LoadedPlugin,
        message: &Message,
        values: &HashMap<String, String>,
    ) -> Result<(), NotifyError> {
        let id = &plugin.manifest.id;
        let refuse = |message: String| NotifyError {
            message,
            timed_out: false,
        };
        let Pre::Notifications(pre) = &plugin.code.pre else {
            return Err(refuse(format!(
                "'{}' {}, so it can't send notifications",
                plugin.manifest.name,
                plugin.code.kind.does()
            )));
        };

        let Prepared {
            access,
            secrets,
            settings,
        } = self
            .prepare(plugin, values)
            .map_err(|e| refuse(e.to_string()))?;
        let settings: Vec<_> = settings
            .into_iter()
            .map(|(key, value)| notifier_wit::SettingValue { key, value })
            .collect();

        let message = notifier_wit::Message {
            title: message.title.clone(),
            text: message.text.clone(),
            label: message.label.clone(),
            emoji: message.emoji.clone(),
            priority: match message.priority {
                Priority::Low => notifier_wit::Priority::Low,
                Priority::Normal => notifier_wit::Priority::Normal,
                Priority::High => notifier_wit::Priority::High,
            },
        };
        let fuel = self.parse_fuel.min(QUICK_FUEL);
        let (result, access) = self.call_with(id, fuel, Some(access), &secrets, |store| {
            let instance = pre.instantiate(&mut *store)?;
            instance
                .hedjr_plugin_notifier()
                .call_send(&mut *store, &message, &settings)
        });
        let reason = match result {
            Ok(Ok(())) => return Ok(()),
            Ok(Err(reason)) => reason_or_default(reason),
            Err(e) => e.to_string(),
        };
        Err(NotifyError {
            message: error_text(&reason, &secrets),
            timed_out: access.is_some_and(|access| access.timed_out()),
        })
    }

    /// Listings that match a name, ticker or ISIN. `values` is as for
    /// [`Self::notify`], and so is what has to be checked before.
    ///
    /// This blocks, for up to 30 seconds.
    pub fn search_listings(
        &self,
        plugin: &LoadedPlugin,
        query: &str,
        values: &HashMap<String, String>,
    ) -> Result<Vec<Listing>, PriceError> {
        self.call_prices(
            plugin,
            values,
            |pre, store, settings| {
                let instance = pre.instantiate(&mut *store)?;
                instance
                    .hedjr_plugin_price_source()
                    .call_search(&mut *store, query, settings)
            },
            |listings, _| {
                let listings = listings
                    .into_iter()
                    .map(|listing| {
                        let checked = Listing {
                            id: listing.id,
                            symbol: listing.symbol,
                            name: listing.name,
                            exchange: listing.exchange,
                            security_type: listing.security_type,
                            currency: listing.currency,
                            last_price: None,
                        };
                        (checked, listing.last_price)
                    })
                    .collect();
                prices::check_listings(listings)
            },
        )
    }

    /// The closing prices of a listing from `start` up to and including `end`,
    /// which is never after today. Impossible ones are left out. Whether they're
    /// in the right currency is up to the caller.
    ///
    /// This blocks, for up to 30 seconds.
    pub fn price_history(
        &self,
        plugin: &LoadedPlugin,
        listing: &str,
        start: NaiveDate,
        end: NaiveDate,
        values: &HashMap<String, String>,
    ) -> Result<PriceHistory, PriceError> {
        let (first, last) = (start.to_string(), end.to_string());
        self.call_prices(
            plugin,
            values,
            |pre, store, settings| {
                let instance = pre.instantiate(&mut *store)?;
                instance.hedjr_plugin_price_source().call_history(
                    &mut *store,
                    listing,
                    &first,
                    &last,
                    settings,
                )
            },
            |history, secrets| {
                let prices = history
                    .prices
                    .into_iter()
                    .map(|daily| (daily.date, daily.price))
                    .collect();
                let (history, dropped) =
                    prices::check_history(&history.currency, prices, start, end)?;
                if let Some(first) = dropped.first() {
                    warn!(
                        "Dropped {} price(s) of plugin '{}', such as {}",
                        dropped.len(),
                        plugin.manifest.id,
                        error_text(first, secrets)
                    );
                }
                Ok(history)
            },
        )
    }

    /// Runs one function of a price plugin, and then `check` on its answer.
    fn call_prices<R, T>(
        &self,
        plugin: &LoadedPlugin,
        values: &HashMap<String, String>,
        call: impl FnOnce(
            &price_bindings::InvestmentPricesPre<PluginState>,
            &mut Store<PluginState>,
            &[price_wit::SettingValue],
        ) -> wasmtime::Result<Result<R, price_wit::PriceError>>,
        check: impl FnOnce(R, &[String]) -> Result<T, String>,
    ) -> Result<T, PriceError> {
        let Pre::Prices(pre) = &plugin.code.pre else {
            return Err(PriceError::Unavailable(format!(
                "'{}' {}, so it can't fetch prices",
                plugin.manifest.name,
                plugin.code.kind.does()
            )));
        };
        let Prepared {
            access,
            secrets,
            settings,
        } = self
            .prepare(plugin, values)
            .map_err(|e| PriceError::Unavailable(e.to_string()))?;
        let settings: Vec<_> = settings
            .into_iter()
            .map(|(key, value)| price_wit::SettingValue { key, value })
            .collect();

        let (result, access) = self.call_with(
            &plugin.manifest.id,
            self.parse_fuel,
            Some(access),
            &secrets,
            |store| call(pre, store, &settings),
        );
        let (reason, unavailable) = match result {
            Ok(Ok(answer)) => match check(answer, &secrets) {
                Ok(checked) => return Ok(checked),
                Err(reason) => (reason, false),
            },
            Ok(Err(price_wit::PriceError::Listing(reason))) => (reason, false),
            Ok(Err(price_wit::PriceError::Unavailable(reason))) => (reason, true),
            Err(e) => (e.to_string(), false),
        };
        let message = error_text(&reason_or_default(reason), &secrets);
        if unavailable || access.is_some_and(|access| access.timed_out()) {
            Err(PriceError::Unavailable(message))
        } else {
            Err(PriceError::Listing(message))
        }
    }

    /// Runs `f` against a fresh store, which it instantiates the plugin in.
    fn call<R>(
        &self,
        plugin_id: &str,
        fuel: u64,
        f: impl FnOnce(&mut Store<PluginState>) -> wasmtime::Result<R>,
    ) -> HostResult<R> {
        self.call_with(plugin_id, fuel, None, &[], f).0
    }

    /// As [`Self::call`], with access to the network, which is given back
    /// afterwards. None of the `secrets` are logged.
    fn call_with<R>(
        &self,
        plugin_id: &str,
        fuel: u64,
        access: Option<Access>,
        secrets: &[String],
        f: impl FnOnce(&mut Store<PluginState>) -> wasmtime::Result<R>,
    ) -> (HostResult<R>, Option<Access>) {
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
                access,
            },
        );
        store.limiter(|state| &mut state.limits);
        let result = store.set_fuel(fuel).and_then(|()| f(&mut store));

        let output = stderr.contents();
        if !output.is_empty() {
            warn!(
                "Plugin '{}' wrote to stderr: {}",
                plugin_id,
                redact(String::from_utf8_lossy(&output).trim_end(), secrets)
            );
        }

        let result = result.map_err(|e| describe_failure(plugin_id, e));
        (result, store.into_data().access)
    }
}

fn reason_or_default(reason: String) -> String {
    if reason.trim().is_empty() {
        "the plugin failed without a reason".to_string()
    } else {
        reason
    }
}

fn redact(text: &str, secrets: &[String]) -> String {
    secrets
        .iter()
        .map(|secret| secret.trim())
        .filter(|secret| !secret.is_empty())
        .fold(text.to_string(), |text, secret| text.replace(secret, "***"))
}

/// A plugin's error as it's shown and stored: one line, without secrets.
/// They're replaced before it's cut off, so no part of one is left.
fn error_text(text: &str, secrets: &[String]) -> String {
    let text: String = redact(text, secrets)
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let text = text.trim();
    if text.chars().count() <= MAX_ERROR_CHARS {
        return text.to_string();
    }
    let start: String = text.chars().take(MAX_ERROR_CHARS - 1).collect();
    format!("{start}…")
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
    prices::parse_date(date).ok_or_else(|| {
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
