export async function printIsolatedHtml(host: HTMLElement, html: string, title: string): Promise<void> {
  const previous = host.firstElementChild;
  const frame = host.ownerDocument.createElement('iframe');
  frame.className = 'print-frame';
  frame.title = title;
  frame.tabIndex = -1;
  frame.setAttribute('sandbox', 'allow-same-origin allow-modals');

  try {
    const target = await loadPrintDocument(host, frame, html);
    target.addEventListener('afterprint', () => frame.remove(), { once: true });
    target.print();
    // Keep this document alive for nonblocking sheets. A new accepted request also
    // retires the previous frame on hosts that do not send afterprint on cancellation.
    previous?.remove();
  } catch {
    frame.remove();
    throw new Error('print unavailable');
  }
}

function loadPrintDocument(host: HTMLElement, frame: HTMLIFrameElement, html: string): Promise<Window> {
  return new Promise((resolve, reject) => {
    const timeout = setTimeout(fail, 15000);
    function cleanup() {
      clearTimeout(timeout);
      frame.removeEventListener('load', loaded);
      frame.removeEventListener('error', fail);
    }
    function fail() {
      cleanup();
      reject(new Error('print unavailable'));
    }
    function loaded() {
      const doc = frame.contentDocument;
      if (doc?.URL === 'about:blank') return;
      if (doc?.URL !== 'about:srcdoc') return fail();
      if (doc.readyState !== 'complete') return;
      // The load event accounts for embedded resources. Layout can still be waiting on fonts.
      void doc.fonts.ready.then(() => {
        const target = frame.contentWindow;
        if (!target || !frame.isConnected || doc !== frame.contentDocument) return fail();
        cleanup();
        resolve(target);
      }, fail);
    }
    frame.addEventListener('load', loaded);
    frame.addEventListener('error', fail);
    try {
      frame.srcdoc = html;
      host.append(frame);
    } catch {
      fail();
    }
  });
}

export interface PdfSubstitution {
  codepoint: number;
  count: number;
}

export function substitutionSummary(warnings: PdfSubstitution[]) {
  // Code points are safe to display even for invisible or bidirectional text.
  return {
    count: warnings.reduce((total, warning) => total + warning.count, 0),
    examples: warnings.slice(0, 3).map(({ codepoint }) =>
      'U+' + codepoint.toString(16).toUpperCase().padStart(4, '0')
    ).join(', ')
  };
}
