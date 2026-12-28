// Embedded only in the native chooser example.
(async () => {
  const invoke = window.__TAURI_INTERNALS__.invoke;
  const emit = (event, payload) => invoke('plugin:event|emit', { event, payload });
  const $ = selector => document.querySelector(selector);
  const editor = () => $('.ProseMirror');
  const idle = () => $('main:not([inert])') && !$('dialog[open]');
  const file = () => invoke('get_document_file_state');
  const model = () => invoke('get_document_state');
  const text = window.chooserDraftText;
  const boldText = () => editor()?.querySelector('strong,b')?.textContent;
  async function until(description, check) {
    const deadline = performance.now() + 18000;
    while (!await check()) {
      if (performance.now() > deadline) throw new Error(description);
      await new Promise(resolve => setTimeout(resolve, 30));
    }
  }
  function shortcut(key, shiftKey = false) {
    window.dispatchEvent(new KeyboardEvent('keydown', {
      key, shiftKey, ctrlKey: true, bubbles: true, cancelable: true
    }));
  }
  async function choose(phase, key, shiftKey = false) {
    await emit('chooser-phase', phase);
    shortcut(key, shiftKey);
    await until(`${phase} did not return to the editor`, () => window.completedChooser === phase && idle());
  }
  try {
    await until('initial mount', () => idle() && $('.primary-start-action') && editor());
    $('.primary-start-action').click();
    await until('blank editable draft', () => idle() && editor()?.isContentEditable && editor().offsetWidth);
    editor().focus();
    document.execCommand('insertText', false, text);
    await until('typing', async () => (await file()).dirty);
    document.getSelection().selectAllChildren(editor().firstElementChild);
    document.dispatchEvent(new Event('selectionchange'));
    shortcut('b');
    await until('bold mark', async () => idle() && boldText() === text &&
      (await model()).sections[0].blocks[0].value.inlines[0]?.marks.includes('Bold'));
    const original = JSON.stringify(await model());

    for (const [phase, key, shift] of [['cancel-save', 's', true], ['cancel-open', 'o', false]]) {
      await choose(phase, key, shift);
      const state = await file();
      if (!state.dirty || state.has_current_path || boldText() !== text || JSON.stringify(await model()) !== original) {
        throw new Error(`${phase} altered the dirty pathless draft`);
      }
    }
    // The editor can repaint before refreshFileState releases the shortcut guard.
    shortcut('z');
    await until('Undo after cancel', () => idle() && editor()?.textContent === text && !boldText());
    shortcut('z', true);
    await until('Redo after cancel', () => idle() && boldText() === text);

    await choose('accept-save', 's', true);
    const saved = await file();
    if (saved.dirty || !saved.has_current_path || boldText() !== text) {
      throw new Error('GTK Save As did not persist the draft');
    }
    shortcut('n');
    await until('fresh blank document', async () => idle() && !editor()?.textContent && !(await file()).has_current_path);
    await choose('accept-open', 'o');
    const reopened = await file();
    if (reopened.dirty || !reopened.has_current_path || boldText() !== text || !editor().isContentEditable) {
      throw new Error('GTK Open did not restore the formatted, writable document');
    }
    await emit('chooser-result', { ok: true, saved: true, reopened: true, cancellations: 2, draftUnchanged: true, undoRedoPreserved: true });
  } catch (error) {
    await emit('chooser-result', { ok: false, error: String(error), status: $('.document-status')?.textContent });
  }
})();
