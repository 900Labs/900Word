# 900Word

900Word is an offline desktop word processor for macOS, Linux and Windows. Write and save locally in OpenDocument Text (ODT), review edits and exchange copies with Word or LibreOffice Writer. No account is required. Telemetry is off by default.

**[v0.2.0 is a source release](https://github.com/900Labs/900Word/releases/tag/v0.2.0)** for developers and early testers. It adds draft prompts, revision history, recorded paste and editable tables of contents. There are no official installers or automatic updates.

[Build from source](#build-from-source) · [Everyday editing](#everyday-editing) · [Known limitations](#known-limitations) · [Release audit](docs/AUDIT-v0.2.0.md) · [Roadmap](docs/ROADMAP.md)

> **Keep the original.** Work on a copy of imported documents. v0.2.0 can omit repeated ODT table content and reveal text marked Hidden in DOCX without warning. Save under a new name if another application may have edited the file. [What to check before sharing](docs/FILE_FORMATS.md#checks-for-v020)

## Build from source

Install the [Tauri v2 system prerequisites](https://v2.tauri.app/start/prerequisites/) for your OS, Rust 1.88 or later, Node.js with npm (20.x from 20.19, 22.x from 22.12, or 24+) and the **Cargo Tauri CLI v2**. Use current stable Rust to install the CLI. Dependency installation needs network access.

```bash
cargo install tauri-cli --locked --version "^2.0.0"
cargo tauri --version
```

Choose one way to get the release.

- **Git** — Run `git clone --branch v0.2.0 --single-branch https://github.com/900Labs/900Word.git` and then `cd 900Word`. Omit `--branch v0.2.0 --single-branch` for current development.
- **Archive** — Download the [source archive](https://github.com/900Labs/900Word/releases/download/v0.2.0/900Word-v0.2.0-src.tar.gz), [dependency inventory](https://github.com/900Labs/900Word/releases/download/v0.2.0/900word-sbom.json) and [checksums](https://github.com/900Labs/900Word/releases/download/v0.2.0/SHA256SUMS.txt) together. In a shell with `shasum` and `tar`, run `shasum -a 256 -c SHA256SUMS.txt`. Once both checks pass, run `tar -xzf 900Word-v0.2.0-src.tar.gz` and `cd 900Word-v0.2.0`.

Keep the complete tree, including [the glib and Tao fixes](vendor/README.md). Run these commands from the repository or extracted source root.

```bash
npm ci
npm run tauri:dev
```

This starts the desktop application in development mode. Choose **Blank document** to start typing. [Build and test details](docs/QUALITY_GATE.md)

## Everyday editing

| Task | Where to find it |
| --- | --- |
| Write and format | Use **Home** for styles, lists and alignment. Enter starts a paragraph. Shift+Enter inserts a line break. |
| Find text | **Find** stays visible across editor tabs. Escape returns to the document. Avoid Replace and spelling replacements while tracking or reviewing edits. |
| Paste | Use **Edit → Paste as plain text…** to preview a multi-paragraph paste. Direct paste can change spacing or drop formatting. |
| Structure a report | Use **Insert** for tables, images, footnotes and page breaks. Use **Review → Notes → Edit** to revise an existing note. |
| Build a contents list | Apply **Heading 1–3**, then choose **Insert → Table of contents**. Edit labels and order with **Edit contents**. Refreshing from headings can replace custom rows. |
| Set up pages | In **Settings**, apply page dimensions before typing headers. Apply header and footer edits separately. Use **Different first page** and **Different even pages** for alternate regions. |
| Review edits | **Review → Record changes** tracks supported insertions and deletions. Resolve revisions in 900Word before exchange. Another editor can expose deleted text. |
| Undo or restore | **Review → Revision history** previews up to 100 earlier edits in this session. Restore can be undone. Reopening starts a new history. |
| Save and recover | Use **File → Save** or Ctrl+S (Cmd+S on Mac). Check that the save succeeded. **File → Autosave** creates one temporary recovery snapshot when selected. It does not run periodically. |

See the [editing guide](docs/sprints/sprint-086-writer-usability.md#where-to-find-things), [contents and review examples](docs/sprints/sprint-087-editing-writer.md) and [paste and drag behavior](docs/sprints/sprint-088-review-index.md).

## Features

- Native ODT editing with paragraph and character formatting, links, lists, tables, images, notes, comments, page setup and headers and footers.
- DOCX import and export for a [documented subset](docs/FILE_FORMATS.md). Save an ODT working copy and export DOCX for exchange.
- Local TXT, sanitized HTML, lightweight PDF and system printing. Inspect output before sharing, especially image sizes, page numbers and multilingual text.
- Starter templates, a basic English word list, local dictionaries, keyboard shortcuts, high contrast and a low-resource mode.

## Known limitations

- An import warning protects the original ODT from ordinary Save. Some conversions lose content silently. Avoid editing the same file in two applications at once.
- Review coverage varies by command. Find and Replace can bypass recording and alter pending changes. DOCX conversion can lose tracked paragraph breaks.
- The PDF exporter can substitute characters or use image placeholders. Print uses the system WebView. Layout and repeated page regions can differ from the editor and from PDF.
- The app targets low-resource environments. Image-heavy revision history can consume substantial memory. Older physical hardware, additional assistive technologies and hands-on Windows use still need testing.
- Cloud sync, live collaboration, runtime plugins, legacy binary `.doc`, macros and full-document encryption are outside the current scope.

[Release notes](docs/releases/v0.2.0.md) · [Audit and workarounds](docs/AUDIT-v0.2.0.md) · [Compatibility tests](docs/COMPATIBILITY_TESTING.md)

## Validation

[Release CI](https://github.com/900Labs/900Word/actions/runs/52372187600) exercised native editing on hosted Intel macOS, Ubuntu and Windows. The [release workflow](https://github.com/900Labs/900Word/actions/runs/52373998046) built the source archive, dependency inventory and checksums. The offline check inspects source and permissions. It does not measure runtime traffic.

For a development checkout, run `npm run check` and `cargo test --workspace --locked`. Before a pull request, run `./scripts/verify-local.sh` with the [required tools](docs/QUALITY_GATE.md). The [public source scan](scripts/verify-public-release.sh) also runs as part of that check.

## Architecture

The [Rust document model](crates/word-core) owns document state. The [Svelte and Tauri app](apps/desktop) projects that state into ProseMirror. Separate crates implement [ODT](crates/word-odf), [DOCX](crates/word-docx), [exports](crates/word-export), [spelling](crates/word-spell) and [generated test documents](crates/word-fixtures).

## Documentation

- [Documentation index](docs/README.md) and [architecture](docs/ARCHITECTURE.md)
- [Roadmap](docs/ROADMAP.md) and [release evidence](docs/RELEASE_EVIDENCE.md)
- [Accessibility](docs/ACCESSIBILITY.md) and [languages](docs/I18N.md)
- [Privacy](docs/PRIVACY_MODEL.md), [threat model](docs/THREAT_MODEL.md) and [file handling](docs/FILE_FORMAT_SECURITY.md)

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md). Use generated examples for tests and update documentation when behavior changes.

## License

900Word is licensed under GPL-3.0-or-later. See [LICENSE](LICENSE) and [third-party licenses](THIRD_PARTY_LICENSES.md).
