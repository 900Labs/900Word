# Branch Protection

Required settings for `main`:

- Squash merge enabled.
- Merge commits disabled.
- Rebase merge disabled.
- Delete branch on merge enabled.
- Pull request required before merge.
- Require one approving review.
- Require `Quality Gate`, `Frontend / Node 20.19.0`, `Frontend / Node 22.12.0` and `Rust MSRV 1.88`.
- The macOS, Linux and Windows native workflow jobs report separately from the required checks. Adding these jobs does not change the hosted branch rules.
- Require conversation resolution.
- Require linear history.
- Disallow force pushes and deletions.

If branch protection is unavailable while the repository is private, re-apply this policy after public visibility is enabled.
