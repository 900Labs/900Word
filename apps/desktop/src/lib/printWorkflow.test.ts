import { describe, expect, it, vi } from 'vitest';
import { printIsolatedHtml, substitutionSummary } from './printWorkflow';

function testFrame() {
  const frame = Object.assign(new EventTarget(), {
    srcdoc: '',
    contentWindow: { print: vi.fn() },
    contentDocument: { URL: 'about:blank', fonts: { ready: Promise.resolve() } }
  });
  return { frame, print: () => printIsolatedHtml(frame as unknown as HTMLIFrameElement, '<p>Draft</p>') };
}

describe('print and export', () => {
  it('ignores the initial load and waits for document and font readiness on each request', async () => {
    const { frame, print } = testFrame();
    let finish!: () => void;
    frame.contentDocument.fonts.ready = new Promise<void>((resolve) => { finish = resolve; });
    const first = print();
    frame.dispatchEvent(new Event('load'));
    frame.contentDocument.URL = 'about:srcdoc';
    frame.dispatchEvent(new Event('load'));
    await Promise.resolve();
    expect(frame.contentWindow.print).not.toHaveBeenCalled();
    finish();
    await first;
    const second = print();
    frame.dispatchEvent(new Event('load'));
    await second;
    expect(frame.contentWindow.print).toHaveBeenCalledTimes(2);
  });

  it('never prints stale content after an error or timeout', async () => {
    const { frame, print } = testFrame();
    const first = print();
    frame.dispatchEvent(new Event('error'));
    await expect(first).rejects.toThrow('print unavailable');
    vi.useFakeTimers();
    try {
      const timeout = expect(print()).rejects.toThrow('print unavailable');
      await vi.advanceTimersByTimeAsync(15000);
      await timeout;
      frame.contentDocument.URL = 'about:srcdoc';
      frame.dispatchEvent(new Event('load'));
      await Promise.resolve();
      expect(frame.contentWindow.print).not.toHaveBeenCalled();
    } finally {
      vi.useRealTimers();
    }
  });

  it('counts substitutions locally and bounds the displayed code points', () => {
    const warnings = [0x142, 0x660e, 0x1f403, 0x2066].map((codepoint) => ({ codepoint, count: 2 }));
    expect(substitutionSummary(warnings)).toEqual({ count: 8, examples: 'U+0142, U+660E, U+1F403' });
    expect(substitutionSummary([])).toEqual({ count: 0, examples: '' });
  });
});
