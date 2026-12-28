# Accessibility

Accessibility is a release requirement, not a polish task.

Initial requirements:

- Keyboard access to editor, toolbar, settings, and About views.
- Visible focus states.
- High-contrast theme.
- Screen-reader labels for controls.
- No hover-only commands.
- Text that fits at common desktop and laptop widths.

Sprint 005 adds keyboard traversal for workspace tabs with arrow, Home, and End keys. The editing toolbar and find/replace controls are button/input based, have labels or stable button text, and do not rely on hover-only actions.

Sprint 021 adds a tested shortcut helper for standard desktop command shortcuts, consistent visible hints in menus and tooltips, and guarded behavior for form fields. Editor-destructive shortcuts such as new, open, formatting, list, indent, link, undo, redo, replace, and export are not fired while focus is inside inputs, textareas, or selects; standard low-risk app commands such as save, save as, print, and find remain available globally.

Sprint 022 adds a comments sidebar using native buttons and textareas. Comment commands are not hover-only: users can open the panel with the toolbar or Insert Comment shortcut, enter a bounded comment body, add it to non-empty selected text, jump to a comment anchor, resolve/reopen, and delete with keyboard-focusable controls. Commented text receives a visible inline marker in the editor.

Sprint 023 adds a track changes toolbar toggle and review sidebar using native checkbox and button controls. Accept/reject, accept all/reject all, and jump-to-change actions are keyboard-focusable and not hover-only. Insertions and deletions receive visible inline text styling in addition to the review list labels.

Choose **Insert → Table of contents**. With a table present, choose **Edit contents** or **Refresh contents**. Tab and Shift+Tab move between enabled fields and actions. Each row has named label, level, move and remove controls. Escape cancels. Follow a heading link with Enter or a click.

Choose **Review → Revision history**. Up and Down change the selected revision and its preview. Tab reaches Cancel and Restore. Escape closes without changing the draft. The preview uses a polite live region for the selected excerpt. After Restore, use Undo to return to the later edit.

Footnotes and endnotes have visible superscript references with accessible names. Use **Insert** to add either kind. In **Review → Notes**, each **Edit** button includes the note label in its accessible name. The dialog exposes the character limit, disables empty or oversized submissions and supports keyboard cancellation. At narrower window sizes open the Notes sidebar from Review.

Sprint 026 adds Smart typing settings as native checkboxes in the Settings view. The toggles have stable labels, are keyboard-focusable, default off, and do not rely on hover-only behavior. Typed-input transforms use the existing editor surface and do not add modal interruptions or hidden background services.

