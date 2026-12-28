# Third-Party Licenses

900Word is licensed under GPL-3.0-or-later.

Dependency, font, and dictionary licenses must be tracked before public release. The current bootstrap allows common permissive and GPL-compatible licenses through `deny.toml`, but maintainers must verify:

- Rust crate licenses with `cargo deny check`.
- npm package licenses before binary distribution.
- Hunspell dictionary licenses before bundling.
- Font licenses before bundling.
- Any generated SBOM before publishing release artifacts.

No third-party document fixtures from real users may be committed.

## Direct Desktop Dependencies

| Component | Used For | License | Notes |
| --- | --- | --- | --- |
| `@tauri-apps/plugin-dialog` | Native Open and Save As dialogs | MIT OR Apache-2.0 | Frontend package for scoped file dialog access. |
| `tauri-plugin-dialog` | Native Open and Save As dialogs | MIT OR Apache-2.0 | Rust plugin registered by the desktop app. |
| `objc2`, `objc2-foundation` | macOS application and window callbacks | MIT | Limited to the macOS target. |
| `objc2-app-kit`, `objc2-web-kit` | macOS draft guard and print sheet lifecycle | Zlib OR Apache-2.0 OR MIT | Direct framework bindings on macOS. |
| `block2` | macOS test callback for printable content | MIT | Development dependency. |
| `webview2-com` | Windows WebView2 callbacks | MIT | Windows only. |
| `windows` | Windows keyboard handling and UI automation tests | MIT OR Apache-2.0 | Windows only. |

## Included Rust library sources

- [glib 0.18.5](vendor/glib/COPYRIGHT) under the [MIT license](vendor/glib/LICENSE).
- Tao 0.35.3 under [Apache-2.0](vendor/tao/LICENSE), with its [SPDX notice](vendor/tao/LICENSE.spdx).
- See [the backport record](vendor/README.md) for the upstream archives, local modifications and inventory checks.

## Direct document dependencies updated in stabilization

| Component | Purpose | License |
| --- | --- | --- |
| `zip` 9.7.3 | ODT and DOCX packages | MIT |
| `jiff` 1.1.1 | UTC timestamps | Unlicense OR MIT |
| `unicode-normalization` 0.1.26 | NFC for text estimates | (MIT OR Apache-2.0) AND Unicode-3.0 |

## Bundled Dictionaries

| Component | Location | License | Notes |
| --- | --- | --- | --- |
| English bootstrap Hunspell dictionary | `crates/word-spell/dictionaries/en_US/` | GPL-3.0-or-later | Generated specifically for 900Word. Minimal word list for offline bootstrap behavior and tests; not a complete English dictionary. |

User dictionaries loaded from `{APP_DATA_DIR}/dictionaries` are user-provided content. They are not redistributed by this project and must not be added to release artifacts unless their license is reviewed and recorded here.

## Source inventory

The [generator](scripts/generate-sbom.mjs) records versions and declared licenses from Cargo metadata and the npm lockfile in `900word.bootstrap-sbom.v1` format. It includes build and test dependencies. Review the declarations, redistributable contents and any required notices separately before shipping binaries. Platform libraries and user dictionaries fall outside this inventory. See the [v0.2.0 dependency review](docs/sprints/sprint-089-release-readiness.md#dependency-review) for unresolved warnings.
