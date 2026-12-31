//! Creates, checks and packages hedjr plugins, applying the same checks as a
//! hedjr server.
//!
//! ```sh
//! hedjr-plugin init my-bank
//! hedjr-plugin validate target/wasm32-wasip2/release/hedjr_plugin_my_bank.wasm
//! hedjr-plugin dev target/wasm32-wasip2/release/hedjr_plugin_my_bank.wasm
//! hedjr-plugin package target/wasm32-wasip2/release/hedjr_plugin_my_bank.wasm --out dist
//! hedjr-plugin check-url https://github.com/you/hedjr-plugin-my-bank
//! ```

mod init;
mod licence;
mod package;

use {
    anyhow::{Context, Result},
    clap::{Parser, Subcommand, ValueEnum},
    hedjr_plugin_host::{
        permissions, IndexClient, IndexConfig, LoadedPlugin, OptionKind, PluginKind,
        PluginManifest, PluginRuntime, PluginUrl, API_VERSION, MANIFEST_FILE,
    },
    package::{check_expected_version, load_build, read_author_manifest, refuse_core_id, Build},
    std::{path::PathBuf, sync::OnceLock},
};

fn version() -> &'static str {
    static VERSION: OnceLock<String> = OnceLock::new();
    VERSION.get_or_init(|| format!("{} (plugin api {API_VERSION})", env!("CARGO_PKG_VERSION")))
}

#[derive(Parser)]
#[command(
    name = "hedjr-plugin",
    about = "Create, check and package hedjr plugins",
    version = version()
)]
struct Args {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Create a plugin project. Asks for whatever isn't given.
    Init(init::InitArgs),
    /// Check a built plugin and its hedjr-plugin.json as hedjr would, and that
    /// its licence allows it in the community index.
    Validate {
        wasm: PathBuf,
        /// The plugin's own hedjr-plugin.json.
        #[arg(long, default_value = MANIFEST_FILE)]
        manifest: PathBuf,
    },
    /// Write the two files of a release: plugin.wasm and the complete
    /// hedjr-plugin.json.
    Package {
        wasm: PathBuf,
        /// The folder to write them to. It is created if needed.
        #[arg(long)]
        out: PathBuf,
        /// The plugin's own hedjr-plugin.json. It isn't changed.
        #[arg(long, default_value = MANIFEST_FILE)]
        manifest: PathBuf,
        /// Fail unless this is the plugin's version.
        #[arg(long)]
        expect_version: Option<String>,
        /// Accept the id of a core plugin, for work on hedjr itself.
        #[arg(long)]
        allow_core: bool,
    },
    /// Package a built plugin into a local plugins folder, to try it in hedjr.
    Dev {
        wasm: PathBuf,
        /// The local plugins folder. Otherwise HEDJR_LOCAL_PLUGINS_DIR, or the
        /// desktop app's folder.
        folder: Option<PathBuf>,
        /// The plugin's own hedjr-plugin.json.
        #[arg(long, default_value = MANIFEST_FILE)]
        manifest: PathBuf,
    },
    /// Print one field of the plugin's own hedjr-plugin.json.
    Show {
        field: Field,
        #[arg(long, default_value = MANIFEST_FILE)]
        manifest: PathBuf,
    },
    /// Download a published plugin's latest release and check it as hedjr
    /// would when installing it, and that it can be in the community index.
    CheckUrl {
        /// The project's address, such as https://github.com/you/hedjr-plugin-my-bank.
        url: PluginUrl,
        /// Fail unless this is the version users are offered.
        #[arg(long)]
        expect_version: Option<String>,
        /// Print the plugin's details as JSON.
        #[arg(long)]
        json: bool,
    },
}

#[derive(Clone, Copy, ValueEnum)]
enum Field {
    Id,
    Name,
    Version,
    Description,
    Author,
    License,
}

/// Text from a plugin, without the control characters that could change what
/// the terminal shows.
fn printable(text: &str) -> String {
    text.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect()
}

fn print_plugin(plugin: &LoadedPlugin) {
    let manifest = &plugin.manifest;
    for (label, value) in [
        ("id", &manifest.id),
        ("name", &manifest.name),
        ("version", &manifest.version),
        ("author", &manifest.author),
        ("description", &manifest.description),
        ("license", &manifest.license),
        ("kind", &manifest.kind.to_string()),
        ("sha256", &manifest.sha256),
    ] {
        println!("{label:<12} {}", printable(value));
    }
    if manifest.kind == PluginKind::Notifications {
        return print_access(manifest);
    }
    println!(
        "{:<12} {}",
        "files",
        printable(
            &plugin
                .code
                .extensions
                .iter()
                .map(|extension| format!(".{extension}"))
                .collect::<Vec<_>>()
                .join(", ")
        )
    );
    for option in &plugin.code.options {
        let kind = match &option.kind {
            OptionKind::Text => "text".to_string(),
            OptionKind::Boolean => "boolean".to_string(),
            OptionKind::Select { choices } => format!("one of {}", choices.join(" | ")),
        };
        let default = option
            .default_value
            .as_deref()
            .map(|d| format!(", default {d:?}"))
            .unwrap_or_default();
        println!(
            "{:<12} {}",
            "option",
            printable(&format!(
                "{} ({kind}{default}): {}",
                option.key, option.label
            ))
        );
    }
}

