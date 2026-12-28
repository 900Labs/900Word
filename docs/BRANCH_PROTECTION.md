# Branch Protection

Required settings for `main`:

- Squash merge enabled.
- Merge commits disabled.
- Rebase merge disabled.
- Delete branch on merge enabled.
- Pull request required before merge.
- Require one approving review.
- Require `Quality Gate`, `Frontend / Node 20.19.0`, `Frontend / Node 22.12.0` and `Rust MSRV 1.88`.
- The additional native workflow job reports separately. This change does not add a hosted branch rule.
- Require conversation resolution.
- Require linear history.
- Disallow force pushes and deletions.

If branch protection is unavailable while the repository is private, re-apply this policy after public visibility is enabled.
