// Compiled into this example only. The test stops after two cancellations.
(async () => {
  const invoke = window.__TAURI_INTERNALS__.invoke;
  const done = payload => invoke('plugin:event|emit', { event: 'print-result', payload });
  const $ = selector => document.querySelector(selector);
  const idle = () => $('main:not([inert])') && !$('dialog[open]');
  const pause = () => new Promise(resolve => setTimeout(resolve, 40));
  async function until(description, check) {
    const start = Date.now();
    while (!await check()) {
      if (Date.now() - start > 30000) throw new Error(description);
      await pause();
    }
  }
  const pages = [];
  const printing = [];
  const dismissed = [];
  let editorPrinted = false;
  if (window.windowsCheck) {
    window.addEventListener('beforeprint', () => { editorPrinted = true; });
  }
  if (!window.macSheetCheck) {
    document.addEventListener('load', event => {
      const frame = event.target;
      if (frame instanceof HTMLIFrameElement && frame.matches('.print-frame') &&
          frame.contentDocument?.URL === 'about:srcdoc') {
        const doc = frame.contentDocument;
        pages.push(doc.body.innerText.trim());
        if (window.windowsCheck) {
          // A loaded iframe can exist even when the browser blocks print().
          // Observe the exact document chosen for printing, before it is removed.
          const target = frame.contentWindow;
          target.addEventListener('beforeprint', event => {
            if (event.isTrusted) printing.push(doc.body.innerText.trim());
          });
          target.addEventListener('afterprint', event => {
            if (event.isTrusted) dismissed.push(doc);
          });
        }
      }
    }, true);
  }
  try {
    await until('start', () => idle() && $('.primary-start-action') && $('.ProseMirror'));
    $('.primary-start-action').click();
    await until('blank', () => idle() && $('.ProseMirror')?.offsetWidth);
    for (const [index, word] of ['one', 'two'].entries()) {
      const expected = 'Generated sheet ' + word;
      const editor = $('.ProseMirror');
      editor.focus();
      document.getSelection().selectAllChildren(editor.firstElementChild);
      document.execCommand('insertText', false, expected);
      await until('editor', () => idle() && editor.textContent === expected);
      if (!window.macSheetCheck) {
        await invoke('plugin:event|emit', { event: 'print-round', payload: index + 1 });
      }
      if (index === 0) {
        $('.file-menu .menu-button').click();
        await until('File menu', () => $('.glyph-print'));
        $('.glyph-print').closest('button').click();
      } else if (window.windowsCheck !== 'manual') {
        window.dispatchEvent(new KeyboardEvent('keydown', {
          key: 'p', metaKey: !!window.macSheetCheck, ctrlKey: !window.macSheetCheck, bubbles: true, cancelable: true
        }));
      }
      await until('dismissal', () => window.cancelledSheet === index + 1 && idle());
      if (window.windowsCheck) {
        if (editorPrinted) throw new Error('WebView2 printed the editor window');
        await until('missing WebView2 afterprint event', () => dismissed.length >= index + 1);
        if (printing.length !== index + 1 || printing[index] !== expected ||
            dismissed.length !== index + 1 || (index && dismissed[0] === dismissed[1])) {
          throw new Error('WebView2 did not print the expected fresh document exactly once');
        }
      }
      if ($('.document-status')?.textContent !== 'Print requested') throw new Error('Print failed');
      if (!window.macSheetCheck && (pages.length !== index + 1 || pages[index] !== expected)) {
        throw new Error('Print frame did not contain the current draft');
      }
      if (editor.textContent !== expected || !(await invoke('get_document_file_state')).dirty) {
        throw new Error('Cancel changed the draft');
      }
    }
    await done({ ok: true, cancelled: 2, draftPreserved: true, pageTextVerified: true,
      ...(window.windowsCheck && { mode: window.windowsCheck, beforePrint: printing, afterPrint: dismissed.length }) });
  } catch (error) {
    await done({ ok: false, error: String(error), status: $('.document-status')?.textContent });
  }
})();
