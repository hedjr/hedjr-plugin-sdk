# hedjr-plugin-sdk

Everything needed to write, check and run plugins for hedjr, a budgeting app.
Plugins are WebAssembly components that read bank and broker statements.

| Folder | Crate | What it is |
|---|---|---|
| [`sdk/`](sdk) | `hedjr-plugin-sdk` | What plugins are built with, and the plugin contract in [`sdk/wit/`](sdk/wit) |
| [`host/`](host) | `hedjr-plugin-host` | Loads, checks, runs and downloads plugins. hedjr uses this same code |
| [`cli/`](cli) | `hedjr-plugin` | A command line tool that checks plugins the way hedjr does |
| [`tests/`](tests) | | A plugin that misbehaves on purpose, for testing the sandbox |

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

The sandbox tests run a compiled copy of `tests/test-hostile`, a plugin that
misbehaves on purpose. The copy is committed in
`host/tests/fixtures/test-hostile/`. After changing the plugin or the contract,
rebuild it with `just fixtures`. That needs `rustup target add wasm32-wasip2`.
hedjr's own tests use a copy of the same plugin.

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
