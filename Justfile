# List the available recipes
default:
    @just --list

test:
    cargo test --workspace

# Rebuild the misbehaving plugin the sandbox tests run. The .wasm file is
# committed, so the tests don't need the wasm toolchain.
# Requires `rustup target add wasm32-wasip2`. RUSTFLAGS keeps the path of your
# home directory out of the file.
[doc("Rebuild the plugin the sandbox tests run")]
fixtures:
    RUSTFLAGS="--remap-path-prefix=$HOME=~" \
        cargo build --profile plugin --target wasm32-wasip2 -p hedjr-plugin-test-hostile
    cp {{env("CARGO_TARGET_DIR", "target")}}/wasm32-wasip2/plugin/hedjr_plugin_test_hostile.wasm \
        host/tests/fixtures/test-hostile.wasm
