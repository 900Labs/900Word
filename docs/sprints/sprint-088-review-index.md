# Sprint 088 · Paste, drag and Writer’s Update Index

**28 December 2026 · Local development after v0.1.0.** Use a copy of your document for review.

## Paste a few paragraphs

1. Turn on **Review → Record changes**. Put the caret in a body paragraph or select ordinary text within that paragraph.
2. Paste directly with **Ctrl+V** or **Cmd+V** to keep supported inline formatting. For plain text, use the clipboard button on **Home** or choose **Edit → Paste as plain text…**. Paste into the box, check the text, then choose **Insert** or press **Ctrl+Enter** or **Cmd+Enter**. Escape cancels.
3. In **Review**, look for one insertion. A ¶ in its preview shows a break. A replacement has a separate deletion for the old words. One Undo reverses the paste.
4. Save as ODT and reopen in 900Word. Accepting the insertion keeps the paragraphs, including any blank lines. Rejecting it rejoins the original text. Decide separately whether to delete the old words. **Reject all** also rejects unrelated changes.

For example, replace “Monday” in “Meet Monday at noon” with “Tuesday”, a blank line and “Bring supplies”. Accept both changes to keep three paragraphs with “at noon” on the last one. Reject both to recover the original sentence.

Use one ordinary body paragraph as the destination for a multi-paragraph paste. Selections containing revisions, notes or incomplete characters need attention first. Tables, lists, headings and objects on the clipboard may be refused while recording. Try the plain-text preview if you only need their words. Resolve a pending break before changing paragraph structure or inserting a block between the pasted paragraphs.

## Move or copy text

Drag ordinary selected text to a new position. While recording, a move leaves a deletion at the source and an insertion at the destination. Review both. Moving text across paragraphs leaves the original breaks in place. Accepting a move of all the text in a paragraph can leave an empty paragraph. Copying produces only an insertion with a fresh identity. To copy with the keyboard, use **Ctrl+C** then **Ctrl+V**, or the corresponding **Cmd** shortcuts.

A recorded move of existing revisions or objects is blocked. With recording off, a move keeps the original revision IDs and a copy drops them. To open a file use **File → Open**.

**Before sharing**, finish reviewing paragraph changes in 900Word and inspect the saved copy. Other editors can discard the document’s review metadata and show deleted text. DOCX conversion retains visible paragraphs without the information needed to reject their breaks. [Format limits](../FILE_FORMATS.md#contents-and-review-in-writer)

## Update a contents list in Writer

| Action | Expected result on the two generated reports |
| --- | --- |
| Save As in Writer | Preserves the custom list, including its labels and order. |
| Update Index in Writer after a heading rename | Keeps the title and replaces the entries with the current outline. Previously omitted headings return. |
| Open that result in 900Word | Follow each rebuilt link by click or Enter. Use **Insert → Edit contents** to customize it again. Save under a new name when prompted. |

Keep a copy of a hand-edited list before recalculating it. We require a verified link to a heading because repeated labels can make a text match ambiguous. The contents dialog warns when entries differ from the outline. [Repeat the Writer test](../COMPATIBILITY_TESTING.md#sprint-088-writer-update-index)

## Usability checks

The task walkthrough found three practical problems. Paste was hard to find, the narrow Review summary split words, and WebKit briefly left the last focused contents row behind the footer. The updated controls expose Paste in two places, give each Review item a full row, and scroll the focused item into view on Tab. Dragging or pasting unsupported content while recording leaves the draft unchanged and explains what to try.

Both native workflow sizes passed on macOS and Linux. The keyboard checks included an isolated Orca run with logged speech output. The [verification record](../RELEASE_EVIDENCE.md#sprint-088-paste-drag-and-writer-update-index) distinguishes automated input and native file checks from human testing. No participant study was conducted. Hands-on Windows checks, signing and older hardware remain deferred.

## Suggested next checks

Try a physical input method and a screen reader with a long multilingual draft. Exercise overlapping revisions and investigate standard ODF paragraph-change exchange before extending tracked paste to more destinations. Compare Writer’s page-number templates and review styling across versions.
