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
  async function until(description, check) {
    const start = performance.now();
    while (!await check()) {
      if (performance.now() - start > 4500) throw new Error(description);
      await new Promise(resolve => setTimeout(resolve, 16));
    }
  }
  function shortcut(key, shiftKey = false) {
    window.dispatchEvent(new KeyboardEvent('keydown', {
      key, shiftKey, ctrlKey: true, bubbles: true, cancelable: true
    }));
  }
  async function choose(value) {
    await until('missing draft decision', () => $('.draft-dialog[open]'));
    await until('unsafe default focus', () => document.activeElement.matches('button[value="cancel"]'));
    $('.draft-dialog button[value="' + value + '"]').click();
    await until('draft transition stuck', idle);
    if (editor().textContent !== text || !(await state()).dirty) throw new Error('draft lost');
  }
  try {
    await until('initial mount', () => idle() && $('.primary-start-action') && editor());
    $('.primary-start-action').click();
    await until('blank editor', () => idle() && editor()?.isContentEditable && editor().offsetWidth);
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
    for (const action of ['probe-close', 'probe-quit']) {
      await emit(action);
      await choose('cancel');
    }
    for (const choice of ['cancel', 'save', 'save']) {
      shortcut('n');
      await choose(choice); // Cancel decision, cancel Save As, then reject a missing parent.
    }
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
    await emit('probe-result', { ok: true, times, previewRequested: Boolean(window.probePrintPreview) });
  } catch (error) {
    await emit('probe-result', { ok: false, error: String(error), status: $('.document-status')?.textContent });
  }
})();
