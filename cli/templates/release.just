# Check the plugin, then tag its version and push the tag, which publishes it
release: _committed check
    #!/usr/bin/env bash
    set -euo pipefail
    # The build may have changed Cargo.lock.
    just _committed
    version="$(hedjr-plugin show version)"
    if git rev-parse --quiet --verify "refs/tags/$version" >/dev/null; then
        echo "$version is already tagged. Raise the version in hedjr-plugin.json." >&2
        exit 1
    fi
    git tag "$version"
    if ! git push origin "refs/tags/$version"; then
        git tag --delete "$version" >/dev/null
        echo "The tag could not be pushed, so nothing was released." >&2
        exit 1
    fi
    echo "Pushed $version. The release workflow publishes it now."

_committed:
    #!/usr/bin/env bash
    set -euo pipefail
    changes="$(git status --porcelain)"
    if [ -n "$changes" ]; then
        echo "Commit these changes first:" >&2
        echo "$changes" >&2
        exit 1
    fi
