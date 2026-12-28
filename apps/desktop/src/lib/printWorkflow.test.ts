import { describe, expect, it, vi } from 'vitest';
import { printIsolatedHtml, substitutionSummary } from './printWorkflow';

function testPrintHost() {
  const frames: ReturnType<typeof newFrame>[] = [];
  function newFrame() {
    const frame = Object.assign(new EventTarget(), {
      srcdoc: '',
      isConnected: false,
      setAttribute: vi.fn(),
      contentWindow: Object.assign(new EventTarget(), { print: vi.fn() }),
      contentDocument: { URL: 'about:blank', readyState: 'loading', fonts: { ready: Promise.resolve() } },
      remove() {
        if (frame.isConnected) frames.splice(frames.indexOf(frame), 1);
        frame.isConnected = false;
      }
    });
    return frame;
  }
  const host = {
    ownerDocument: { createElement: newFrame },
    get firstElementChild() { return frames[0]; },
    append(frame: ReturnType<typeof newFrame>) {
      expect(frame.setAttribute).toHaveBeenCalledWith('sandbox', 'allow-same-origin allow-modals');
      frame.isConnected = true;
      frames.push(frame);
    }
  };
  return {
    frames,
    print: (html = '<p>Draft</p>') => printIsolatedHtml(host as unknown as HTMLElement, html, 'Print')
  };
}

function finishLoad(frame: ReturnType<typeof testPrintHost>['frames'][number]) {
  frame.contentDocument.URL = 'about:srcdoc';
  frame.contentDocument.readyState = 'complete';
  frame.dispatchEvent(new Event('load'));
}

describe('print and export', () => {
  it('ignores the initial blank load and waits for the current document and its fonts', async () => {
    const { frames, print } = testPrintHost();
    const first = print();
    const [frame] = frames;
    frame.dispatchEvent(new Event('load'));
    let finish!: () => void;
    frame.contentDocument.fonts.ready = new Promise<void>((resolve) => { finish = resolve; });
    frame.contentDocument.URL = 'about:srcdoc';
    frame.dispatchEvent(new Event('load'));
    await Promise.resolve();
    expect(frame.contentWindow.print).not.toHaveBeenCalled();
    finishLoad(frame);
    await Promise.resolve();
    expect(frame.contentWindow.print).not.toHaveBeenCalled();
    finish();
    await first;
    expect(frame.contentWindow.print).toHaveBeenCalledOnce();
    expect(frames).toEqual([frame]);
  });

  it('prints only fresh frames and releases each frame when the print UI closes', async () => {
    const { frames, print } = testPrintHost();
    const first = print();
    const [oldFrame] = frames;
    finishLoad(oldFrame);
    await first;

    const repeated = print('<p>Updated draft</p>');
    const newFrame = frames[1];
    expect(newFrame.srcdoc).toBe('<p>Updated draft</p>');
    oldFrame.dispatchEvent(new Event('load'));
    oldFrame.contentWindow.dispatchEvent(new Event('afterprint'));
    expect(frames).toEqual([newFrame]);
    expect(newFrame.contentWindow.print).not.toHaveBeenCalled();
    finishLoad(newFrame);
    await repeated;
    expect(oldFrame.contentWindow.print).toHaveBeenCalledOnce();
    expect(newFrame.contentWindow.print).toHaveBeenCalledOnce();
    newFrame.contentWindow.dispatchEvent(new Event('afterprint'));
    expect(frames).toEqual([]);
  });

  it('bounds retained frames when an earlier request sends no afterprint event', async () => {
    const { frames, print } = testPrintHost();
    const first = print();
    const [oldFrame] = frames;
    finishLoad(oldFrame);
    await first;
    const repeat = print();
    const newFrame = frames[1];
    expect(frames).toContain(oldFrame);
    finishLoad(newFrame);
    await repeat;
    expect(frames).toEqual([newFrame]);
  });

  it('refuses to print a different document after waiting for fonts', async () => {
    const { frames, print } = testPrintHost();
    const request = print();
    const [frame] = frames;
    let finish!: () => void;
    frame.contentDocument.fonts.ready = new Promise<void>((resolve) => { finish = resolve; });
    finishLoad(frame);
    frame.contentDocument = { ...frame.contentDocument };
    finish();
    await expect(request).rejects.toThrow('print unavailable');
    expect(frame.contentWindow.print).not.toHaveBeenCalled();
    expect(frames).toEqual([]);
  });

  it('rejects load failures, print exceptions and timeouts and never prints afterward', async () => {
    const { frames, print } = testPrintHost();
    const failedLoad = print();
    const [failedFrame] = frames;
    failedFrame.dispatchEvent(new Event('error'));
    await expect(failedLoad).rejects.toThrow('print unavailable');
    finishLoad(failedFrame);
    expect(failedFrame.contentWindow.print).not.toHaveBeenCalled();

    const failedPrint = print();
    const [blockedFrame] = frames;
    blockedFrame.contentWindow.print.mockImplementation(() => { throw new Error('test failure'); });
    finishLoad(blockedFrame);
    await expect(failedPrint).rejects.toThrow('print unavailable');
    expect(frames).toEqual([]);

    vi.useFakeTimers();
    try {
      const timeout = expect(print()).rejects.toThrow('print unavailable');
      const [loadingFrame] = frames;
      await vi.advanceTimersByTimeAsync(15000);
      await timeout;
      finishLoad(loadingFrame);
      await Promise.resolve();
      expect(loadingFrame.contentWindow.print).not.toHaveBeenCalled();
      expect(frames).toEqual([]);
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
