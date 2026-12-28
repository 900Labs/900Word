# Sprint 080 — Output and source qualification

## Scope and decisions

Keep lightweight PDF generation separate from WebView printing. Qualify the exact revision with generated documents. No release, installer or automatic update is part of this sprint.

## Deliverables

- PDF pagination measures Helvetica glyph widths and checks available body space, including page regions, figures and table rows. A layout that cannot advance returns a recoverable error. Distinct paragraphs in a table cell keep separate line boundaries.
- Text uses WinAnsi for supported Western characters. The writer returns bytes and replacement counts for the selected pages, with at most 16 example code points. A saved PDF with substitutions opens a warning. A subsequent clean export has no previous warnings.
- Export and Print ask before sharing a document with pending deletions. Cancel is the safe default. Accept the deletions first to remove the marked text from the copy.
- macOS uses a dedicated print preview because Tauri prints the whole WebView. Only that preview can consume its in-memory page. It rejects links and new windows. Other hosts wait for a sandboxed frame and fonts, permit the print dialog and keep scripts disabled.
- The editable surface has a localized accessible name and read-only state. Keyboard navigation, status messages, recovery warnings, focus restoration and start screen layout have regression coverage.

## Validation and evidence

Run [the source checks](../QUALITY_GATE.md) and [external fixture process](../COMPATIBILITY_TESTING.md). The [evidence ledger](../RELEASE_EVIDENCE.md) distinguishes local results from release evidence.

- The original constrained page with a table returned an actionable error. Poppler 26.09.0 extracted all 20 wide `WWW` groups plus the end marker within A4 bounds. A selected clean page returned zero replacements after an export containing substitutions.
- The native test checks the PDF warning, canceled disclosure and a deliberate export that contains pending deletion text. The optional macOS `--preview` test reached the native print request with a generated page. It does not submit a job.
- Headless LibreOfficeDev rendered all three columns from the generated table. A separate formatted range comment survived a Save As and reopen. Tests with converted documents found remaining losses described in [Sprint 079](sprint-079-document-integrity.md).
- Browser probes exercised keyboard navigation, high contrast, large controls, Arabic right-to-left layout and Spanish labels. Detailed diagnostics may remain in English.

## Follow-ups before wider claims

See [Sprint 081](sprint-081-native-acceptance.md) for subsequent native results and remaining platform checks. The original follow-up was to observe preview, cancellation and repeat printing on supported desktop hosts. Verify native screen readers, input methods, actual file dialogs and macOS Dock Quit. Run the visual office-suite matrix and capture launch, idle memory, input latency, save and export on declared low-resource hardware. Record any limitations in release notes. The local run cannot establish those results.
