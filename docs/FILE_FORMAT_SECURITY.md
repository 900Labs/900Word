# File Format Security

All external files are untrusted.

## Required Controls

- Maximum archive size.
- Maximum expanded size.
- Maximum entry count.
- Maximum path depth.
- Maximum XML depth.
- Maximum image size.
- No absolute paths.
- No parent-directory traversal.
- No symlinks.
- No encrypted package entries.
- No external entities.
- No remote relationships.
- No scripts, macros, embedded executables, or unsafe HTML.

## Implemented ODT Preflight

`word-odf` currently enforces:

- Maximum ZIP package size, entry count, per-entry size, total expanded size, path depth, XML depth, and image entry size. Per-entry and total expanded-size limits are enforced against the real decompressed byte count on every entry read, so a header that misrepresents its uncompressed size cannot bypass them.
- Rejection of absolute paths, backslash paths, parent-directory traversal, symlink entries, encrypted entries, executable/script-like entries, invalid or missing first-entry stored ODT mimetype values, and missing `content.xml`.
- Rejection of XML `DOCTYPE` declarations through the XML parser before content import.
- Rejection of embedded image payloads outside the PNG, JPEG, GIF, and WebP magic-byte allowlist, plus bounded pixel dimensions for PNG, JPEG, GIF and WebP images.
- Explicit empty directory entries are accepted after path, mode and payload checks. Files retain the strict path rules.
- ODT imports with warnings protect the original target in the live session. Omitted hidden or conditional sections report a separate warning.
- Writers validate entry and total expanded sizes, XML depth and the caller’s package size before the target can be replaced.
- Warning-based stripping of unsafe text links, unsafe internal link fragments, unsafe bookmark names, and unsafe or remote image references.

## Implemented DOCX Preflight

`word-docx` currently enforces:

- Maximum ZIP package size, entry count, per-entry size, total expanded size, path depth, and XML depth. Per-entry and total expanded-size limits are enforced against the real decompressed byte count on every entry read, so a header that misrepresents its uncompressed size cannot bypass them.
- Rejection of absolute paths, backslash paths, parent-directory traversal, symlink entries, encrypted entries, macro/executable-like entries, ActiveX, embedded object, script, and custom XML package areas.
- Rejection of XML `DOCTYPE` declarations through the XML parser before content import.
- Required `word/document.xml` presence.
- Relationship import limited to safe hyperlink targets, a single internal settings relationship to `word/settings.xml`, safe local header/footer targets under `word/`, safe local comments targets under `word/`, and safe local image targets under `word/media/`. Unsupported external relationships are ignored with generic warnings and never fetched.
- Header/footer relationship targets are accepted only when they resolve to simple package paths for `word/header*.xml` or `word/footer*.xml` parts that have already passed package preflight. Unsafe, missing, remote, or unsupported targets are ignored with generic warnings.
- Comments relationship targets are accepted only when they resolve to simple package paths for `word/comments.xml` or `word/comments*.xml` parts that have already passed package preflight. Unsafe, missing, remote, over-limit, malformed, unanchored, threaded/reply, or unsupported comment content is ignored with generic warnings and is not stored as hidden metadata.
- Image relationship targets are accepted only when they resolve to simple package paths under `word/media/` with PNG, JPEG/JPG, GIF, or WebP extensions. Image bytes are read only after package preflight and must match the allowlisted magic bytes and declared media type. Unsafe, missing, remote, mismatched, or unsupported targets are ignored with generic warnings.
- No remote media fetch, shell execution, external converter invocation, account lookup, or network behavior.

## Local Image Import Policy

Sprint 014 treats user-selected local images as untrusted input. The Rust desktop command rejects traversal-shaped paths, unsupported extensions, non-regular files, empty files, files over 8 MiB, and files whose magic bytes do not match the allowlisted PNG, JPEG, GIF, or WebP media type. Accepted image bytes are copied into embedded document assets under generated generic asset names. Source paths and source filenames are not stored.

Sprint 050 strips APP0-APP15 and COM marker payloads from accepted local JPEG/JPG imports before embedding the bytes. The scanner preserves accepted SOI/EOI, structural image segments, scan headers, and entropy-coded image data, and rejects malformed or ambiguous metadata-bearing JPEG marker structures with the existing generic unsupported-image error. It does not decode pixels, interpret EXIF, resize, downsample, recompress, recover arbitrary malformed JPEGs, add heavy image-processing dependencies, or change PNG/GIF/WebP import behavior.

Sprint 015 image presentation metadata is bounded document metadata only: editable alt text, caption text, alignment, and scale percentage. ODT save/reopen preserves 900Word-authored values in the `urn:900labs:900word:metadata` namespace without adding remote image loading, local path references, source filenames, scripts, or executable content.

## Recovery Snapshot Policy

