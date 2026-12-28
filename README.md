<div align="center">
  <h1>900Word</h1>
  <p><strong>Offline-first word processing for low-resource environments.</strong></p>
  <p>Free. Local. Open.</p>

  <a href="https://github.com/900Labs/900Word">Repository</a> -
  <a href="#features">Features</a> -
  <a href="#build-from-source">Build From Source</a> -
  <a href="#documentation">Documentation</a> -
  <a href="#contributing">Contributing</a>
</div>

---

900Word is a local-first desktop word processor designed for communities where expensive subscriptions, constant connectivity, and high-end hardware are not realistic assumptions.

The first release track focuses on safe local document editing with OpenDocument Text (`.odt`) as the native format. DOCX support is import/export conversion only. Network sync, real-time collaboration, runtime plugins, legacy binary `.doc`, and full encryption are intentionally deferred until their security and privacy designs are documented and tested.

## v0.2.0 source release candidate

This candidate is for developers and early testers who build from source. [Read the release notes](docs/releases/v0.2.0.md) for changes since [v0.1.0](docs/releases/v0.1.0.md), including draft protection, revision history, recorded paste and editable tables of contents.

Save in ODT to continue editing. Use a copy for DOCX conversion, check import warnings and resolve tracked edits in 900Word before sharing. Other editors can drop review information while keeping deleted text visible. TXT, sanitized HTML, lightweight PDF and WebView printing are available. Telemetry is off by default.

