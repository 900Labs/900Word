# Linux dependency backports

The [workspace](../Cargo.toml) uses these local library sources on all targets so that the archive and checkout resolve the same code. The versions identify the upstream bases. The Linux desktop stack still depends on these release lines.

| Base package from crates.io | SHA-256 of original .crate | Changes |
| --- | --- | --- |
| [glib 0.18.5](https://crates.io/api/v1/crates/glib/0.18.5/download) | `233daaf6e83ae6a12a52055f568f9d7cf4671dabb78ff9560ab6da230ce00ee5` | [RUSTSEC-2024-0429](https://rustsec.org/advisories/RUSTSEC-2024-0429.html) · [upstream fix](https://github.com/gtk-rs/gtk-rs-core/pull/1343) in `src/variant_iter.rs` supplies a mutable output pointer for string iteration. |
| [Tao 0.35.3](https://crates.io/api/v1/crates/tao/0.35.3/download) | `d1c93047acf68669466a34690ac58cca7010bd1b201e1ec86f1fd0a75d3dd4a9` | [RUSTSEC-2026-0717](https://rustsec.org/advisories/RUSTSEC-2026-0717.html) · local guards for unavailable display connections in the Linux backend. |

The glib review also covers five files under `src/`.

- `collections/ptr_slice.rs` truncates with `pop` so the terminating null is in place before the removed item drops, including on unwind.
- `object.rs` checks transfer pointers before constructing the reference and avoids reading GLib’s internal reference counter in these conversions. Floating references still use `g_object_ref_sink`.
- `value.rs` checks the source and destination for copies and handles null or empty values during cleanup. The caller still owns the live-pointer and alignment contract.
- `log.rs` omits the numeric input when reporting an unknown log level.
- The three boxed checks from `subclass/boxed.rs` are adapted as [Linux consumer tests](../apps/desktop/src-tauri/tests/linux_backports.rs) because the workspace skips library-internal tests. They exercise explicit type registration and GLib’s concrete boxed `GError` value, borrow and ownership conversions. The production boxed implementation is unchanged.

In Tao's `src/platform_impl/linux`, `window.rs` and `event_loop.rs` check display pointers before using them. The 0.6 handle API returns `HandleError::Unavailable` on a missing X11 connection via `checked_display.rs` declared in `mod.rs`. The 0.5 path leaves the X11 handle empty on failure. The device thread in `device.rs` exits before requesting a root window on a failed connection.

## Verification and maintenance

1. Download each original archive above, verify its digest with `shasum -a 256` and unpack separately. Compare the `src` trees with `diff -ru` and check the changes listed here. Both copies retain the upstream README, licenses and notices, and Cargo manifests adapted for library-only builds. Standalone examples, integration tests and benchmarks are omitted.
2. Run `npm run sbom` and `node --test scripts/release.test.mjs`. The [inventory check](../scripts/backports.mjs) verifies Cargo resolution and pins every file. For each directory, sort slash-separated relative paths, then hash the concatenated UTF-8 records `path + NUL + lowercase SHA-256 of file bytes + LF` with SHA-256. Review all source differences before updating these pins.
3. On Linux run `cargo test --locked -p nine-hundred-word --test linux_backports`, then repeat the desktop workflow, GTK chooser, print and accessibility checks. Keep testing all supported build platforms.
4. Track upstream advisories manually. Registry scans may skip local packages or flag the original versions. Remove the overrides, copies and matching inventory pins when compatible fixed versions are available. Refresh the lockfile and adapt the regressions, then repeat the release checks and native tests.

See [third-party licenses](../THIRD_PARTY_LICENSES.md).
