// This script is embedded only in the native test example, never the application.
(async () => {
  const invoke = window.__TAURI_INTERNALS__.invoke;
  const emit = (event, payload = null) => invoke('plugin:event|emit', { event, payload });
  const $ = (selector) => document.querySelector(selector);
  const editor = () => $('.ProseMirror');
  const idle = () => $('main:not([inert])') && !$('dialog[open]');
  const state = () => invoke('get_document_file_state');
  const text = 'Sample 李明';
  const times = {};
  async function until(description, check, timeoutMs = 4500) {
    const start = performance.now();
    while (!await check()) {
      if (performance.now() - start > timeoutMs) throw new Error(description);
      await new Promise(resolve => setTimeout(resolve, 16));
    }
  }
  function shortcut(key, shiftKey = false) {
    window.dispatchEvent(new KeyboardEvent('keydown', {
      key, shiftKey, ctrlKey: true, bubbles: true, cancelable: true
    }));
  }
  async function waitForDraftDecision() {
    await until('missing draft decision', () => $('.draft-dialog[open]'));
    await until('unsafe default focus', () => document.activeElement.matches('button[value="cancel"]'));
  }
  async function choose(value) {
    await waitForDraftDecision();
    $('.draft-dialog button[value="' + value + '"]').click();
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
    $('.draft-dialog button[value="' + decision + '"]').click();
    await until(`AppKit ${decision} and Quit did not exit`, () => false);
  }
  async function testNativeDialogs() {
    const readDocument = () => invoke('get_document_state');
    await until('bold draft did not reach Tauri', async () => {
      const document = await readDocument();
      return document.sections[0].blocks[0].value.inlines[0]?.marks.includes('Bold');
    });
    const original = JSON.stringify(await readDocument());
    const canceled = [];
    for (const [key, shift, panel] of [['o', false, 'NSOpenPanel'], ['s', true, 'NSSavePanel']]) {
      shortcut(key, shift);
      await until(`${panel} cancellation did not return to the editor`, () => {
        return window.probeCanceledPicker === panel && idle();
      });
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
    await until('even page fields did not reach Rust', hasEvenRegions);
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
    $('.draft-dialog button[value="discard"]').click();
    await until('native Open did not restore the expected saved draft', async () => {
      const file = await state();
      return idle() && file.has_current_path && !file.dirty && editor()?.querySelector('strong,b')?.textContent === text;
    });
    if (editor().textContent !== text || JSON.stringify(await readBlocks()) !== saved) {
      throw new Error('reopened document blocks differ from the saved model');
    }
    await emit('probe-result', { ok: true, selectedNativePickers: ['save', 'open'], draftDecision: 'discard', savedBlocksRestored: true });
  }
  try {
    await until('initial mount', () => idle() && $('.primary-start-action') && editor());
    $('.primary-start-action').click();
    await until('blank editor', () => idle() && editor()?.isContentEditable && editor().offsetWidth);
    if (window.measureIdle) {
      await emit('probe-idle-start');
      await new Promise(resolve => setTimeout(resolve, 2000));
      await emit('probe-idle-end');
    }
    const bold = () => $('button[aria-label="Bold"]');
    if (!editor().ariaLabel || bold().disabled || $('.style-tools select').disabled) throw new Error('toolbar state');
    editor().focus();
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
      return !region && editor()?.querySelector('strong,b')?.textContent === text;
    });
    shortcut('z', true);
    await until('page region redo lost fields', async () => await hasEvenRegions() && await hasFormattedFooter());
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
    await until('read-only transition', () => idle() && !editor().isContentEditable && bold().disabled);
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
    if (window.probePrintPreview) {
      // Opt-in macOS diagnostic. Ask for the sheet and exit without submitting a job.
      shortcut('o');
      await until('print source', () => idle() && editor()?.textContent === text);
      shortcut('p');
      await until('native print request', () => idle() && $('.document-status')?.textContent === 'Print requested');
      await new Promise(resolve => setTimeout(resolve, 750));
    }
    await emit('probe-result', { ok: true, times, formattedFooterRestored: true, evenRegionsRestored: true, previewRequested: Boolean(window.probePrintPreview) });
  } catch (error) {
    await emit('probe-result', { ok: false, error: String(error), status: $('.document-status')?.textContent });
  }
})();
