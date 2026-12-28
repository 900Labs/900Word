# Sprint 086 — Writer ODT fidelity and everyday editing

**28 December 2026 · Local development branch.** An illustrated report now keeps its image descriptions, caption attachments, unequal table columns and note anchors through a Writer save and a second 900Word conversion. The editor starts typing immediately after you choose a blank document.

## Where to find things

| Task | Action |
| --- | --- |
| Start writing | Press Enter on **Blank document** at startup. Use **Open** for a file or choose a card in the template gallery. **Manage templates** is beside the gallery. |
| Save or export | New, Open, Save and Export PDF are above the editor. Look for **Unsaved changes** beside the title. **Save As** on a protected import keeps the source separate. |
| Format text | Use **Home** for type, headings, alignment and lists. To change the paragraph style itself, use **Format → Update style from selection**. |
| Start a line, paragraph or page | Shift+Enter adds a line, Enter starts a paragraph and Ctrl+Enter or Cmd+Enter adds a page break. **Insert → Page break** works at a caret in a main-body paragraph or heading. Select the separator and press Delete to remove it. |
| Work with a table | Choose rows and columns on **Insert**, then **Insert table**. Click inside the table to reveal row and column actions. Use Tab or Shift+Tab between cells. |
| Add a picture or note | Choose **Insert image**, **Footnote** or **Endnote** on **Insert**. Use **Review → Notes → Edit** to revise an existing note. Applying the edit preserves its anchor and can be undone. |
| Find and replace | Use **Find** from any editor tab or press Ctrl+F or Cmd+F. Escape returns focus to the document. Open **Navigation** for headings and search. |

## What was failing

The old ribbon could consume the entire 760 × 560 workspace. Choosing a blank document left focus outside the editor. A regular Enter could leave two sentences in the same paragraph, and Backspace at a paragraph boundary failed to join the text. Find could open on a hidden tab. Menu edges could disappear beyond the window in both layout directions.

The [keyboard checks](../ACCESSIBILITY.md#everyday-editing-checks) now cover these paths. At 760 × 560, the actual macOS app had 279 pixels for the blank editor after window decorations. Mounted browser checks covered two window sizes, two engines, right-to-left layout and larger controls. These were engineering tests with generated content. Ease of use with new writers and screen-reader speech still need direct observation.

## What survived the Writer conversion

The [survey](../../crates/word-fixtures/tests/writer_fidelity.rs) retained both original picture payloads, scale, placement, descriptions and captions, nine cells in 25/25/50 columns and two kinds of note. A second check caught linked lines collapsing, paragraph spacing disappearing, and loss of bold, color and highlighting in the older report. The corrected set matched all 24 same-host Writer page comparisons. See [the reproduction steps](../COMPATIBILITY_TESTING.md#sprint-086-writer-odt-check) and [verification record](../RELEASE_EVIDENCE.md#sprint-086-writer-and-everyday-editing).

## Limits and next priority

Keep your original. Writer may renumber notes or strip metadata and the three declaration warnings still require a separate native copy. Older files may already lack the image description or an unambiguous caption marker. The editor has a continuous page view with explicit separators and estimated page counts. The lightweight PDF exporter has [separate image limits](../FILE_FORMATS.md).

A generated contents list can look correct after a Writer save yet reopen as ordinary links. [Sprint 087](sprint-087-editing-writer.md) checks both editable contents and review history. Hands-on Windows work, Windows and macOS signing, physical older hardware, physical printing and assistive technology acceptance remain outside this run.