/// What a notification plugin connects to and asks for, as users see it before
/// they install it.
fn print_access(manifest: &PluginManifest) {
    for server in permissions(manifest).servers {
        let text = match (server.host, server.editable) {
            (Some(host), false) => host,
            (Some(host), true) => format!("{host}, or a server the user enters"),
            (None, _) => "a server the user enters".to_string(),
        };
        println!("{:<12} {}", "connects to", printable(&text));
    }
    for setting in &manifest.settings {
        let mut details = setting.kind.to_string();
        if setting.is_fixed_server() {
            details.push_str(", fixed");
        }
        if setting.required {
            details.push_str(", required");
        }
        if let Some(default) = &setting.default {
            details.push_str(&format!(", default {default:?}"));
        }
        let label = setting
            .label
            .as_ref()
            .map(|label| format!(": {label}"))
            .unwrap_or_default();
        println!(
            "{:<12} {}",
            "setting",
            printable(&format!("{} ({details}){label}", setting.key))
        );
    }
}

async fn check_url(url: PluginUrl, expect_version: Option<String>, json: bool) -> Result<()> {
    // Only plugins' own releases are read, never the community index.
    let client = IndexClient::new(IndexConfig {
        index_url: None,
        user_agent: concat!("hedjr-plugin/", env!("CARGO_PKG_VERSION")).to_string(),
    });
    let published = client.latest_now(&url).await?;
    let manifest = &published.manifest;
    if let Some(expected) = &expect_version {
        if *expected != manifest.version {
            anyhow::bail!(
                "expected version {expected}, but the latest release of {url} is {}",
                manifest.version
            );
        }
    }
    refuse_core_id(&manifest.id)?;
    manifest.check_api(API_VERSION)?;
    let bytes = client.download(&published).await?;
    let plugin = PluginRuntime::global()?.load(manifest, &bytes)?;
    licence::check_listable(&manifest.license)?;

    if json {
        let mut details = serde_json::json!({
                "url": url,
                "version": manifest.version,
                "sha256": manifest.sha256,
                "id": manifest.id,
                "name": manifest.name,
                "author": manifest.author,
                "description": manifest.description,
                "kind": manifest.kind,
                "license": manifest.license,
        });
        if manifest.kind == PluginKind::Notifications {
            details["settings"] = serde_json::to_value(&manifest.settings)?;
        }
        println!("{details}");
    } else {
        print_plugin(&plugin);
        println!(
            "\nOK: {url} {} can be installed (api {API_VERSION})",
            manifest.version
        );
    }
    Ok(())
}

#[tokio::main]
async fn main() -> Result<()> {
    match Args::parse().command {
        Command::Init(args) => init::run(args)?,
        Command::Validate { wasm, manifest } => {
            let author = read_author_manifest(&manifest)?;
            refuse_core_id(&author.id)?;
            let Build { plugin, .. } = load_build(&wasm, &author)?;
            licence::check_listable(&author.license)?;
            print_plugin(&plugin);
            println!(
                "\nOK: {} is a valid hedjr plugin (api {API_VERSION})",
                wasm.display()
            );
        }
        Command::Package {
            wasm,
            out,
            manifest,
            expect_version,
            allow_core,
        } => {
            let author = read_author_manifest(&manifest)?;
            check_expected_version(expect_version.as_deref(), &author.version)?;
            if !allow_core {
                refuse_core_id(&author.id)?;
            }
            let build = load_build(&wasm, &author)?;
            package::write(&build, &out, &manifest)?;
            println!(
                "Packaged {} {} into {}",
                author.id,
                author.version,
                out.display()
            );
        }
        Command::Dev {
            wasm,
            folder,
            manifest,
        } => {
            let author = read_author_manifest(&manifest)?;
            refuse_core_id(&author.id).context(
                "for work on hedjr itself, use: hedjr-plugin package --allow-core --out <folder>/<id>",
            )?;
            let folder = package::local_plugins_folder(
                folder,
                std::env::var_os("HEDJR_LOCAL_PLUGINS_DIR").map(PathBuf::from),
                package::desktop_local_plugins(),
            )?;
            let build = load_build(&wasm, &author)?;
            let out = folder.join(&author.id);
            package::write(&build, &out, &manifest)?;
            println!(
                "Put {} {} into {}. A hedjr that uses this folder loads it within a few seconds",
                author.id,
                author.version,
                out.display()
            );
        }
        Command::Show { field, manifest } => {
            let author = read_author_manifest(&manifest)?;
            println!(
                "{}",
                match field {
                    Field::Id => author.id,
                    Field::Name => author.name,
                    Field::Version => author.version,
                    Field::Description => author.description,
                    Field::Author => author.author,
                    Field::License => author.license,
                }
            );
        }
        Command::CheckUrl {
            url,
            expect_version,
            json,
        } => check_url(url, expect_version, json).await?,
    }
    Ok(())
}
