# SDK development

Keep document formats, validation and file publication in Rust. Hosts own
product policy, permission prompts, persistence and UI.

Use Git on main. Preserve published commits and pinned dependencies; keep unfinished edits in the working tree and publish coherent main units without PRs.

Use Git commit revisions for SDK development. Create version tags and releases
only when explicitly requested for distribution.

Build the macOS framework from the selected source with `mise run prepare-native`.
Keep matching C headers, build receipts and runtime notices with distributed
native libraries. Keep C ownership explicit and copy borrowed views before
invoking host callbacks. Test OS effects in owned isolated fixtures and report
runtime coverage separately from compilation.

Use English documentation/comments. Keep `mise run check-source` and public
GitHub-hosted CI usable from a fresh SDK clone with the public SDK Tooling pin in
`sdk-tooling.toml`. Follow the [distribution checks](README.md#distribution-checks)
for release verification.
Human QA/data and existing VM/security/sharing settings are protected. Read
README.md and the affected public API comments before changing a contract.
