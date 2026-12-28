/** Wait for the new srcdoc, including its embedded images and fonts. Keep the
 * frame alive after print() returns because some hosts open a nonblocking sheet. */
export async function printIsolatedHtml(frame: HTMLIFrameElement, html: string): Promise<void> {
  const target = await new Promise<Window>((resolve, reject) => {
    const timeout = setTimeout(fail, 15000);
    function cleanup() {
      clearTimeout(timeout);
      frame.removeEventListener('load', ready);
      frame.removeEventListener('error', fail);
    }
    function fail() {
      cleanup();
      reject(new Error('print unavailable'));
    }
    function ready() {
      const current = frame.contentWindow;
      const doc = frame.contentDocument;
      if (!current || !doc) return fail();
      if (doc.URL === 'about:blank') return;
      doc.fonts.ready.then(() => {
        if (doc !== frame.contentDocument) return fail();
        cleanup();
        resolve(current);
      }, fail);
    }
    frame.addEventListener('load', ready);
    frame.addEventListener('error', fail);
    frame.srcdoc = html;
  });
  await target.print();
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
