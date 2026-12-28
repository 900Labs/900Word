// This script is embedded only in the native test example, never the application.
(async () => {
  const invoke = window.__TAURI_INTERNALS__.invoke;
  const emit = (event, payload = null) => invoke('plugin:event|emit', { event, payload });
  const $ = (selector) => document.querySelector(selector);
  const editor = () => $('.ProseMirror');
  const idle = () => $('main:not([inert])') && !$('dialog[open]');
  const state = () => invoke('get_document_file_state');
  const documentState = () => invoke('get_document_state');
  const text = 'Sample 李明';
  const everydayText = 'Checklist: draft draft';
  const replacedText = 'Checklist: ready ready';
  const everydayNote = 'Check the generated inventory before sending.';
  const everydayItems = ['Pack the folder', 'Confirm the count'];
  const everydayCells = ['Item', 'Count', 'Folders', '2'];
  const contentsHeading = 'Generated agenda';
  const contentsTitle = 'Meeting guide';
  const contentsLabel = 'Agenda overview';
  const reviewBody = 'Check the folder.';
  const pendingDeletion = ' Draft reminder.';
  const transferHeading = 'Transfer checklist';
  const transferBody = 'Status: OLD. Keep the checklist.';
  const pastedLines = ['Boxed', 'Counted', 'Ready'];
  const times = {};
  const minimumLayout = window.probeMinimumLayout ? {} : undefined;
  async function until(description, check, timeoutMs = 4500) {
    const start = performance.now();
    while (!await check()) {
      if (performance.now() - start > timeoutMs) throw new Error(description);
      await new Promise(resolve => setTimeout(resolve, 16));
    }
  }
  function shortcut(key, shiftKey = false, code) {
    window.dispatchEvent(new KeyboardEvent('keydown', {
      key, code, shiftKey, ctrlKey: true, bubbles: true, cancelable: true
    }));
  }
  function pressKey(key) {
    document.activeElement.dispatchEvent(new KeyboardEvent('keydown', {
      key, code: key, bubbles: true, cancelable: true
    }));
  }
  async function checkMinimumWorkspace(view) {
    if (!minimumLayout) return;
    const pane = view === 'start' ? '#start-view' : '#editor-view';
    await until(`${view} has less than 200px of usable workspace at the minimum window size`, () => {
      const bounds = $(pane)?.getBoundingClientRect();
      const { innerWidth: width, innerHeight: height } = window;
      const workspaceHeight = bounds?.width > 0
        ? Math.floor(Math.max(0, Math.min(height, bounds.bottom) - Math.max(0, bounds.top))) : 0;
      minimumLayout[view] = { width, height, workspaceHeight };
      return workspaceHeight >= 200;
    });
  }
  async function waitForDraftDecision() {
    await until('missing draft decision', () => $('.draft-dialog[open]'));
    await until('unsafe default focus', () => document.activeElement.matches('button[value="cancel"]'));
  }
  async function choose(value) {
    await waitForDraftDecision();
    $('.draft-dialog[open] button[value="' + value + '"]').click();
    await until('draft transition stuck', idle);
    if (editor().textContent !== text || !(await state()).dirty) throw new Error('draft lost');
  }
  async function testNativeQuit(decision) {
    for (const [choice, expectedStatus] of [['cancel', null], ['save', null], ['save', 'file not found']]) {
      await emit('probe-appkit-quit');
      await choose(choice);
      if ((await state()).has_current_path) throw new Error('canceled or failed quit save adopted a path');
      if (expectedStatus && $('.document-status')?.textContent.trim() !== expectedStatus) {
        throw new Error('failed quit save did not report the missing parent');
      }
    }
    shortcut('z');
    await until('undo lost after canceled or failed Quit', () => idle() && editor()?.textContent === text && !editor().querySelector('strong,b'));
    shortcut('z', true);
    await until('redo lost after canceled or failed Quit', () => idle() && editor()?.querySelector('strong,b')?.textContent === text);

    if (decision === 'discard') {
      shortcut('s', true);
      await until('save before Discard and Quit', async () => {
        const file = await state();
        return idle() && file.has_current_path && !file.dirty;
      });
      editor().focus();
      const selection = document.getSelection();
      selection.selectAllChildren(editor().firstElementChild);
      selection.collapseToEnd();
      document.execCommand('insertText', false, ' discarded');
      await until('discard case did not become dirty', async () => {
        return editor().textContent === `${text} discarded` && (await state()).dirty;
      });
    }

    await emit('probe-appkit-quit');
    await waitForDraftDecision();
    const file = await state();
    await emit('probe-native-quit-checkpoint', {
      decision, beforeQuitText: editor().textContent, dirty: file.dirty, hasPath: file.has_current_path
    });
    $('.draft-dialog[open] button[value="' + decision + '"]').click();
    await until(`AppKit ${decision} and Quit did not exit`, () => false);
  }
  async function testNativeDialogs() {
    const readDocument = () => invoke('get_document_state');
    await until('bold draft did not reach Tauri', async () => {
      const document = await readDocument();
      return idle() && document.sections[0].blocks[0].value.inlines[0]?.marks.includes('Bold');
    });
    const original = JSON.stringify(await readDocument());
    await emit('probe-dialogs-ready', true);
    const canceled = [];
    for (const [key, shift, panel] of [['o', false, 'NSOpenPanel'], ['s', true, 'NSSavePanel']]) {
      shortcut(key, shift);
      await until(`${panel} cancellation did not return to the editor`, () => {
        return window.probeCanceledPicker === panel && idle();
      }, 22000);
      const file = await state();
      if (!file.dirty || file.has_current_path || editor().querySelector('strong,b')?.textContent !== text ||
          JSON.stringify(await readDocument()) !== original) {
        throw new Error(`${panel} cancellation changed the draft`);
      }
      canceled.push(panel);
    }
    shortcut('z');
    await until('undo lost after native chooser cancellation', () => idle() && editor()?.textContent === text && !editor().querySelector('strong,b'));
    shortcut('z', true);
    await until('redo lost after native chooser cancellation', () => idle() && editor()?.querySelector('strong,b')?.textContent === text);
    await emit('probe-result', { ok: true, canceledNativePickers: canceled, draftUnchanged: true, undoRedoPreserved: true });
  }
  async function hasFormattedFooter() {
    const section = (await invoke('get_document_state')).sections[0];
    const inlines = section.page_regions?.footer?.blocks[0]?.value.inlines;
    return inlines?.length === 2 && inlines[0].text === 'Issued ' && inlines[1].field === 'date_dmy';
  }
  async function hasEvenRegions() {
    const regions = (await invoke('get_document_state')).sections[0].page_regions;
    const header = regions?.even_header?.blocks[0]?.value.inlines;
    const footer = regions?.even_footer?.blocks[0]?.value.inlines;
    return regions?.different_even_pages && header?.length === 1 && header[0].text === 'Even header'
      && footer?.length === 2 && footer[0].text === 'Even page ' && footer[1].field === 'page_number';
  }
  async function insertPageRegions() {
    $('#settings-tab').click();
    await until('missing date format selector', () => $('#page-region-date-format')?.offsetWidth);
    const selector = $('#page-region-date-format');
    selector.value = 'date_dmy';
    selector.dispatchEvent(new Event('change', { bubbles: true }));
    const footer = document.querySelectorAll('.page-regions-grid textarea')[1];
    footer.value = 'Issued ';
    footer.dispatchEvent(new Event('input', { bubbles: true }));
    document.querySelectorAll('.page-regions-grid .field-button-row')[1].querySelector('button:last-child').click();
    await until('formatted date token missing', () => footer.value === 'Issued {{date_dmy}}');
    const toggle = $('#different-even-pages');
    if (toggle.checked || $('#even-header') || $('#even-footer')) throw new Error('even pages initially enabled');
    toggle.click();
    await until('even page controls missing', () => $('#even-footer')?.offsetWidth);
    for (const [id, value] of [['#even-header', 'Even header'], ['#even-footer', 'Even page ']]) {
      $(id).value = value;
      $(id).dispatchEvent(new Event('input', { bubbles: true }));
    }
    $('#even-footer').closest('.page-region-editor').querySelector('.field-button-row button').click();
    await until('even page number token missing', () => $('#even-footer').value === 'Even page {{page_number}}');
    toggle.click();
    await until('even page controls still visible', () => !$('#even-footer'));
    toggle.click();
    await until('even page draft lost', () => $('#even-footer')?.value === 'Even page {{page_number}}');
    $('.page-regions-grid + button').click();
    await until('formatted date did not reach Rust', hasFormattedFooter);
    await until('even page fields did not reach Rust', () => idle() && hasEvenRegions());
    $('#editor-tab').click();
    await until('return to editor', () => editor()?.offsetWidth && idle());
  }
  async function testNativeSelection() {
    shortcut('s', true);
    await until('native Save As did not persist the generated draft', async () => {
      const file = await state();
      return window.probeSelectedPicker === 'save' && idle() && file.has_current_path && !file.dirty;
    }, 125000);
    const readBlocks = async () => (await invoke('get_document_state')).sections[0].blocks;
    const saved = JSON.stringify(await readBlocks());

    editor().focus();
    const selection = document.getSelection();
    selection.selectAllChildren(editor().firstElementChild);
    selection.collapseToEnd();
    document.execCommand('insertText', false, ' pending edit');
    await until('in-memory edit did not become dirty', async () => {
      return editor().textContent === `${text} pending edit` && (await state()).dirty;
    });

    shortcut('o');
    await until('native Open did not reach the draft decision', () => {
      return window.probeSelectedPicker === 'open' && $('.draft-dialog[open]');
    }, 125000);
    if (editor().textContent !== `${text} pending edit`) throw new Error('Open changed the draft before its decision');
    $('.draft-dialog[open] button[value="discard"]').click();
    await until('native Open did not restore the expected saved draft', async () => {
      const file = await state();
      return idle() && file.has_current_path && !file.dirty && editor()?.querySelector('strong,b')?.textContent === text;
    });
    if (editor().textContent !== text || JSON.stringify(await readBlocks()) !== saved) {
      throw new Error('reopened document blocks differ from the saved model');
    }
    await emit('probe-result', { ok: true, selectedNativePickers: ['save', 'open'], draftDecision: 'discard', savedBlocksRestored: true });
  }
  function caretAtEnd(node) {
    editor().focus();
    const selection = document.getSelection();
    selection.selectAllChildren(node);
    selection.collapseToEnd();
    document.dispatchEvent(new Event('selectionchange'));
  }
  function enterText(node, value) {
    caretAtEnd(node);
    document.execCommand('insertText', false, value);
  }
  function inputValue(node, value) {
    node.value = value;
    node.dispatchEvent(new Event('input', { bubbles: true }));
  }
  function paragraphText(block) {
    return block?.type === 'Paragraph'
      ? block.value.inlines.filter(inline => !inline.note_reference).map(inline => inline.text).join('')
      : undefined;
  }
  async function currentParagraphIs(value) {
    return editor()?.firstElementChild?.textContent === value &&
      paragraphText((await documentState()).sections[0].blocks[0]) === value;
  }
  async function testFindAndReplace() {
    $('#ribbon-insert-tab').click();
    await until('Insert ribbon did not become active', () => $('#ribbon-insert-tab[aria-selected="true"]'));
    shortcut('f');
    await until('Find did not open and focus from the Insert ribbon', () => {
      const input = $('#find-panel input[type="search"]');
      return input?.offsetWidth && document.activeElement === input && $('#ribbon-insert-tab[aria-selected="true"]');
    });
    inputValue($('#find-panel input[type="search"]'), 'draft');
    inputValue($('#find-panel input[type="text"]'), 'ready');
    const replaceAll = () => Array.from($('#find-panel')?.querySelectorAll('button') ?? [])
      .find(button => button.textContent.trim() === 'All');
    await until('Replace All missing or disabled', () => replaceAll() && !replaceAll().disabled);
    replaceAll().click();
    await until('Replace All did not change both matches', () => currentParagraphIs(replacedText));
    $('#find-panel input[type="search"]').focus();
    pressKey('Escape');
    await until('Escape did not close Find and return focus', () => !$('#find-panel') && document.activeElement === editor());
    shortcut('z');
    await until('Undo did not restore both matches', () => idle() && currentParagraphIs(everydayText));
    shortcut('z', true);
    await until('Redo did not reapply both replacements', () => idle() && currentParagraphIs(replacedText));
  }
  async function testFootnote() {
    const noteDialog = () => $('.note-dialog[open]');
    const footnote = () => editor()?.querySelector('sup[data-note-kind="footnote"]');
    const open = async () => {
      caretAtEnd(editor().firstElementChild);
      $('[data-insert="footnote"]').click();
      await until('Footnote dialog did not focus the note body', () => noteDialog() && document.activeElement === $('#note-body'));
    };
    await open();
    inputValue($('#note-body'), 'Canceled note');
    noteDialog().querySelector('button[value="cancel"]').click();
    await until('Footnote cancellation did not restore the editor', () => idle() && document.activeElement === editor());
    if (!await currentParagraphIs(replacedText) || footnote() || Object.keys((await documentState()).notes ?? {}).length) {
      throw new Error('Cancel added a note or changed the generated paragraph');
    }
    await open();
    inputValue($('#note-body'), everydayNote);
    const insert = () => noteDialog()?.querySelector('button[value="insert"]');
    await until('Footnote insert did not enable with a note body', () => insert() && !insert().disabled);
    insert().click();
    await until('Footnote insertion did not reach the editor and Rust', async () => {
      const id = footnote()?.dataset.noteReferenceId;
      return idle() && footnote()?.textContent === '1' && (await documentState()).notes?.[id]?.body === everydayNote;
    });
    const noteId = footnote().dataset.noteReferenceId;
    $('#ribbon-review-tab').click();
    const notesButton = () => $('.comment-tools button[title="Notes"]');
    await until('Review Notes control missing', () => notesButton()?.offsetWidth && !notesButton().disabled);
    if (!$('.notes-panel')) notesButton().click();
    const edit = () => $('.notes-panel .note-edit');
    await until('Footnote edit control missing', () => edit()?.offsetWidth && !edit().disabled);
    edit().click();
    await until('Footnote edit did not focus the original text', () => noteDialog() &&
      document.activeElement === $('#note-body') && $('#note-body').value === everydayNote);
    const changedNote = 'Check both generated inventories before sending.';
    inputValue($('#note-body'), changedNote);
    await until('Footnote edit could not apply the new text', () => insert() && !insert().disabled);
    insert().click();
    const noteMatches = async (value) => idle() && footnote()?.dataset.noteReferenceId === noteId &&
      $('.notes-panel .note-body')?.textContent === value && (await documentState()).notes?.[noteId]?.body === value;
    await until('Footnote edit did not change the visible note and Rust', () => noteMatches(changedNote));
    shortcut('z');
    await until('Undo did not restore the original note', () => noteMatches(everydayNote));
    $('#ribbon-insert-tab').click();
    await until('Insert ribbon did not return after editing a note', () => $('#ribbon-insert-tab[aria-selected="true"]'));
  }
  async function testParagraphSplitAndJoin() {
    const splitAt = 'Checklist:'.length;
    const selection = document.getSelection();
    selection.collapse(editor().firstElementChild.firstChild, splitAt);
    document.dispatchEvent(new Event('selectionchange'));
    pressKey('Enter');
    await until('Enter did not split the paragraph in the editor and Rust', async () => {
      const expected = [replacedText.slice(0, splitAt), replacedText.slice(splitAt)];
      const paragraphs = editor().children;
      if (paragraphs.length !== 2 || !expected.every((text, i) => paragraphs[i].textContent === text)) return false;
      const blocks = (await documentState()).sections[0].blocks;
      return blocks.length === 2 && expected.every((text, i) => paragraphText(blocks[i]) === text);
    });
    selection.collapse(editor().lastElementChild.firstChild, 0);
    document.dispatchEvent(new Event('selectionchange'));
    pressKey('Backspace');
    await until('Backspace did not rejoin the two paragraphs', async () => {
      const blocks = (await documentState()).sections[0].blocks;
      return editor().children.length === 1 && editor().textContent === replacedText &&
        blocks.length === 1 && paragraphText(blocks[0]) === replacedText;
    });
  }
  async function everydayDraftMatches() {
    const draft = editor();
    const marker = draft?.querySelector(':scope > p sup[data-note-kind="footnote"]');
    const pageBreak = draft?.querySelector(':scope > [data-page-break]');
    const list = draft?.querySelector(':scope > ol');
    const table = draft?.querySelector('table');
    if (!draft?.isContentEditable || !marker || marker.textContent !== '1' || !pageBreak ||
        pageBreak.previousElementSibling !== draft.firstElementChild || pageBreak.nextElementSibling !== list ||
        draft.firstElementChild.textContent !== `${replacedText}1` || list?.children.length !== 2 ||
        !everydayItems.every((value, i) => list.children[i].textContent === value) ||
        table?.rows.length !== 2 || !Array.from(table.rows).every(row => row.cells.length === 2) ||
        !everydayCells.every((value, i) => table.rows[Math.floor(i / 2)].cells[i % 2].textContent === value)) {
      return false;
    }

    const model = await documentState();
    const [paragraph, hardBreak, numbered, grid] = model.sections[0].blocks;
    const reference = paragraph?.value?.inlines?.find(inline => inline.note_reference)?.note_reference;
    const note = model.notes?.[reference?.id];
    return paragraphText(paragraph) === replacedText && hardBreak?.type === 'PageBreak' &&
      reference?.id === marker.dataset.noteReferenceId &&
      reference.kind === 'footnote' && reference.label === '1' && note?.kind === 'footnote' &&
      note.body === everydayNote && Object.keys(model.notes).length === 1 &&
      numbered?.type === 'List' && model.lists?.[numbered.value.definition_id]?.ordered && numbered.value.items.length === 2 &&
      numbered.value.items.every((item, i) => item.level === 1 && item.blocks.length === 1 && paragraphText(item.blocks[0]) === everydayItems[i]) &&
      grid?.type === 'Table' && grid.value.rows.length === 2 && grid.value.rows.every((row, i) => row.cells.length === 2 &&
        row.cells.every((cell, j) => cell.blocks.length === 1 && paragraphText(cell.blocks[0]) === everydayCells[i * 2 + j]));
  }
  async function blankDraft() {
    const file = await state();
    return idle() && editor()?.isContentEditable && document.activeElement === editor() &&
      !editor().textContent && !file.has_current_path && !file.dirty;
  }
  async function testEverydayEditing() {
    shortcut('n');
    await until('everyday draft did not start blank', blankDraft);
    document.execCommand('insertText', false, everydayText);
    await until('everyday text did not reach Rust', () => currentParagraphIs(everydayText));
    await testFindAndReplace();
    await testParagraphSplitAndJoin();
    await testFootnote();

    caretAtEnd(editor().firstElementChild);
    $('[data-insert="page-break"]').click();
    await until('page break and its following paragraph did not reach the editor and Rust', async () => {
      const marker = editor()?.querySelector(':scope > [data-page-break]');
      const blocks = (await documentState()).sections[0].blocks;
      return marker?.nextElementSibling?.tagName === 'P' && !marker.nextElementSibling.textContent &&
        blocks[1]?.type === 'PageBreak' && paragraphText(blocks[2]) === '';
    });
    enterText(editor().lastElementChild, everydayItems[0]);
    await until('first item did not appear before applying the list', () => editor()?.lastElementChild.textContent === everydayItems[0]);
    shortcut('7', true, 'Digit7');
    await until('numbered list shortcut did not wrap the paragraph', () => editor()?.querySelector('ol > li')?.textContent === everydayItems[0]);
    caretAtEnd(editor().querySelector('ol > li:first-child p'));
    pressKey('Enter');
    await until('Enter did not create a second numbered item', () => editor()?.querySelectorAll('ol > li').length === 2);
    enterText(editor().querySelector('ol > li:nth-child(2) p'), everydayItems[1]);
    await until('second numbered item did not appear', () => editor()?.querySelector('ol > li:nth-child(2)')?.textContent === everydayItems[1]);

    const insertTable = () => $('.table-tools .table-insert-button[title="Insert table"]');
    await until('Insert table toolbar control missing', () => insertTable()?.offsetWidth && !insertTable().disabled);
    insertTable().click();
    const cells = () => editor().querySelectorAll('table td');
    await until('Insert table did not create four cells', () => cells().length === 4);
    for (const [i, value] of everydayCells.entries()) {
      enterText(cells()[i].querySelector('p'), value);
      await until(`table cell ${i + 1} did not retain typed text`, () => cells()[i]?.textContent === value);
    }
    await until('page break, list, table, or footnote did not reach Rust', everydayDraftMatches);

    shortcut('s', true);
    await until('everyday Save As did not persist', async () => {
      const file = await state();
      return idle() && file.has_current_path && !file.dirty;
    });
    shortcut('n');
    await until('everyday draft did not clear before re-open', blankDraft);
    shortcut('o');
    await until('reopened everyday draft did not restore its model and editor', async () => {
      const file = await state();
      return idle() && file.has_current_path && !file.dirty && await everydayDraftMatches();
    });
  }
  async function clickControl(selector, failure) {
    await until(failure, () => {
      const control = $(selector);
      // Programmatic clicks can reach an inert toolbar while the previous action is still settling.
      if (!control?.offsetWidth || control.disabled || control.closest('[inert]') ||
          ($('dialog[open]') && !control.closest('dialog[open]'))) return false;
      control.click();
      return true;
    });
  }
  const agendaHeading = () => $('.ProseMirror > h1');
  const reviewParagraph = () => Array.from(document.querySelectorAll('.ProseMirror > p')).find(node => node.textContent);
  async function contentsMatches(title, label, headingText) {
    const toc = $('.ProseMirror > nav[data-900word-block="table-of-contents"]');
    const link = toc?.querySelector('.toc-list > li > a');
    if (toc?.querySelector('.toc-title')?.textContent !== title || link?.textContent !== label ||
        toc.querySelectorAll('.toc-list > li').length !== 1 || agendaHeading()?.textContent !== headingText) {
      return false;
    }
    const blocks = (await documentState()).sections[0].blocks;
    const entry = blocks.find(block => block.type === 'TableOfContents')?.value;
    const heading = blocks.find(block => block.type === 'Heading')?.value;
    return entry?.title === title && entry.entries.length === 1 && entry.entries[0].level === 1 &&
      entry.entries[0].text === label && heading?.level === 1 && heading?.bookmark_id &&
      heading.inlines.map(inline => inline.text).join('') === headingText &&
      entry.entries[0].target_bookmark_id === heading.bookmark_id && link.getAttribute('href') === `#${heading.bookmark_id}`;
  }
  async function deletionMatches(pending) {
    const paragraph = reviewParagraph();
    const marker = paragraph?.querySelector('[data-tracked-change-kind="deletion"]');
    if (paragraph?.textContent !== (pending ? reviewBody + pendingDeletion : reviewBody) ||
        (pending ? marker?.textContent !== pendingDeletion : marker)) return false;
    const blocks = (await documentState()).sections[0].blocks;
    const body = blocks.find(block => paragraphText(block));
    if (body?.type !== 'Paragraph' || paragraphText(body) !== paragraph.textContent) return false;
    const changes = body.value.inlines.filter(inline => inline.tracked_change);
    return pending ? changes.length === 1 && changes[0].tracked_change.kind === 'deletion' &&
      changes[0].tracked_change.id === marker.dataset.trackedChangeId && changes[0].text === pendingDeletion : changes.length === 0;
  }
  async function testSessionHistory() {
    const historyOpen = '[data-history="open"]';
    const historyDialog = '.history-dialog[open]';
    const entries = () => document.querySelectorAll(`${historyDialog} .history-entry`);
    const restore = `${historyDialog} button[value="restore"]`;
    await clickControl('#ribbon-review-tab', 'Review ribbon missing');
    await clickControl(historyOpen, 'History control missing');
    await until('reopened document did not start with empty session history', () =>
      $(`${historyDialog} .history-empty`) && entries().length === 0 && $(restore)?.disabled);
    await clickControl(`${historyDialog} button[value="cancel"]`, 'History cancel unavailable');
    await until('History cancel did not dismiss the dialog', idle);

    const revisedHeading = `${contentsHeading} continued`;
    enterText(agendaHeading(), ' continued');
    await until('heading edit did not leave the explicit contents label intact', () =>
      contentsMatches(contentsTitle, contentsLabel, revisedHeading));
    await clickControl(historyOpen, 'History control missing after heading edit');
    await until('single heading edit did not add one history entry', () => entries().length === 1);
    entries()[0].click();
    await until('history entry did not become selected', () => entries()[0]?.getAttribute('aria-pressed') === 'true');
    await clickControl(restore, 'Restore history control unavailable');
    await until('history restore did not recover the earlier draft', async () => {
      const file = await state();
      return idle() && file.has_current_path && file.dirty &&
        await contentsMatches(contentsTitle, contentsLabel, contentsHeading) && await deletionMatches(true);
    });
    shortcut('z');
    await until('Undo did not reverse the history restore', () => idle() && contentsMatches(contentsTitle, contentsLabel, revisedHeading));
    return revisedHeading;
  }
  async function testContentsReviewAndHistory() {
    shortcut('n');
    await until('contents and review draft did not start blank', blankDraft);
    document.execCommand('insertText', false, contentsHeading);
    await until('generated heading text did not reach Rust', () => currentParagraphIs(contentsHeading));
    caretAtEnd(editor().firstElementChild);
    pressKey('Enter');
    await until('generated heading did not gain a separate body paragraph', () => editor()?.children.length === 2);
    enterText(editor().lastElementChild, reviewBody + pendingDeletion);
    await until('review body did not reach Rust', async () =>
      paragraphText((await documentState()).sections[0].blocks[1]) === reviewBody + pendingDeletion);
    const styleSelect = $('.style-tools select');
    caretAtEnd(editor().firstElementChild);
    styleSelect.dispatchEvent(new Event('pointerdown', { bubbles: true }));
    styleSelect.value = 'heading-1';
    styleSelect.dispatchEvent(new Event('change', { bubbles: true }));
    await until('Heading 1 style did not produce a heading', () => agendaHeading()?.textContent === contentsHeading);

    await clickControl('#ribbon-insert-tab', 'Insert ribbon missing');
    await clickControl('[data-contents="insert"]', 'Insert contents control missing');
    await until('inserted contents did not reflect the heading and link target', () =>
      idle() && contentsMatches('Contents', contentsHeading, contentsHeading));
    await clickControl('[data-contents="edit"]', 'Edit contents control missing');
    const dialog = '.contents-dialog[open]';
    const title = `${dialog} #contents-title`;
    const label = `${dialog} .contents-label`;
    const apply = `${dialog} button[value="apply"]`;
    await until('contents edit did not prefill the title and entry', () => $(title)?.value === 'Contents' && $(label)?.value === contentsHeading);
    inputValue($(title), contentsTitle);
    inputValue($(label), contentsLabel);
    await clickControl(apply, 'Apply contents edit unavailable');
    await until('contents changes did not reach the editor and Rust', () => idle() && contentsMatches(contentsTitle, contentsLabel, contentsHeading));

    await clickControl('#ribbon-review-tab', 'Review ribbon missing');
    await clickControl('.comment-tools .review-toggle input', 'Record changes control missing');
    await until('change recording did not turn on', async () => idle() && (await documentState()).track_changes?.recording);
    editor().focus();
    const selection = document.getSelection();
    const bodyText = reviewParagraph().firstChild;
    selection.setBaseAndExtent(bodyText, reviewBody.length, bodyText, reviewBody.length + pendingDeletion.length);
    document.dispatchEvent(new Event('selectionchange'));
    pressKey('Backspace');
    await until('recorded deletion did not reach the editor and Rust', () => deletionMatches(true));
    await clickControl('.comment-tools .review-toggle input', 'Could not stop recording before saving the review draft');
    await until('stopping recording changed the pending deletion', async () =>
      idle() && !(await documentState()).track_changes?.recording && await deletionMatches(true));

    shortcut('s', true);
    await until('contents and review Save As did not persist', async () => {
      const file = await state();
      return idle() && file.has_current_path && !file.dirty;
    });
    shortcut('n');
    await until('contents and review draft did not clear before reopen', blankDraft);
    shortcut('o');
    await until('reopened ODT did not restore contents and pending change', async () => {
      const file = await state();
      return idle() && file.has_current_path && !file.dirty && await deletionMatches(true) &&
        await contentsMatches(contentsTitle, contentsLabel, contentsHeading);
    });

    const revisedHeading = await testSessionHistory();
    await clickControl('#ribbon-insert-tab', 'Insert ribbon missing for refresh');
    await clickControl('[data-contents="refresh"]', 'Refresh contents control missing');
    await until('Refresh did not show the current heading and custom title', () =>
      $(title)?.value === contentsTitle && $(label)?.value === revisedHeading);
    await clickControl(apply, 'Apply refreshed contents unavailable');
    await until('contents refresh did not regenerate the entry', () => idle() && contentsMatches(contentsTitle, revisedHeading, revisedHeading));
    shortcut('z');
    await until('Undo did not restore the custom contents entry', () => idle() && contentsMatches(contentsTitle, contentsLabel, revisedHeading));

    await clickControl('#ribbon-review-tab', 'Review ribbon missing after refresh');
    if (!$('.review-panel')) await clickControl('.comment-tools button[title="Review changes"]', 'Review changes control missing');
    const changeRow = '.review-panel .changes-list .review-deletion';
    await until('reopened pending deletion was missing from Review', () => $(changeRow)?.querySelector('.change-text')?.textContent.includes(pendingDeletion.trim()));
    const changeId = () => reviewParagraph()?.querySelector('[data-tracked-change-kind="deletion"]')?.dataset.trackedChangeId;
    const pendingId = changeId();
    if (!pendingId) throw new Error('Review entry lost its tracked deletion marker');
    await clickControl(`${changeRow} .change-actions button:first-child`, 'Accept deletion control missing');
    await until('accepting the deletion did not remove the text and review entry', () => idle() && !$(changeRow) && deletionMatches(false));
    shortcut('z');
    await until('Undo did not restore the same pending deletion', () => idle() && document.activeElement === editor() && $(changeRow) && changeId() === pendingId && deletionMatches(true));
    // Grow the real list beyond one viewport. Checking the footer alone missed
    // an implicit grid row that let later entries scroll behind the buttons.
    for (let i = 1; i <= 10; i++) {
      enterText(agendaHeading(), 'x');
      await until('history setup edit ' + i + ' did not sync', () =>
        contentsMatches(contentsTitle, contentsLabel, revisedHeading + 'x'.repeat(i)));
    }
    await clickControl('[data-history="open"]', 'Revision history unavailable');
    const history = '.history-dialog[open]';
    const rows = () => document.querySelectorAll(history + ' .history-entry');
    await until('long history unavailable', () => rows().length >= 10 && document.activeElement === rows()[0]);
    for (let i = 1; i < rows().length; i++) pressKey('ArrowDown');
    await until('oldest revision hidden behind the action bar', () => {
      const oldest = rows()[rows().length - 1];
      const list = $(history + ' .history-list');
      const bounds = list.getBoundingClientRect();
      const last = oldest.getBoundingClientRect();
      return document.activeElement === oldest && oldest.getAttribute('aria-pressed') === 'true' &&
        list.scrollHeight > list.clientHeight && last.top >= bounds.top - 1 && last.bottom <= bounds.bottom + 1 &&
        bounds.bottom <= $(history + ' footer').getBoundingClientRect().top + 1;
    });
    await clickControl(history + ' button[value="cancel"]', 'Long history cancel unavailable');
    await until('History cancel did not dismiss the dialog', idle);
    return { contentsDraftRestored: true, sessionHistoryRestored: true, trackedChangeReviewed: true, oldestRevisionVisible: true };
  }
  async function transferBlocks(expectedBody) {
    const [heading, ...paragraphs] = editor()?.children ?? [];
    if (heading?.tagName !== 'H1' || heading.textContent !== transferHeading || paragraphs.length !== expectedBody.length ||
        !paragraphs.every((node, i) => node.tagName === 'P' && node.textContent === expectedBody[i])) return;
    const [headingBlock, ...body] = (await documentState()).sections[0].blocks;
    if (headingBlock?.type !== 'Heading' || headingBlock.value.level !== 1 ||
        headingBlock.value.inlines.map(inline => inline.text).join('') !== transferHeading ||
        headingBlock.value.inlines.some(inline => inline.tracked_change) || body.length !== expectedBody.length ||
        !body.every((block, i) => paragraphText(block) === expectedBody[i])) return;
    return body;
  }
  async function plainTransferMatches(expectedBody) {
    const body = await transferBlocks(expectedBody);
    return body && body.every(block => block.value.inlines.every(inline => !inline.tracked_change));
  }
  async function testPastePreview() {
    caretAtEnd(editor().lastElementChild);
    pressKey('Enter');
    const blankBody = [transferBody, ''];
    await until('could not make a blank paragraph for paste preview', () => plainTransferMatches(blankBody));
    await clickControl('.history-tools button:last-child', 'Paste preview control missing');
    const dialog = 'dialog.paste-dialog[open]';
    const text = `${dialog} textarea`;
    const apply = `${dialog} button.primary`;
    await until('paste preview did not focus the empty field and disable confirmation', () =>
      $(text)?.value === '' && document.activeElement === $(text) && $(apply)?.disabled);
    const first = 'Preview first';
    const last = 'Preview last';
    inputValue($(text), `${first}\n\n${last}`);
    await until('paste preview did not enable confirmation', () => $(apply) && !$(apply).disabled);
    $(text).dispatchEvent(new KeyboardEvent('keydown', {
      key: 'Enter', code: 'Enter', ctrlKey: true, bubbles: true, cancelable: true
    }));
    await until('paste preview lost the blank middle paragraph or editor focus', async () =>
      idle() && document.activeElement === editor() && await plainTransferMatches([transferBody, first, '', last]));
    shortcut('z');
    await until('Undo did not reverse the preview paste in one step', async () =>
      idle() && document.activeElement === editor() && await plainTransferMatches(blankBody));
    shortcut('z');
    await until('Undo did not remove the additional blank paragraph', () => idle() && plainTransferMatches([transferBody]));
  }
  function changeForText(block, text, kind) {
    return block.value.inlines.find(inline => inline.text === text && inline.tracked_change?.kind === kind)?.tracked_change.id;
  }
  async function pendingPasteChanges() {
    const body = await transferBlocks(['Status: OLDBoxed', 'Counted', 'Ready. Keep the checklist.']);
    if (!body) return;
    const insertion = changeForText(body[0], pastedLines[0], 'insertion');
    const deletion = changeForText(body[0], 'OLD', 'deletion');
    if (!insertion || !deletion || insertion === deletion || !body.every((block, i) =>
      changeForText(block, pastedLines[i], 'insertion') === insertion)) return;
    const ordinals = new Set();
    for (let i = 1; i < body.length; i++) {
      const after = body[i - 1].value.inlines.at(-1);
      const before = body[i].value.inlines[0];
      const left = after.tracked_change?.kind?.paragraph_break;
      const right = before.tracked_change?.kind?.paragraph_break;
      if (after.text !== '' || before.text !== '' || after.tracked_change?.id !== insertion ||
          before.tracked_change?.id !== insertion || left?.side !== 'after' || right?.side !== 'before' ||
          left.ordinal !== right.ordinal || ordinals.has(left.ordinal)) return;
      ordinals.add(left.ordinal);
    }
    return { insertion, deletion };
  }
  async function testTrackedDrop() {
    const body = editor().lastElementChild;
    body.scrollIntoView({ block: 'nearest' });
    const caret = document.createRange();
    caret.setStart(body.firstChild, transferBody.length);
    caret.collapse(true);
    const bounds = caret.getBoundingClientRect();
    const dropText = ' Dropped reminder.';
    const dataTransfer = new DataTransfer();
    dataTransfer.setData('text/plain', dropText);
    dataTransfer.effectAllowed = 'copy';
    const drop = new DragEvent('drop', {
      dataTransfer, clientX: bounds.right + 2, clientY: bounds.top + bounds.height / 2,
      bubbles: true, cancelable: true
    });
    body.dispatchEvent(drop);
    const recordedDrop = async () => {
      const current = await transferBlocks([transferBody + dropText]);
      return current && changeForText(current[0], dropText, 'insertion');
    };
    await until('text copy-drop did not record an insertion at the target caret', async () => {
      return await recordedDrop() && $('[data-tracked-change-kind="insertion"]')?.textContent === dropText;
    });
    const firstId = await recordedDrop();
    const source = body.querySelector('[data-tracked-change-kind="insertion"]');
    const sourceText = source.firstChild;
    document.getSelection().setBaseAndExtent(sourceText, 0, sourceText, dropText.length);
    document.dispatchEvent(new Event('selectionchange'));
    const origin = source.getClientRects()[0];
    const copyData = new DataTransfer();
    source.dispatchEvent(new DragEvent('dragstart', {
      dataTransfer: copyData, clientX: origin.left + origin.width / 2, clientY: origin.top + origin.height / 2,
      bubbles: true, cancelable: true
    }));
    const destinationOffset = 'Status:'.length;
    caret.setStart(body.firstChild, destinationOffset);
    caret.collapse(true);
    const destination = caret.getBoundingClientRect();
    body.dispatchEvent(new DragEvent('drop', {
      dataTransfer: copyData, clientX: destination.left, clientY: destination.top + destination.height / 2,
      altKey: true, ctrlKey: true, bubbles: true, cancelable: true
    }));
    const copiedBody = transferBody.slice(0, destinationOffset) + dropText + transferBody.slice(destinationOffset) + dropText;
    await until('copy-dropping a recorded run did not keep distinct insertion IDs', async () => {
      const current = await transferBlocks([copiedBody]);
      if (!current) return false;
      const ids = current[0].value.inlines.filter(inline => inline.text === dropText && inline.tracked_change?.kind === 'insertion')
        .map(inline => inline.tracked_change.id);
      return ids.length === 2 && ids[1] === firstId && ids[0] !== firstId;
    });
    shortcut('z');
    await until('Undo did not remove only the copied revision', async () => idle() && await recordedDrop() === firstId);
    shortcut('z');
    await until('Undo did not remove the tracked copy-drop', () => idle() && plainTransferMatches([transferBody]));
  }
  async function testTrackedTransfers() {
    shortcut('o');
    await waitForDraftDecision();
    $('.draft-dialog[open] button[value="discard"]').click();
    await until('generated transfer fixture did not open', async () => {
      const file = await state();
      return idle() && file.has_current_path && !file.dirty && await plainTransferMatches([transferBody]);
    });
    await testPastePreview();
    await clickControl('#ribbon-review-tab', 'Review ribbon missing for tracked transfers');
    const record = '.comment-tools .review-toggle input';
    await clickControl(record, 'Record changes control missing for tracked transfers');
    await until('recording did not turn on before transfers', async () => idle() && (await documentState()).track_changes?.recording);
    await testTrackedDrop();

    editor().focus();
    const original = editor().lastElementChild.firstChild;
    const from = transferBody.indexOf('OLD');
    document.getSelection().setBaseAndExtent(original, from, original, from + 'OLD'.length);
    document.dispatchEvent(new Event('selectionchange'));
    const clipboardData = new DataTransfer();
    clipboardData.setData('text/plain', pastedLines.join('\n'));
    editor().dispatchEvent(new ClipboardEvent('paste', { clipboardData, bubbles: true, cancelable: true }));
    await until('tracked paste did not record the replacement and both paragraph boundaries', pendingPasteChanges);
    await clickControl(record, 'Could not stop recording before saving the transfer draft');
    await until('stopping recording changed the pending paste', async () =>
      idle() && !(await documentState()).track_changes?.recording && await pendingPasteChanges());

    shortcut('s', true);
    await until('tracked paste Save As did not persist', async () => {
      const file = await state();
      return idle() && file.has_current_path && !file.dirty;
    });
    shortcut('n');
    await until('tracked paste draft did not clear before reopen', blankDraft);
    shortcut('o');
    await until('reopened ODT did not restore the pending paste and paragraph boundaries', async () => {
      const file = await state();
      return idle() && file.has_current_path && !file.dirty && await pendingPasteChanges();
    });

    await clickControl('#ribbon-review-tab', 'Review ribbon missing after reopening the tracked paste');
    if (!$('.review-panel')) await clickControl('.comment-tools button[title="Review changes"]', 'Review changes control missing');
    const changes = () => document.querySelectorAll('.review-panel .changes-list > li');
    await until('Review did not list one insertion and one deletion for the pasted replacement', () =>
      changes().length === 2 && $('.changes-list .review-insertion') && $('.changes-list .review-deletion'));
    const imported = await pendingPasteChanges();
    const pasteRestored = async () => {
      const restored = await pendingPasteChanges();
      return idle() && changes().length === 2 && restored?.insertion === imported.insertion && restored.deletion === imported.deletion;
    };
    await clickControl('.review-bulk-actions button:last-child', 'Reject all unavailable for the tracked paste');
    await until('rejecting the paste did not restore the original paragraph and clear Review', async () =>
      idle() && changes().length === 0 && await plainTransferMatches([transferBody]));
    shortcut('z');
    await until('Undo did not recover the pending paste after Reject all', pasteRestored);
    await clickControl('.review-bulk-actions button:first-child', 'Accept all unavailable for the tracked paste');
    await until('accepting the paste did not preserve the new paragraphs and clear Review', async () =>
      idle() && changes().length === 0 && await plainTransferMatches(['Status: Boxed', 'Counted', 'Ready. Keep the checklist.']));
    shortcut('z');
    await until('Undo did not recover the pending paste after Accept all', pasteRestored);
  }
  try {
    await until('initial mount', () => idle() && $('.primary-start-action') && editor());
    await checkMinimumWorkspace('start');
    $('.primary-start-action').click();
    await until('new blank editor did not receive focus', () => idle() && editor()?.isContentEditable &&
      editor().offsetWidth && document.activeElement === editor());
    if (minimumLayout && !$('#ribbon-home-tab[aria-selected="true"]')) throw new Error('blank Home ribbon inactive');
    await checkMinimumWorkspace('blankHome');
    if (window.measureIdle) {
      await emit('probe-idle-start');
      await new Promise(resolve => setTimeout(resolve, 2000));
      await emit('probe-idle-end');
    }
    const bold = () => $('button[aria-label="Bold"]');
    if (!editor().ariaLabel || bold().disabled || $('.style-tools select').disabled) throw new Error('toolbar state');
    let start = performance.now();
    document.execCommand('insertText', false, text);
    await until('typing', async () => (await state()).dirty);
    times.inputToDirtyMs = Math.round(performance.now() - start);
    document.getSelection().selectAllChildren(editor().firstElementChild);
    document.dispatchEvent(new Event('selectionchange'));
    shortcut('b');
    await until('bold mark', () => editor().querySelector('strong,b')?.textContent === text);
    if (window.probeNativeQuit) {
      await testNativeQuit(window.probeNativeQuit);
      return;
    }
    if (window.probeNativeDialogs) {
      await testNativeDialogs();
      return;
    }
    if (window.probeNativeSelection) {
      await testNativeSelection();
      return;
    }
    for (const action of ['probe-close', 'probe-quit']) {
      await emit(action);
      await choose('cancel');
    }
    for (const choice of ['cancel', 'save', 'save']) {
      shortcut('n');
      await choose(choice); // Cancel decision, cancel Save As, then reject a missing parent.
    }
    await insertPageRegions();
    shortcut('z');
    await until('page region edit was not one undo step', async () => {
      const region = (await invoke('get_document_state')).sections[0].page_regions;
      return idle() && !region && editor()?.querySelector('strong,b')?.textContent === text;
    });
    shortcut('z', true);
    await until('page region redo lost fields', async () => idle() && await hasEvenRegions() && await hasFormattedFooter());
    start = performance.now();
    shortcut('s', true);
    await until('Save As', async () => idle() && (await state()).has_current_path && !(await state()).dirty);
    times.saveMs = Math.round(performance.now() - start);
    shortcut('n');
    await until('previous document still open', () => idle() && !editor()?.textContent);
    start = performance.now();
    shortcut('o');
    await until('open saved draft', () => idle() && editor()?.querySelector('strong,b')?.textContent === text);
    times.reopenMs = Math.round(performance.now() - start);
    if (!await hasFormattedFooter() || document.querySelectorAll('.page-regions-grid textarea')[1].value !== 'Issued {{date_dmy}}') {
      throw new Error('formatted footer changed after ODT reopen');
    }
    if (!await hasEvenRegions() || !$('#different-even-pages')?.checked ||
        $('#even-header')?.value !== 'Even header' || $('#even-footer')?.value !== 'Even page {{page_number}}') {
      throw new Error('even page regions changed after ODT reopen');
    }
    start = performance.now();
    shortcut('e', true);
    await until('missing PDF substitution warning', () => $('.sharing-dialog[open]')?.textContent.includes('U+'));
    times.pdfMs = Math.round(performance.now() - start);
    $('.sharing-dialog button').click();
    await until('export dialog stuck', idle);
    shortcut('o');
    await until('read-only transition', async () => idle() && !editor().isContentEditable && bold().disabled &&
      (await documentState()).sections[0].blocks[0].value.inlines.some(inline => inline.field === 'page_number'));
    shortcut('o');
    await until('writable transition', () => idle() && editor().isContentEditable && !bold().disabled);
    shortcut('o');
    await until('pending deletion fixture', () => idle() && editor()?.textContent.includes('pending deletion'));
    for (const decision of ['cancel', 'continue']) {
      shortcut('e', true);
      await until('missing disclosure', () => $('.sharing-dialog[open] button[value="continue"]'));
      $('.sharing-dialog button[value="' + decision + '"]').click();
      await until('stale export warning or blocked dialog', idle);
    }
    let contentsReviewChecks;
    let trackedTransferChecks;
    if (window.probePrintPreview) {
      // Opt-in macOS diagnostic. Ask for the sheet and exit without submitting a job.
      shortcut('o');
      await until('print source', () => idle() && editor()?.textContent === text);
      shortcut('p');
      await until('native print request', () => idle() && $('.document-status')?.textContent === 'Print requested');
      await new Promise(resolve => setTimeout(resolve, 750));
    } else {
      await testEverydayEditing();
      contentsReviewChecks = await testContentsReviewAndHistory();
      await testTrackedTransfers();
      trackedTransferChecks = { pastePreviewApplied: true, trackedPasteReviewed: true, trackedDropRecorded: true };
    }
    await emit('probe-result', { ok: true, times, formattedFooterRestored: true, evenRegionsRestored: true, previewRequested: Boolean(window.probePrintPreview), everydayDraftRestored: !window.probePrintPreview, minimumLayout, ...contentsReviewChecks, ...trackedTransferChecks });
  } catch (error) {
    await emit('probe-result', { ok: false, error: String(error), status: $('.document-status')?.textContent, minimumLayout });
  }
})();