Sprint 029 recovery snapshots use validated opaque local tokens and generic summaries only. Autosave writes owner-only recovery files on Unix, bounds retention to 3 snapshots per document and 20 snapshots overall, and keeps legacy single-file recovery tokens recoverable without writing new snapshots in that shape. Symlinked recovery entries are ignored during listing and rejected during recovery open. Opening a recovery snapshot still passes through the normal ODT size and package validation path, and the recovered draft is dirty and unsaved rather than adopting the recovery file as a save target.

## HTML Import Policy

HTML import must strip scripts, event handlers, unsafe CSS URLs, `javascript:`, unexpected `file:`, unsafe SVG, iframe, object, embed, and remote loads by default.

## Export Policy

Sprint 007 exporters write only to user-entered paths with validated `.txt`, `.html`, or `.pdf` extensions and no traversal components. Sprint 031 adds the same path validation and format/byte-count-only result policy for `.docx` conversion export. PDF results also include the substitution count and up to 16 code points for the selected pages.

HTML export is generated from `word-core`, escapes document text, strips unsafe link schemes, allows only `http`, `https`, `mailto`, and safe local `#fragment` text links, does not emit scripts, event handlers, iframe/object/embed content, remote images, local file references, or raw imported HTML, and includes a restrictive offline CSP meta tag. Sprint 014 allows only embedded `data:image/png`, `data:image/jpeg`, `data:image/gif`, and `data:image/webp` URLs generated from in-document asset bytes. Sprint 015 adds escaped image captions and bounded alignment/scale styles generated from document metadata. Sprint 016 emits only sanitized bookmark IDs as HTML `id` attributes. Print HTML uses the same sanitizer and adds page setup CSS for WebView print.

PDF export is a minimal generated document for smoke testing and simple sharing. It contains no local paths, hostnames, usernames, embedded files, remote references, scripts, or macros. Characters outside WinAnsi become question marks and trigger a warning after export.

DOCX export is a minimal generated package built from `word-core`. It contains no source local paths, hostnames, usernames, macros, scripts, ActiveX, custom XML, linked images, or remote images. External hyperlinks are emitted as ordinary DOCX hyperlink relationships only when their targets pass the local safe-link allowlist; 900Word does not open or prefetch them. Page-region exports generate local header/footer XML parts and document relationships. When even pages are enabled, export adds a minimal `word/settings.xml` containing `w:evenAndOddHeaders`. Import reads only that option from preflighted settings XML. Missing targets, multiple settings relationships and unsupported values warn and leave the option off. Image exports embed only valid bounded allowlisted in-document asset bytes as generated `word/media/` parts with generated relationship targets. Comment exports generate only `word/comments.xml`, a local document relationship, numeric DOCX comment IDs, and simple range/reference markers for valid anchored `word-core` comments.

## Writer ODT conversion

[Writer import](FILE_FORMATS.md#writer-odt-pictures-tables-and-notes) consumes bounded local XML and embedded assets after the usual package checks. Only explicit dimensions consistent with the accepted raster can supply inferred scale. Column repetitions must fit the editable table. Note references require unique identities and a supported structure. Hidden note content stays out of the visible fallback. Supported Writer text styles resolve to model marks and six-digit colors. XML style values never become arbitrary CSS.

Unsupported declarations still generate diagnostics and activate the existing protection for the original ODT. An ignored scripts declaration grants no execution privileges. Tests use generated files and compare the specific [Writer diagnostics](COMPATIBILITY_TESTING.md#sprint-086-writer-odt-check).

## Dictionary Input Policy

Hunspell-shaped `.aff` and `.dic` files are treated as untrusted local input. Sprint 006 supports UTF-8 word-list dictionaries only, enforces a per-file size limit for user dictionaries, ignores incomplete user dictionary pairs, validates language-tag filenames, and exposes no local dictionary paths to frontend state. Affix-rule expansion is deferred.

## Indexes and recorded text

Use the [ODT review limits](FILE_FORMATS.md#contents-and-review-in-writer) alongside package preflight. Cross-check index templates against visible rows and unique, local heading anchors. Keep an ambiguous index out of the editable table model. Test changes with mismatched IDs, duplicate declarations, hidden sections, malformed ranges and oversized deleted paragraphs. Only a supported marker in visible body content can bring a deleted passage back into the review model. Check the [reader tests](../crates/word-odf/src/lib.rs) for fallback behavior.

A Writer index alias is local to the parsed report. Verify the complete, unique heading range and the visible link before mapping it to a bookmark. A matching title alone cannot establish identity. The [paragraph review checks](../crates/word-core/src/tracked_paragraphs.rs) reject mismatched or duplicate pairs before joining text. Malformed marker attributes on import trigger warnings. Recheck both the editor and direct block commands after changing these rules.

A protected imported path stays protected across restoration of an earlier draft. History lookup is limited to entries still on the active Undo stack and uses an opaque token. The frontend receives summaries without paths.
