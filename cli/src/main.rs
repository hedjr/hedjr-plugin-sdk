//! Checks hedjr plugins the same way the server does, for plugin authors and
//! for the community index's CI.
//!
//! ```sh
//! hedjr-plugin validate target/wasm32-wasip2/release/my_plugin.wasm
//! hedjr-plugin write-manifest target/wasm32-wasip2/release/my_plugin.wasm [hedjr-plugin.json]
//! hedjr-plugin check-repo someone/hedjr-plugin-my-bank [--version 1.2.0]
//! ```

use {
    anyhow::{anyhow, bail, Context, Result},
    clap::{Parser, Subcommand},
    hedjr_plugin_host::{
        index::{api_compatible, updated_manifest, IndexClient, IndexConfig, PluginManifest},
        validate_plugin_id, LoadedPlugin, OptionKind, PluginRuntime, API_VERSION,
        CORE_PLUGIN_IDS, MAX_PLUGIN_BYTES,
    },
    std::path::{Path, PathBuf},
};

/// The tool reads manifests and releases, never the community index.
fn index_config() -> Result<IndexConfig> {
    let forge_url = std::env::var("HEDJR_PLUGIN_FORGE_URL")
        .ok()
        .filter(|url| !url.trim().is_empty())
        .context(
            "set HEDJR_PLUGIN_FORGE_URL to the address of the Forgejo server the repository \
             is on, such as https://git.example.com",
        )?;
    Ok(IndexConfig {
        index_url: None,
        forge_url: forge_url.trim_end_matches('/').to_string(),
        user_agent: concat!("hedjr-plugin/", env!("CARGO_PKG_VERSION")).to_string(),
    })
}

#[derive(Parser)]
#[command(name = "hedjr-plugin", about = "Validate hedjr plugins")]
struct Args {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Load a plugin file exactly as hedjr would, and print what it declares.
    Validate { file: PathBuf },
    /// Write or update hedjr-plugin.json from a built plugin.wasm, keeping the
    /// versions already published. The recorded api is this build's
    /// API_VERSION; loading the plugin first proves it runs against it.
    WriteManifest {
        wasm: PathBuf,
        #[arg(default_value = "hedjr-plugin.json")]
        manifest: PathBuf,
    },
    /// Check a repository's hedjr-plugin.json and validate its newest
    /// release this version of hedjr can run (or --version). Set
    /// HEDJR_PLUGIN_FORGE_URL to the Forgejo server the repository is on.
    CheckRepo {
        repo: String,
        #[arg(long)]
        version: Option<String>,
        /// Print the validated plugin's metadata and kind as JSON instead of
        /// human-readable output, for the community index's check-pr.sh.
        #[arg(long)]
        json: bool,
    },
}

/// The checks every command applies before trusting a plugin file.
fn load_plugin(bytes: &[u8]) -> Result<LoadedPlugin> {
    if bytes.len() > MAX_PLUGIN_BYTES {
        bail!(
            "the plugin is {} bytes; hedjr installs plugins up to {} bytes",
            bytes.len(),
            MAX_PLUGIN_BYTES
        );
    }
    let plugin = PluginRuntime::global()?.load(bytes)?;
    validate_plugin_id(&plugin.metadata.id)?;
    if CORE_PLUGIN_IDS.contains(&plugin.metadata.id.as_str()) {
        bail!("'{}' is the id of a core plugin", plugin.metadata.id);
    }
    if plugin.metadata.version.trim().is_empty() {
        bail!("the plugin has no version");
    }
    Ok(plugin)
}

/// The manifest already at `path`, if the file exists.
fn read_manifest(path: &Path) -> Result<Option<PluginManifest>> {
    match std::fs::read_to_string(path) {
        Ok(text) => serde_json::from_str(&text)
            .with_context(|| format!("could not parse {} as hedjr-plugin.json", path.display()))
            .map(Some),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e).with_context(|| format!("could not read {}", path.display())),
    }
}

