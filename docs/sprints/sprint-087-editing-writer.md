# Sprint 087 — Editing, contents and revision history

**28 December 2026 · Local development branch.** Use the [Creek Crossing test files](../COMPATIBILITY_TESTING.md#sprint-087-contents-and-review) to try the workflow. The [previous guide](sprint-086-writer-usability.md#where-to-find-things) covers starting a document, formatting, tables, pictures and notes.

## Edit a table of contents

1. Apply **Heading 1**, **Heading 2** or **Heading 3** to section titles. Place the caret where the list belongs and choose **Insert → Table of contents**.
2. Choose **Edit contents**. Change the title, shorten a label or choose a different level to adjust indentation. Move rows with the arrows. The text below a renamed label identifies the original heading.
3. Remove a row with ×. Choose **Add a heading** to include a heading omitted from the list. To change the destination, remove the old row and add the new heading. **Apply** commits the changes together.
4. Click a link or press Enter on it to move to the heading. Editing the heading leaves a custom label alone.
5. Choose **Refresh contents** to preview a new list using the current headings. It keeps the title and replaces the labels, levels and ordering. Use **Cancel** to keep your version. To delete the whole list, choose **Edit contents → Remove contents**. Undo reverses either action.

A missing or repeated target needs attention. Remove the affected row or refresh the list. When a heading has pending changes, a refresh omits deleted text. A cached label can still contain old wording after the change is accepted.

## Recover a draft or review an edit

| What you need | Where to go | What survives reopening |
| --- | --- | --- |
| Return to an earlier draft | **Review → Revision history**. Choose an entry with the mouse or Up and Down. Check the excerpt, time and counts, then choose **Restore**. | Save to keep the restored draft. Each document session starts with empty history. |
| Ask someone to review a wording change | Turn on **Review → Record changes** before typing. Use **Review changes** to jump to the edit and accept or reject it. | Supported pending insertions and deletions travel with the document, including author, time and deleted text. |
| Keep a separate local recovery copy | Use **Autosave** to request a snapshot. | [Recovery copies](../PRIVACY.md) have a separate retention policy. |

Revision history lists up to 100 earlier Undo entries, newest first. A preview is an excerpt, so two drafts can look alike. Restoring marks the draft as changed while keeping its current path and any overwrite protection. Undo returns to the draft you just left. Restore also clears Redo.

## What changed during ordinary editing

An Undo in paragraph two used to leave the caret in paragraph one. Redo could leave focus outside the document. The editor now maps the previous caret or selection across a rebuild and returns focus after the operation. Repeated text can make an exact match ambiguous. The mapper prefers a change near the previous caret.

Consecutive recorded keystrokes can share one insertion until a pause or cursor move. Backspace and Delete respect whole characters, including combining marks and emoji. A supported paste receives its own revision identity. Text typed with recording off inside an existing deletion stays independent. The [checklist](../ACCESSIBILITY.md#editing-and-review-regression-checks) includes the very next keystroke after an action.

**Recording limits in Sprint 087.** See [Sprint 088](sprint-088-review-index.md) for updated paste and drag support. Use a text selection and Delete for whole words. Use one paragraph of text to replace a selection while recording. A complex paste over a selection leaves the selection in place. A complex insertion at the caret, drag-and-drop and structural edits can bypass recording. Keep a separate copy when those edits matter.

## What Writer kept

Writer Save As preserved a heading-derived index and a manually edited subset. Both reports retained an independently reviewable deletion and insertion. [Check the conversion limits](../FILE_FORMATS.md#contents-and-review-in-writer) before sharing. Writer can show deleted text and a recalculated index can replace custom wording.

See the [verification record](../RELEASE_EVIDENCE.md#sprint-087-editing-and-review) for the automated coverage. This sprint did not test Windows, sign applications or qualify older physical computers.

## Follow-up covered in [Sprint 088](sprint-088-review-index.md)

Exercise Writer’s **Update Index** on a renamed heading and an intentionally customized list. Check the stored links and labels after reopening. Extend recording to multi-paragraph paste and copy-drops, then try the same edits with a physical input method and a screen reader.
