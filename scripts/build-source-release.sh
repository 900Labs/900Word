#!/usr/bin/env bash
set -euo pipefail

fail() {
  printf 'ERROR: %s\n' "$1" >&2
  exit 1
}

if [[ $# -ne 2 ]]; then
  fail "usage: $0 vMAJOR.MINOR.PATCH NEW_OUTPUT_DIRECTORY"
fi

tag="$1"
version_tag_pattern='^v(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)(-[0-9A-Za-z-]+(\.[0-9A-Za-z-]+)*)?(\+[0-9A-Za-z-]+(\.[0-9A-Za-z-]+)*)?$'
[[ "$tag" =~ $version_tag_pattern ]] || fail "a version tag such as v0.2.0 is required"
[[ -n "$2" ]] || fail "an output directory is required"
output_parent="$(cd -- "$(dirname -- "$2")" && pwd -P)" || fail "output parent directory must exist"
output_dir="$output_parent/$(basename -- "$2")"
[[ ! -e "$output_dir" && ! -L "$output_dir" ]] || fail "output directory already exists"

repo_root="$(git rev-parse --show-toplevel)" || fail "run from the release checkout"
cd -- "$repo_root"
status="$(git status --porcelain=v1 --untracked-files=all --ignore-submodules=none)"
[[ -z "$status" ]] || fail "source release artifacts require a clean worktree"
commit="$(git rev-parse --verify 'HEAD^{commit}')"
if git show-ref --verify --quiet "refs/tags/$tag"; then
  tagged_commit="$(git rev-parse --verify "refs/tags/$tag^{commit}")"
  [[ "$tagged_commit" == "$commit" ]] || fail "$tag points to a different commit"
fi

prefix="900Word-$tag"
archive="$prefix-src.tar.gz"
sbom="900word-sbom.json"
checksums="SHA256SUMS.txt"
stage="$(mktemp -d "${TMPDIR:-/tmp}/900word-source-release.XXXXXXXX")"
publishing=false
cleanup() {
  rm -rf -- "$stage"
  if [[ "$publishing" == true ]]; then
    rm -f -- "$output_dir/$archive" "$output_dir/$sbom" "$output_dir/$checksums"
    rmdir -- "$output_dir"
  fi
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

mkdir -- "$stage/source" "$stage/artifacts"
GIT_ATTR_NOSYSTEM=1 git -c core.attributesFile=/dev/null -c tar.umask=0022 \
  archive --format=tar --prefix="$prefix/" "$commit" |
  gzip -n > "$stage/artifacts/$archive"
tar -xzf "$stage/artifacts/$archive" -C "$stage/source"
snapshot="$stage/source/$prefix"
if [[ -e "$snapshot/wiki" || -L "$snapshot/wiki" ]]; then
  fail "the source archive contains the local project wiki"
fi

# Run the checks and SBOM generator on the exact archived source.
(
  # Keep Git discovery outside the source snapshot even when TMPDIR is in a repository.
  git_env_vars="$(git rev-parse --local-env-vars)"
  while IFS= read -r name; do
    unset "$name"
  done <<< "$git_env_vars"
  cd -- "$snapshot"
  export GIT_CEILING_DIRECTORIES="$(cd -- "$stage" && pwd -P)"
  if git rev-parse --git-dir >/dev/null 2>&1; then
    fail "the source archive must be checked outside a Git working tree"
  fi
  [[ "v$(node --print 'require("./package.json").version')" == "$tag" ]] ||
    fail "expected tag does not match the archived package.json version"
  npm run verify:version -- --tag "$tag"
  bash scripts/verify-public-release.sh
  npm run sbom -- "$stage/artifacts/$sbom"
)

(
  cd -- "$stage/artifacts"
  [[ -s "$archive" && -s "$sbom" ]] || fail "source archive or SBOM is missing"
  shasum -a 256 "$archive" "$sbom" > "$checksums"
  shasum -a 256 -c "$checksums"
)

mkdir -- "$output_dir" || fail "unable to create a new output directory"
publishing=true
mv -- "$stage/artifacts/$archive" "$stage/artifacts/$sbom" "$stage/artifacts/$checksums" "$output_dir/"
publishing=false
printf 'Built source release artifacts for %s (%s) in %s\n' "$tag" "$commit" "$output_dir"
