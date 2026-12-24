# List the available recipes
default:
    @just --list

test:
    cargo test --workspace

# Rebuild the misbehaving plugin the sandbox tests run. Both files are
# committed, so the tests don't need the wasm toolchain.
# Requires `rustup target add wasm32-wasip2`. RUSTFLAGS keeps the path of your
# home directory out of the plugin.
[doc("Rebuild the plugin the sandbox tests run")]
fixtures:
    RUSTFLAGS="--remap-path-prefix=$HOME=~" \
        cargo build --profile plugin --target wasm32-wasip2 -p hedjr-plugin-test-hostile
    cargo run -p hedjr-plugin -- package \
        {{env("CARGO_TARGET_DIR", "target")}}/wasm32-wasip2/plugin/hedjr_plugin_test_hostile.wasm \
        --manifest tests/test-hostile/hedjr-plugin.json --out host/tests/fixtures/test-hostile

# Publish hedjr-plugin-sdk to crates.io, before pushing the version's tag.
# It asks first, because a published version can never be replaced or deleted.
#   just publish-sdk --dry-run    everything except publishing
#   just publish-sdk
[doc("Publish the SDK to crates.io, or only check it with --dry-run"), positional-arguments]
publish-sdk *FLAGS:
    #!/usr/bin/env bash
    set -euo pipefail
    stop() { echo "$1" >&2; exit 1; }
    case "$*" in
        "") dry_run=false ;;
        --dry-run) dry_run=true ;;
        *) stop "Usage: just publish-sdk [--dry-run]" ;;
    esac
    [ "$(git branch --show-current)" = main ] || stop "Switch to main first."
    [ -z "$(git status --porcelain)" ] || stop "Commit or remove your changes first."
    version="$(sed -n 's/^version = "\(.*\)"$/\1/p' sdk/Cargo.toml)"
    if git rev-parse --quiet --verify "refs/tags/$version" >/dev/null; then
        stop "$version is already tagged. Raise the version of the three crates first."
    fi
    cargo test --locked -p hedjr-plugin-sdk
    cargo publish --locked --dry-run -p hedjr-plugin-sdk
    if $dry_run; then
        echo "hedjr-plugin-sdk $version is ready. Nothing was published."
        exit 0
    fi
    [ -t 0 ] || stop "Run this in a terminal, because it asks for confirmation."
    echo
    echo "This publishes hedjr-plugin-sdk $version to crates.io. It's permanent."
    read -r -p "Type $version to publish it: " answer
    [ "$answer" = "$version" ] || stop "Nothing was published."
    cargo publish --locked -p hedjr-plugin-sdk
    echo "Published. Next: git push origin main, git tag $version, git push origin $version"
