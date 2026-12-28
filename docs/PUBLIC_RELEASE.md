# Public release checklist

## v0.2.0 source scope

Use the [runbook](RELEASE.md) for the commands and the [release notes](releases/v0.2.0.md) for user-facing behavior. Keep the [first release](releases/v0.1.0.md) as historical evidence.

This source distribution covers local-first ODT editing, bounded DOCX conversion, TXT, sanitized HTML, lightweight PDF and WebView print preparation. Telemetry is off by default. Keep external compatibility statements specific to the tested versions, generated inputs, operations and documented losses.

## Before a tag

- [ ] Review version consistency, the changelog, known risks, third-party notices and privacy guidance. Verify that the About screen agrees with the proposed tag.
- [ ] Confirm the [release PR](BRANCH_PROTECTION.md) has the required approval, checks, resolved conversations and reviewed squash merge. Record the exact target and CI evidence externally.
- [ ] Run `npm ci` and `npm run verify:release-candidate` on the clean merge commit. Check Git integrity, type checks, tests, Clippy, dependency audits, offline scan, performance smoke and bundle budget.
- [ ] Reconcile the current default-branch alerts with the locked versions. Review outstanding warnings even when the automated audit passes. Check [both backports](../vendor/README.md) against upstream and their pinned inventory entries.
- [ ] Use only generated or sanitized files in the [compatibility matrix](COMPATIBILITY_TESTING.md). Treat unexpected data loss, repair prompts and private metadata exposure as blockers until fixed or explicitly documented. Confirm the effect of resolving revisions before sharing.
- [ ] Check the source archive, inventory and both checksums. Inspect the archive for private paths, hostnames, secrets, OS metadata, generated artifacts, private wiki content and user documents.
- [ ] Verify tag authorization and confirm the proposed tag is unused.

## After a tag

- [ ] Confirm the release workflow succeeded for the tagged commit. Verify the archive’s commit, both checksums and the dependency inventory. Use the tag run’s files for the GitHub Release.
- [ ] Record the [external evidence](RELEASE_EVIDENCE.md) and check the published downloads. Avoid personal names, local paths and machine-specific logs. Use placeholders such as `{REPO_ROOT}` and `{APP_DATA_DIR}` in public instructions.

## Binary packages

The source release excludes binary downloads. Before a future binary release, separately verify the following.

1. Run [Package Test](../.github/workflows/package-test.yml) on the candidate. Record run IDs, require each bundle and run `REQUIRE_PACKAGE_ARTIFACTS=1 node scripts/scan-package-artifacts.mjs <UNPACKED_OR_BUNDLE_DIR>`. Inspect unpacked contents as well.
2. Capture manual runtime network monitoring and confirm no unsolicited requests or telemetry. The offline source scan alone cannot establish this.
3. Review signing policy, platform signing or notarization, provenance, dependency and license evidence, real hardware measurements and hands-on platform acceptance.
