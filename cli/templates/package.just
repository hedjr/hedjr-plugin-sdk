# Check the plugin and write the two files of a release to dist/
package: check
    #!/usr/bin/env bash
    set -euo pipefail
    hedjr-plugin package {{ quote(wasm) }} --out dist
    version="$(hedjr-plugin show version)"
    echo
    echo "To publish it:"
    echo "  1. Create a release for a new tag called $version, exactly like that."
    echo "  2. Attach dist/plugin.wasm and dist/hedjr-plugin.json to it."
    echo "  3. Publish it, and run: just verify-release"
