# hedjr-plugin-sdk

Everything needed to write, check and run plugins for hedjr, a budgeting app.
Plugins are WebAssembly components that read bank and broker statements, send
hedjr's notifications to another service, or fetch the prices of investments.

| Folder | Crate | What it is |
|---|---|---|
| [`sdk/`](sdk) | `hedjr-plugin-sdk` | What plugins are built with, and the plugin contract in [`sdk/wit/`](sdk/wit) |
| [`host/`](host) | `hedjr-plugin-host` | Loads, checks, runs and downloads plugins. hedjr uses this same code |
| [`cli/`](cli) | `hedjr-plugin` | A command line tool that checks plugins the way hedjr does |
| [`tests/`](tests) | | Plugins that misbehave on purpose, for testing the sandbox |

**To write a plugin**, get the tool below, run `hedjr-plugin init`, and follow
[Writing a plugin](https://hedjr.com/docs/writing-plugins.html).

`hedjr-plugin-host` is only meant for hedjr and the tool. Its Rust interface
can change in any release.

## The tool

[Each release](https://github.com/hedjr/hedjr-plugin-sdk/releases) has
`hedjr-plugin` for Linux on x86_64 and for macOS on Apple silicon. On Linux:

```sh
mkdir -p ~/.local/bin
curl -fL -o ~/.local/bin/hedjr-plugin \
  https://github.com/hedjr/hedjr-plugin-sdk/releases/latest/download/hedjr-plugin-linux-x86_64
chmod +x ~/.local/bin/hedjr-plugin
```

On a Mac, use the same commands with `hedjr-plugin-macos-arm64` at the end of the
address. Use `curl`, because macOS blocks the file when a browser downloads it.
On other systems, build it from this repository with
`cargo build --release -p hedjr-plugin`.

| Command | What it does |
|---|---|
| `hedjr-plugin init` | Creates a plugin project, asking for the details |
| `hedjr-plugin dev plugin.wasm` | Puts a build in a hedjr's local plugins folder, to try it |
| `hedjr-plugin validate plugin.wasm` | Checks that a build can be published and listed |
| `hedjr-plugin package plugin.wasm --out dist` | Writes the two files of a release |
| `hedjr-plugin check-url https://…` | Checks a published plugin as hedjr would when installing it |
| `hedjr-plugin show version` | Prints one field of `hedjr-plugin.json` |

## Working on this repository

```sh
cargo test --workspace
```

The sandbox tests run compiled copies of four plugins that misbehave on purpose:

- `tests/test-hostile`, an importer that breaks the limits of the sandbox.
- `tests/test-notifier`, a notification plugin that tries to get around the rules
  for web requests.
- `tests/test-prices`, a price plugin that does the same, and otherwise gets its
  prices from a server that a test runs.
- `tests/test-http-importer`, an importer that wants to make web requests, which
  hedjr has to refuse to load.

The copies are committed in `host/tests/fixtures/`. After changing one of the
plugins or the contract, rebuild them with `just fixtures`. That needs
`rustup target add wasm32-wasip2`. hedjr's own tests use copies of the first three.

The tests of generated projects also need that target and
[just](https://just.systems), and are skipped without them.

The three crates share a version number, and each release is a tag with that
number. Pushing the tag publishes the tool. Before that, publish `hedjr-plugin-sdk`
to crates.io with `just publish-sdk`, because new projects need it to build. Try
`just publish-sdk --dry-run` first: a published version can't be replaced.

The contract is the `*.wit` files in `sdk/wit/`, the only copy: the SDK and
`host/src/runtime.rs` both generate their bindings from it. `API_VERSION` in
`sdk/src/lib.rs` is its version, which the host uses too, and has to match the WIT
package version. Any change that isn't purely additive needs a new version of both.

### Network access

A plugin has no network access of its own. Notification and price plugins can ask
hedjr to make a web request, and `host/src/network.rs` decides which ones are allowed. That
file is all there is to it, so read it before changing anything about requests:

- Requests only go to the plugin's `server` settings, which users see before they
  install or turn on the plugin.
- A server from the manifest has to be public and use HTTPS. One that a user
  entered can be on their own network. Link-local addresses are always refused.
- hedjr doesn't follow redirects or use a proxy, and limits the size, time and
  number of requests.

The documentation for plugin authors is on
[the website](https://hedjr.com/docs/writing-plugins.html), so a change to the
contract, the tool or the file formats needs a change there too.

## Contributing

Contributions are accepted under the same licence as the code they change. For
`sdk/`, that means both of its licences.

## Licence

- `sdk/` is licensed under either of [MIT](sdk/LICENSE-MIT) or
  [Apache-2.0](sdk/LICENSE-APACHE), at your option.
- `host/`, `cli/` and everything else are licensed under [MIT](LICENSE).

The licences cover the code, not the hedjr name or logo.