fn print_plugin(plugin: &LoadedPlugin) {
    let meta = &plugin.metadata;
    println!("id           {}", meta.id);
    println!("name         {}", meta.name);
    println!("version      {}", meta.version);
    println!("author       {}", meta.author);
    println!("description  {}", meta.description);
    if let Some(homepage) = &meta.homepage {
        println!("homepage     {homepage}");
    }
    if let Some(license) = &meta.license {
        println!("license      {license}");
    }
    println!("sha256       {}", plugin.sha256);
    println!(
        "importer     {} (.{})",
        plugin.name,
        plugin.extensions.join(", .")
    );
    for option in &plugin.options {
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
        println!("  option     {} ({kind}{default}): {}", option.key, option.label);
    }
}

fn validate(bytes: &[u8]) -> Result<LoadedPlugin> {
    let plugin = load_plugin(bytes)?;
    print_plugin(&plugin);
    Ok(plugin)
}

#[tokio::main]
async fn main() -> Result<()> {
    match Args::parse().command {
        Command::Validate { file } => {
            let bytes =
                std::fs::read(&file).with_context(|| format!("could not read {}", file.display()))?;
            validate(&bytes)?;
            println!("\nOK: {} is a valid hedjr plugin (api {API_VERSION})", file.display());
        }
        Command::WriteManifest { wasm, manifest } => {
            let bytes =
                std::fs::read(&wasm).with_context(|| format!("could not read {}", wasm.display()))?;
            let plugin = load_plugin(&bytes)?;
            let existing = read_manifest(&manifest)?;
            let updated = updated_manifest(
                existing.as_ref(),
                &plugin.metadata.id,
                &plugin.metadata.version,
                API_VERSION,
            )?;
            let json = serde_json::to_string_pretty(&updated)?;
            std::fs::write(&manifest, format!("{json}\n"))
                .with_context(|| format!("could not write {}", manifest.display()))?;
            println!(
                "wrote {} (id {}, version {}, api {}, {} version(s) listed)",
                manifest.display(),
                updated.id,
                updated.version,
                updated.api,
                updated.versions.len()
            );
        }
        Command::CheckRepo { repo, version, json } => {
            let client = IndexClient::new(index_config()?);
            let manifest = client.manifest(&repo).await?;
            validate_plugin_id(&manifest.id)?;

            let releases = manifest.releases();
            let version = match version {
                Some(version) => version,
                None => manifest.newest_compatible(API_VERSION).ok_or_else(|| {
                    anyhow!("hedjr-plugin.json lists no release for plugin api {API_VERSION}")
                })?,
            };
            let api = releases
                .get(&version)
                .ok_or_else(|| anyhow!("hedjr-plugin.json does not list version {version}"))?;
            if !api_compatible(api, API_VERSION) {
                bail!("{version} needs plugin api {api}; this hedjr runs api {API_VERSION}");
            }

            let bytes = client.download_release(&repo, &version).await?;
            let plugin = load_plugin(&bytes)?;
            if !json {
                print_plugin(&plugin);
            }
            if plugin.metadata.id != manifest.id {
                bail!(
                    "hedjr-plugin.json says '{}', but the release contains '{}'",
                    manifest.id,
                    plugin.metadata.id
                );
            }
            if plugin.metadata.version != version {
                bail!(
                    "the {version} release contains version {} of the plugin",
                    plugin.metadata.version
                );
            }
            if json {
                println!(
                    "{}",
                    serde_json::json!({
                        "repo": &repo,
                        "version": &version,
                        "id": &plugin.metadata.id,
                        "name": &plugin.metadata.name,
                        "author": &plugin.metadata.author,
                        "description": &plugin.metadata.description,
                        "kind": plugin.kind,
                    })
                );
            } else {
                println!("\nOK: {repo} {version} is a valid hedjr plugin (api {API_VERSION})");
            }
        }
    }
    Ok(())
}
