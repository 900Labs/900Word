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

Sprint 024 adds the table-of-contents insert/update command inside the existing File menu as a native button. Generated TOC blocks render in the editor as a visible document block with normal focusable internal links where safe bookmark targets exist; the command and links are not hover-only.

Sprint 025 adds footnote and endnote insert buttons to the existing review/comments toolbar group plus a compact Notes sidebar for stored note bodies. The controls are native buttons with stable labels and are not hover-only. Inserted references render as visible inline superscript atoms with screen-reader labels for the note kind and visible label; note body entry uses a simple local prompt in this MVP, and existing note bodies are readable through keyboard-focusable sidebar content.

Sprint 026 adds Smart typing settings as native checkboxes in the Settings view. The toggles have stable labels, are keyboard-focusable, default off, and do not rely on hover-only behavior. Typed-input transforms use the existing editor surface and do not add modal interruptions or hidden background services.

Sprint 027 expands the bottom-toolbar Stats button into a keyboard-focusable document information panel with `aria-expanded` state and a dialog label. The always-visible bottom toolbar stays compact, while the expanded panel uses text labels and values rather than hover-only status. Estimated page and reading-time values are explicitly labelled in the panel copy.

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

The [AT-SPI check](../scripts/check-linux-accessibility.py) exercises the installed WebKitGTK engine in an isolated X11 session. It reads the editor name, role, multiline and editable states, typed text, modal description and focus. Starting on Cancel, Shift+Tab reaches Save. Tab wraps to Cancel and then reaches Discard. Escape restores either the original caret offset or the selected text and leaves the draft unchanged.

WebKitGTK can report reverse Tab with an unidentified key and a Tab code. The dialog handles that combination while leaving active input method events alone. The focus restoration path uses the original editor and document, so replacing a document cannot replay an old caret into the replacement. See [the quality gate](QUALITY_GATE.md#native-linux-chooser-and-accessibility-checks) for commands. Actual speech output, hardware input and Wayland remain separate checks.
