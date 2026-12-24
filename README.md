# hedjr-plugin-sdk

Everything needed to write, check and run plugins for hedjr, a budgeting app.
Plugins are WebAssembly components that read bank and broker statements.

| Folder | Crate | What it is |
|---|---|---|
| [`sdk/`](sdk) | `hedjr-plugin-sdk` | What plugins are built with, and the plugin contract in [`sdk/wit/`](sdk/wit) |
| [`host/`](host) | `hedjr-plugin-host` | Loads, checks, runs and downloads plugins. hedjr uses this same code |
| [`cli/`](cli) | `hedjr-plugin` | A command line tool that checks plugins the way hedjr does |
| [`tests/`](tests) | | A plugin that misbehaves on purpose, for testing the sandbox |

To write a plugin, start with the [SDK's README](sdk/README.md).

`hedjr-plugin-host` is only meant for hedjr and the tool. Its Rust interface
can change in any release.

## The tool

```sh
cargo build --release -p hedjr-plugin    # target/release/hedjr-plugin

hedjr-plugin validate plugin.wasm                 # load a plugin and show what it declares
hedjr-plugin write-manifest plugin.wasm           # write or update hedjr-plugin.json
hedjr-plugin check-repo owner/hedjr-plugin-my-bank   # check a published release
```

`check-repo` needs `HEDJR_PLUGIN_FORGE_URL`, the address of the Forgejo server
the repository is on.

## Working on this repository

```sh
cargo test --workspace
```

The sandbox tests run a compiled copy of `tests/test-hostile`, which is
committed. After changing it or the contract, rebuild it with `just fixtures`.
That needs `rustup target add wasm32-wasip2`.

The three crates share a version number, and each release is a tag with that
number. `API_VERSION` in `sdk/src/lib.rs` is the version of the contract, and
has to match the WIT package version.

## Contributing

Contributions are accepted under the same licence as the code they change. For
`sdk/`, that means both of its licences.

## Licence

- `sdk/` is licensed under either of [MIT](sdk/LICENSE-MIT) or
  [Apache-2.0](sdk/LICENSE-APACHE), at your option.
- `host/`, `cli/` and everything else are licensed under [MIT](LICENSE).

The licences cover the code, not the hedjr name or logo.
