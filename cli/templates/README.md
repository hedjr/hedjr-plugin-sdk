# @@name@@

@@description@@

This is a plugin for [hedjr](https://hedjr.com), a budgeting app.

## Installing

In hedjr, open **Settings → Plugins → Community**, find **@@name@@** and choose
**Install**. After that you can choose it @@import_place@@.

## Development

The guide at <https://hedjr.com/docs/writing-plugins.html> explains each step.
The `just` commands need [just](https://just.systems). If you don't use it, run
the commands in brackets instead.

1. **Prepare your computer.** Install [Rust](https://rustup.rs) and
   [hedjr-plugin](https://github.com/hedjr/hedjr-plugin-sdk/releases), then run
   `just setup` (`rustup target add wasm32-wasip2`).
2. **Write the importer** in `src/lib.rs`, and its tests in
   `tests/statement.rs`. Run them with `just test` (`cargo test`). To try it in a
   hedjr on this computer, run `just dev` (`cargo build --release --target
   wasm32-wasip2`, then `hedjr-plugin dev @@wasm@@`).
   Add your server's local plugins folder at the end if you don't use the
   desktop app.
3. **Review the details** in `hedjr-plugin.json`, which is what users see, and
   the licence.
4. **Create a public repository** for this folder, set `url` at the top of the
   `justfile` to its address if it's still empty, then commit everything and
   push.
5. **Check it** with `just check` (`cargo test`, the build command from step 2,
   then `hedjr-plugin validate @@wasm@@`).
@@publish_steps@@
8. **Submit it** to the [community index](https://github.com/hedjr/hedjr-community-plugins),
   so that users can install it. You only do this once.
9. **For a later version**, raise `version` in `hedjr-plugin.json`, commit and
   push, and repeat steps 5 to 7. Never change or replace a published release:
   hedjr refuses it.

## Licence

@@licence@@