The [evidence ledger](docs/RELEASE_EVIDENCE.md#sprint-089-source-candidate) lists the tested documents and environments. Check the [known Linux dependency risks](docs/sprints/sprint-089-release-readiness.md#dependency-review) before using this build.

## Testing the current source

[Writing and draft protection](docs/sprints/sprint-078-writing-workflow.md), [document integrity](docs/sprints/sprint-079-document-integrity.md), [output qualification](docs/sprints/sprint-080-output-qualification.md), [native acceptance](docs/sprints/sprint-081-native-acceptance.md), [Windows and Linux checks](docs/sprints/sprint-082-windows-acceptance.md), [DOCX round trips](docs/sprints/sprint-083-document-fidelity.md), [numbering, dates and images](docs/sprints/sprint-084-numbering-dates-images.md), [multi-page reports in Writer](docs/sprints/sprint-085-multipage-writer.md), [Writer fidelity and everyday editing](docs/sprints/sprint-086-writer-usability.md), [contents and revision history](docs/sprints/sprint-087-editing-writer.md) and [recorded paste, drag and Writer updates](docs/sprints/sprint-088-review-index.md) describe the changes since v0.1.0. See [release readiness](docs/sprints/sprint-089-release-readiness.md) for verification.

- Press **Enter** on **Blank document** to start typing. Use **Home** for formatting, **Insert** for images, tables, notes and page breaks, and **Review → Notes → Edit** to revise an existing note.
- **Enter** starts a paragraph and **Shift+Enter** inserts a line break. Use **Ctrl+Enter** or **Cmd+Enter** for a page break. **Find** stays available across the editor tabs. Press **Escape** to resume typing.
- Paste with **Ctrl+V** or **Cmd+V**. To preview plain text, choose **Edit → Paste as plain text…** or the clipboard on **Home**. [Review a paste or move](docs/sprints/sprint-088-review-index.md) before sharing.
- Apply **Heading 1**, **2** or **3** to section titles. Choose **Insert → Table of contents**. Use **Edit contents** for custom labels, levels and order. **Refresh contents** previews the current headings before you replace those edits. Follow a link to resume editing at its heading. Writer’s **Update Index** replaces custom rows with the current outline.
- **Review → Revision history** shows up to 100 earlier edits in the current document session. Select one to preview it. **Restore** changes the draft and can be undone. Save to keep that draft. Reopening starts a new history.
- Turn on **Review → Record changes** to keep supported text edits in the document for review. Resolve pending changes and check custom contents labels before sharing. [Writer can retain deleted text](docs/FILE_FORMATS.md#contents-and-review-in-writer).
- **Save** opens a chooser if the document has no native path or the original ODT is protected after a warning. Keep the original and choose a different name. Export writes a separate copy.
- **Autosave** is a manual local snapshot. Normal macOS Quit requests, including the AppKit path used by the Dock, now use the draft prompt. Save before logging out or shutting down. Force Quit can still discard work.
- **Print** uses a fresh page for each request. Cancel the system dialog to return to the draft. The macOS preview closes automatically when the print operation ends.
- In **Settings → Headers and footers**, turn on **Different even pages** for pages 2, 4 and so on. **Different first page** controls the opening page separately. Leave a field empty to suppress the regular text. Turning an option off keeps its text in your ODT. Clear unwanted text before sharing.
- Choose **Date format**. Click **Date** to append a field to the desired region, then **Apply Headers and Footers**. Existing fields keep their format.
- **Review before sharing.** Pending deleted text can appear in the copy. PDF reports substitutions for characters it cannot encode. Check the exported pages before sending them.
- Use the [native workflow test](docs/QUALITY_GATE.md#native-editing-workflow) to exercise editing, draft prompts and real file I/O with temporary files.

## Features

Current foundation:

- Tauri v2 desktop shell with a Rust backend and Svelte 5 frontend.
- ProseMirror editing surface projected from a Rust-owned document model.
- Editor, Settings, and About shell views for the desktop workspace.
- Constrained ProseMirror schema for the current `word-core` projection.
- ODT MVP package read/write for paragraphs, headings, inline marks, links, lists, tables, page breaks, metadata, named styles, and allowlisted embedded image bytes.
- Bounded DOCX import/export conversion for paragraphs, Heading 1-3, basic inline marks, safe hyperlinks, simple lists, simple tables, simple page-region headers/footers/page fields, embedded PNG/JPEG/GIF/WebP image assets, simple anchored comments, simple text-only tracked insertions/deletions, and simple footnotes/endnotes, with warnings for degraded imports.
- Local file workflow commands for new/open/save/save-as, autosave, recovery drafts, and privacy-preserving recent document tokens.
- Editing toolbar controls for undo/redo, inline marks, paragraph/heading styles, find/replace, sanitized starter templates, ODT-backed page setup metadata, and keyboard-accessible view traversal.
- Hunspell-shaped word-list spell-check loading with a generated minimal `en-US` bootstrap dictionary, user dictionary folder support, missing-dictionary fallback, and initial UI localization.
- Local TXT, sanitized HTML, lightweight paginated PDF with page-range export, simple table boxes, bounded JPEG image embedding, visible figure placeholders for unsupported image payloads, and bounded safe external URI annotations, plus minimal DOCX export-to-path workflows and a WebView print flow using sanitized print HTML.
- Rust workspace crates for document model, ODT/DOCX handling, spell-check boundaries, export, and sanitized fixtures.
- Generated JSON fixtures with multilingual sample content only.
- No telemetry by default.
- Offline startup smoke tests for the desktop boot path.
- GPL-3.0-or-later licensing.
- Public-release privacy checks for local paths, hostnames, secrets, and generated artifacts.

### Known limitations

- No official signed installers, notarized packages, or automatic binary update channel.
- No cloud sync, accounts, collaboration, remote document storage, or plugin runtime.
- `.odt` is the canonical saved format; DOCX remains a conversion boundary and may degrade unsupported structures with warnings.
- External office-suite compatibility claims are limited to evidence captured from generated or sanitized placeholder documents.
- Deterministic pagination, full print-layout fidelity, broad Word/LibreOffice feature parity, legacy `.doc`, rich style management, mail merge, macros, and full-document encryption remain deferred.
- Hunspell support is still bounded; full affix expansion, broader dictionary compatibility, and richer dictionary packaging remain future work.
- Accessibility, keyboard navigation, localization, and high-contrast behavior need continued testing across platforms.

## Architecture

900Word uses one durable source of truth:

1. `word-core` owns the normalized document model.
2. ProseMirror is an editing projection in the desktop UI.
3. ODT is the persisted package format for saved documents.
4. Rust import/export code sanitizes external content before it reaches the frontend.

Repository layout:

```text
900Word/
├── apps/desktop/            # Tauri v2 + Svelte 5 desktop app
├── crates/word-core/        # Document model, commands, undo/redo, stats
├── crates/word-docx/        # DOCX import/export conversion boundary
├── crates/word-odf/         # ODT package validation and read/write boundary
├── crates/word-spell/       # Spell-check dictionary boundary
├── crates/word-export/      # TXT, HTML, and lightweight PDF export adapters
├── crates/word-fixtures/    # Sanitized generated fixtures only
├── docs/                    # Public documentation, ADRs, sprint records
└── scripts/                 # Validation and release-preflight scripts
```

## Build From Source

Prerequisites:

- Rust 1.88+
- Node.js 20.19+, 22.12+, or 24+
- Tauri v2 system dependencies for your operating system

```bash
git clone https://github.com/900Labs/900Word.git
cd 900Word
npm ci
npm run check
cargo test --workspace --locked
npm run tauri:dev
```

Use the official Tauri prerequisite guide for OS-specific native packages: <https://v2.tauri.app/start/prerequisites/>.

## Validation

Run the local quality gate before opening a pull request:

```bash
./scripts/verify-local.sh
```

Run the public-release privacy gate before changing repository visibility or publishing a release:

```bash
./scripts/verify-public-release.sh
```

## Documentation

- [Documentation index](docs/README.md)
- [Architecture](docs/ARCHITECTURE.md)
- [Roadmap](docs/ROADMAP.md)
- [Quality gate](docs/QUALITY_GATE.md)
- [Public release checklist](docs/PUBLIC_RELEASE.md)
- [Release evidence](docs/RELEASE_EVIDENCE.md)
- [v0.2.0 release notes](docs/releases/v0.2.0.md)
- [v0.1.0 release notes](docs/releases/v0.1.0.md)
- [Threat model](docs/THREAT_MODEL.md)
- [Privacy model](docs/PRIVACY_MODEL.md)
- [File format security](docs/FILE_FORMAT_SECURITY.md)

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md). Contributions must include matching documentation updates when behavior, workflows, public APIs, or contributor expectations change.

## License

900Word is licensed under GPL-3.0-or-later. See [LICENSE](LICENSE) and [THIRD_PARTY_LICENSES.md](THIRD_PARTY_LICENSES.md).
