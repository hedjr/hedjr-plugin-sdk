6. **Release it** with `just release`. It checks the plugin again, tags the version
   in `hedjr-plugin.json` and pushes the tag (`git tag <version>`, then
   `git push origin <version>`). The release workflow does the rest.
@@host_note@@
7. **Verify the release** with `just verify-release`
   (`hedjr-plugin check-url <address> --expect-version <version>`). The workflow
   does this too, so you only need it if its last step failed.
