# Source release runbook

## Scope

The v0.2.0 source distribution targets developers and early testers. Use the [release notes](releases/v0.2.0.md), [public checklist](PUBLIC_RELEASE.md), [required checks](BRANCH_PROTECTION.md) and [evidence ledger](RELEASE_EVIDENCE.md). The [v0.1.0 notes](releases/v0.1.0.md) describe the first release.

## Prepare a candidate

1. Reconcile open dependency alerts against the candidate lockfiles. Review the [Linux backports](sprints/sprint-089-release-readiness.md#dependency-review), audit output and platform limits. Compare the [vendored sources](../vendor/README.md) with their upstream archives. Verify the SBOM backport entries. Record the decision on outstanding risks in the release PR.
2. Update the changelog, versioned notes, sprint record and version fields. Check the visible About panel. Keep native document identifiers stable.
3. In a separate clean checkout of the intended revision, run the commands below. Use the [build prerequisites](../README.md#build-from-source), Git, Bash, ripgrep, tar, gzip, shasum, cargo-audit and cargo-deny. npm audit, RustSec and uncached packages need registry access.
4. Open the PR against `main` with the candidate SHA, results, material limitations and compatibility scope. Review all platform jobs. Obtain approval and the required checks before squash merge.

```bash
npm ci
npm run verify:version -- --tag v0.2.0
npm run verify:release-candidate
bash scripts/build-source-release.sh v0.2.0 target/source-preview
cmp target/sbom/900word-sbom.json target/source-preview/900word-sbom.json
(cd target/source-preview && shasum -a 256 -c SHA256SUMS.txt)
```

Choose a fresh output directory under an existing parent. The [builder](../scripts/build-source-release.sh) archives the committed tree under `900Word-v0.2.0/` and runs the version, privacy and inventory steps in the extracted tree. It refuses dirty state, a mismatched tag, an embedded wiki or an occupied destination. Worktree-only files stay out of the archive. Keep preview files private. A squash merge changes the commit recorded in the archive.

## Tag the reviewed merge

After merge, confirm that `origin/main` points to the reviewed commit. Record its full SHA and CI links outside that commit. Repeat the clean checks and the generated compatibility checks supporting release claims on that exact source. If anything changes, recheck the new commit. Confirm release authorization and that the tag is unused before running the tag commands.

```bash
git fetch origin main --tags
git switch --detach origin/main
git rev-parse HEAD
# Repeat the candidate checks here, using a fresh preview directory.
git tag -a v0.2.0 -m "900Word v0.2.0 source release"
git push origin refs/tags/v0.2.0
```

## Verify and publish

The [Release workflow](../.github/workflows/release.yml) accepts version tags and manual rehearsals. A manual run needs an explicit tag matching its source revision. It has read-only repository permissions and uploads an Actions artifact. Publishing the GitHub Release is a separate step.

1. Check the successful **tag push** run and its commit. Download `900Word-v0.2.0-source-release` into an empty directory.
2. Verify `shasum -a 256 -c SHA256SUMS.txt`. Check the `900Word-v0.2.0/` prefix with `tar -tzf 900Word-v0.2.0-src.tar.gz`. In Bash, verify the commit with `git get-tar-commit-id < <(gzip -dc 900Word-v0.2.0-src.tar.gz)`. Verify that the SBOM version is `0.2.0`.
3. Attach the workflow’s source archive, SBOM and checksum file to the release for the existing tag. Include the release PR, commit, CI and release run links, checksums, compatibility results and known limitations. Keep local paths, private logs, real documents and screenshots out of public evidence.
4. Check the published downloads against the recorded hashes. If a workflow fails, investigate before publication. Never move a published tag to update evidence.

## Binary packages

Binary publication requires a separate decision and the [binary checklist](PUBLIC_RELEASE.md#binary-packages).
