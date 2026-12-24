6. **Release it.** Run `just package`, which checks the plugin again and writes
   the two files of a release to `dist/` (`hedjr-plugin package @@wasm@@ --out dist`).
   Then publish them by hand:
   - Create a release for a new tag that is exactly the version, such as `1.0.0`.
   - Attach `dist/plugin.wasm` and `dist/hedjr-plugin.json`. Don't attach the
     `hedjr-plugin.json` from this folder, which isn't complete.
   - On GitLab, add both as release links with the paths `/plugin.wasm` and
     `/hedjr-plugin.json`.
7. **Verify the release** with `just verify-release`
   (`hedjr-plugin check-url <address> --expect-version <version>`).
