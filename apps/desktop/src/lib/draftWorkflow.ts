export type DraftDecision = 'save' | 'discard' | 'cancel';

interface DraftWorkflowOptions {
  drainEdits: () => Promise<void>;
  hasUnsavedChanges: () => boolean;
  decide: () => Promise<DraftDecision>;
  save: () => Promise<boolean>;
  setBusy: (busy: boolean) => void;
}

export function createDraftWorkflow(options: DraftWorkflowOptions) {
  let mutation: Promise<unknown> | undefined;
  let transitioning = false;

  async function mutate<T>(action: () => Promise<T>): Promise<T | undefined> {
    if (transitioning || mutation) {
      return;
    }
    const pending = Promise.resolve().then(action);
    mutation = pending;
    options.setBusy(true);
    try {
      return await pending;
    } finally {
      mutation = undefined;
      if (!transitioning) {
        options.setBusy(false);
      }
    }
  }

  async function transition(action: () => Promise<boolean>): Promise<boolean> {
    if (transitioning) {
      return false;
    }
    transitioning = true;
    options.setBusy(true);
    try {
      // The mutation's own caller reports any failure before we check the draft.
      await mutation?.catch(() => undefined);
      return await action();
    } finally {
      transitioning = false;
      options.setBusy(false);
    }
  }

  async function allowReplacement(): Promise<boolean> {
    await options.drainEdits();
    if (!options.hasUnsavedChanges()) {
      return true;
    }
    const decision = await options.decide();
    if (decision === 'save') {
      return options.save();
    }
    return decision === 'discard';
  }

  return { mutate, transition, allowReplacement };
}