The Stats and Document Inspector buttons are keyboard-focusable and expose `aria-expanded`. The panels have dialog labels but no explicit focus target or close control. In the [v0.2.0 audit](AUDIT-v0.2.0.md#access-packaging-and-filesystem-boundaries), Tab skipped Stats and Inspector behavior varied between browsers. Escape returns to the editor. Verify announcement and focus with native assistive technology before claiming full panel access.

The menu bar supports keyboard commands. In v0.2.0 the popups and commands lack matching menu and menuitem roles. Check the native accessibility tree, Arrow keys, Escape and focus restoration as the controls change.

Sprint 028 adds Settings checkboxes for larger toolbar controls, reduced motion, and low-resource mode. The controls default off, use native checkbox inputs, and remain independent of high contrast. Larger toolbar mode increases desktop toolbar click targets while preserving wrapping behavior. Reduced motion removes app-controlled transitions and animations. Low-resource mode suppresses nonessential automatic sidebar content and reduces decorative visual effects while preserving recovery, warnings, and panels opened by the user.

Accessibility smoke checks are part of the release hardening roadmap.

## Stabilization checks

The editor exposes a localized textbox name, multiline state and read-only state. File status uses a live region. A persistent notice explains source overwrite protection or unavailable recovery listings. Detailed import diagnostics can remain in English.

When testing draft decisions, check that Cancel receives focus first, Tab and Shift-Tab cycle the choices, Escape cancels, and an interrupted Save As leaves both selected text and Undo available. Repeat with large controls, high contrast and an RTL locale. Check the same controls with native assistive technology before making a platform claim.

## Sprint 081 input and keyboard checks

- While input method composition is active, shortcut handling leaves editing keys, Find Enter and composing modifier keys to the input method. This includes the legacy key code 229. With Track Changes on, finish the active candidate before saving, exiting or changing documents.
- For a tracked text input, compose `に` and commit `日本語`. Verify that only the committed insertion appears in review, the provisional text never becomes a tracked deletion and one Undo restores the original. Repeat with an existing selection and with a canceled composition.
- In the workspace and ribbon tab lists, Left and Right move by visual direction, including RTL. Home and End select the first and last logical tabs. Tab visits the active tab in each list. Escape from the open File menu restores focus to its trigger.
- The read-only editor accepts keyboard focus with a visible outline. Verify its name, read-only state and status announcements with a screen reader. The browser accessibility tree and synthetic composition events provide partial coverage. Record physical keyboards, input methods, assistive technology and host versions separately.

## Sprint 082 native Linux checks

The [AT-SPI check](../scripts/check-linux-accessibility.py) exercises the installed WebKitGTK engine in an isolated X11 session. It waits for the enabled **Blank document** button and activates it through AT-SPI. The menu can appear before startup work finishes. The test reads the editor name, role, multiline and editable states and typed text. Ctrl+N on the dirty document must expose the modal description and focus. Starting on Cancel, Shift+Tab reaches Save. Tab wraps to Cancel and then reaches Discard. Escape restores either the original caret offset or the selected text and leaves the draft unchanged.

The accessible role varies by host. Debian 12 with WebKitGTK 2.50.6 exposed `entry`. Ubuntu 22.04 with WebKitGTK 2.50.4 exposed `embedded` on the same binary. For that case require the WebKitGTK toolkit, both `xml-roles` and `computed-role` set to `textbox`, and `readonly=false`. Both paths require the visible name **Document editor**, the Text interface, editable and multiline states, successful focus and the exact typed draft. A generic embedded object must fail.

WebKitGTK can report reverse Tab with an unidentified key and a Tab code. The dialog handles that combination while leaving active input method events alone. The focus restoration path uses the original editor and document, so replacing a document cannot replay an old caret into the replacement. See [the quality gate](QUALITY_GATE.md#native-linux-chooser-and-accessibility-checks) for commands. Actual speech output, hardware input and Wayland remain separate checks.

## Everyday editing checks

Use a generated document. Run at 760 × 560 and 1280 × 800. Repeat in Arabic for right-to-left layout and with Large Toolbar and High Contrast. Keyboard input in a real WebView complements the [native probe](QUALITY_GATE.md#native-editing-workflow).

1. Press Enter on **Blank document** at startup. Type without clicking the page. Enter should start a second paragraph. Shift+Enter should leave a line break in that paragraph after further typing. Backspace and Delete at a compatible paragraph boundary should join the text.
2. Open **File** with the keyboard. Use Up and Down to move between commands and Left and Right between menus. Escape returns focus to the trigger. Check every menu edge and scroll to the final command.
3. On **Insert**, press Ctrl+F or Cmd+F. Verify that Find is visible, replace two matches, press Escape, then undo and redo. Use the same keys in other tabs. Check that regular text fields still receive normal editing commands.
4. Insert a page break at a top-level caret. Remove it with Backspace, undo, then select and delete the marker. Confirm the neighboring paragraphs and bookmarks survive. Use Tab and Shift+Tab in a table. At the outer boundaries keyboard focus can leave the table.
5. On **Insert**, choose **Footnote** or **Endnote**. Tab stays in the dialog. Cancel with Escape and resume typing at the caret. Open it again and commit with Ctrl+Enter or Cmd+Enter. Under **Review → Notes**, change the note, apply the edit, undo and check the same reference.
6. Save, reopen and inspect the text, breaks, table and notes. Verify the **Save As** label on a protected import and inspect its warnings. Repeat with a screen reader and a physical input method before making assistive technology or language claims.

## Editing and review regression checks

1. Type in paragraph two. Undo, immediately type another letter, and check its position. Repeat with Undo then Redo. Switch recording on from that paragraph and start typing without clicking again.
2. Select a pending change, accept or reject it and type at the restored selection. Try deleting one combining character or emoji, then inspect the whole change in Review.
3. Edit a contents label and level, reorder a row and follow it with Enter. Cancel a refresh and confirm the label survives. Apply a refresh and undo it.
4. Save, reopen and check that history starts empty. Make two edits and navigate the entries by keyboard. Restore, undo, then cancel a second restore. Confirm the path and the protected-file prompt.
5. Check English, Spanish and Arabic at minimum size, including large controls and high contrast. Verify visible focus and scrolling to the last row in long lists. Test spoken announcements and physical input methods on an equipped host.

## Paste, drag and keyboard review

1. Place the caret in a body paragraph and open **Edit → Paste as plain text…** from the keyboard. Repeat with the Home clipboard button. Check the dialog name, text box label, shortcut guidance and disabled empty Insert. Tab and Shift+Tab should cycle inside.
2. Enter three lines with the middle one empty. Cancel and check the original selection. Reopen, paste and confirm with Ctrl+Enter or Cmd+Enter. Type immediately, undo typing, then undo the paste.
3. Record a paste over selected words. Verify that Review shows a deletion plus one insertion with two ¶ separators. Save and reopen in 900Word. Reject both to recover the original. Undo and accept both to keep three paragraphs.
4. Drag unmarked words, then copy a marked insertion. Check the review count and identities. Repeat by pasting text from the keyboard. A table drop while recording should announce a limit and leave the draft alone. Dropping a file must never navigate away.
5. Tab to the last row of a long contents list. Check the focus ring above the actions, then change a label and check for Writer guidance. Repeat at minimum size with large controls, RTL and high contrast. Verify spoken labels, changes and caret placement with assistive technology and a physical keyboard.
