import { describe, expect, it, vi } from 'vitest';
import { createDraftWorkflow, type DraftDecision } from './draftWorkflow';

function deferred<T>() {
  let resolve!: (value: T) => void;
  const pending = new Promise<T>((settled) => {
    resolve = settled;
  });
  return { pending, resolve };
}

function setup(decision: DraftDecision = 'cancel') {
  const options = {
    drainEdits: vi.fn(async () => {}),
    hasUnsavedChanges: vi.fn(() => true),
    decide: vi.fn(async () => decision),
    save: vi.fn(async () => true),
    setBusy: vi.fn()
  };
  const flow = createDraftWorkflow(options);
  const replace = vi.fn(async () => {});
  const act = () => flow.transition(async () => {
    if (!await flow.allowReplacement()) {
      return false;
    }
    await replace();
    return true;
  });
  return { options, flow, replace, act };
}

describe('draft workflow', () => {
  it('drains queued edits before deciding whether a prompt is needed', async () => {
    const { options, replace, act } = setup('discard');
    const edits = deferred<void>();
    options.drainEdits.mockReturnValueOnce(edits.pending);
    options.hasUnsavedChanges.mockReturnValueOnce(false);
    const attempt = act();
    await Promise.resolve();
    expect(options.drainEdits).toHaveBeenCalledOnce();
    expect(options.hasUnsavedChanges).not.toHaveBeenCalled();
    expect(replace).not.toHaveBeenCalled();
    edits.resolve();
    await expect(attempt).resolves.toBe(true);
    expect(options.decide).not.toHaveBeenCalled();
    expect(replace).toHaveBeenCalledOnce();
  });

  it.each(['cancel', 'discard'] as const)('handles %s without saving', async (decision) => {
    const { options, replace, act } = setup(decision);
    await expect(act()).resolves.toBe(decision === 'discard');
    expect(options.save).not.toHaveBeenCalled();
    expect(replace).toHaveBeenCalledTimes(decision === 'discard' ? 1 : 0);
  });

  it('leaves the draft in place when Save As is canceled', async () => {
    const { options, replace, act } = setup('save');
    options.save.mockResolvedValueOnce(false);
    await expect(act()).resolves.toBe(false);
    expect(replace).not.toHaveBeenCalled();
    expect(options.setBusy).toHaveBeenLastCalledWith(false);
  });

  it('leaves the draft in place on write failure and releases the gate for retry', async () => {
    const { options, replace, act } = setup('save');
    options.save.mockRejectedValueOnce(new Error('write failed'));
    await expect(act()).rejects.toThrow('write failed');
    expect(replace).not.toHaveBeenCalled();
    expect(options.setBusy).toHaveBeenLastCalledWith(false);
    await expect(act()).resolves.toBe(true);
    expect(replace).toHaveBeenCalledOnce();
  });

  it('waits for the write and ignores competing document actions while transitioning', async () => {
    const { options, flow, replace, act } = setup('save');
    const write = deferred<boolean>();
    options.save.mockReturnValueOnce(write.pending);
    const attempt = act();
    await expect(act()).resolves.toBe(false);
    const mutate = vi.fn(async () => {});
    await flow.mutate(mutate);
    expect(mutate).not.toHaveBeenCalled();
    expect(options.save).toHaveBeenCalledOnce();
    expect(replace).not.toHaveBeenCalled();
    write.resolve(true);
    await expect(attempt).resolves.toBe(true);
    expect(replace).toHaveBeenCalledOnce();
  });

  it('runs a replacement after a document action already in flight', async () => {
    const { options, flow, replace, act } = setup('discard');
    const mutation = deferred<void>();
    const pending = flow.mutate(() => mutation.pending);
    const attempt = act();
    expect(options.drainEdits).not.toHaveBeenCalled();
    mutation.resolve();
    await pending;
    await expect(attempt).resolves.toBe(true);
    expect(replace).toHaveBeenCalledOnce();
    expect(options.setBusy.mock.calls).toEqual([[true], [true], [false]]);
  });
});
