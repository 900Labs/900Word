<script lang="ts">
  import { tick } from 'svelte';
  import { isCompositionKeydown, isDialogTab } from './keyboardShortcuts';
  import { localeDirection, translate } from './i18n';
  import type { NoteKind } from './documentProjection';

  let { locale, limit, large, contrast }: {
    locale: string;
    limit: number;
    large: boolean;
    contrast: boolean;
  } = $props();

  let dialog: HTMLDialogElement;
  let input: HTMLTextAreaElement;
  let kind = $state<NoteKind>('footnote');
  let body = $state('');
  let editing = $state(false);
  let length = $derived(Array.from(body.trim()).length);
  let tooLong = $derived(length > limit);
  let complete: ((value?: string) => void) | undefined;

  export async function request(nextKind: NoteKind, current: string | undefined = undefined): Promise<string | undefined> {
    kind = nextKind;
    editing = current !== undefined;
    body = current ?? '';
    await tick();
    dialog.returnValue = 'cancel';
    dialog.showModal();
    input.focus();
    input.setSelectionRange(body.length, body.length);
    return new Promise((resolve) => { complete = resolve; });
  }

  function finish() {
    complete?.(dialog.returnValue === 'insert' && length && !tooLong ? body.trim() : undefined);
    complete = undefined;
  }

  function navigate(event: KeyboardEvent) {
    if (isCompositionKeydown(event)) return;
    if (event.key === 'Enter' && (event.metaKey || event.ctrlKey)) {
      event.preventDefault();
      if (length && !tooLong) dialog.close('insert');
    } else if (isDialogTab(event)) {
      const fields = Array.from(dialog.querySelectorAll<HTMLElement>('textarea,button:enabled'));
      const index = fields.indexOf(document.activeElement as HTMLElement);
      event.preventDefault();
      fields[(index + (event.shiftKey ? -1 : 1) + fields.length) % fields.length]?.focus();
    }
  }
</script>

<dialog bind:this={dialog} class="note-dialog" class:large class:contrast lang={locale}
  dir={localeDirection(locale)} aria-labelledby="note-heading" onclose={finish} onkeydown={navigate}>
  <form method="dialog">
    <h2 id="note-heading">{translate(locale, kind === 'footnote' ? 'insertFootnote' : 'insertEndnote')}</h2>
    <label for="note-body">{translate(locale, kind === 'footnote' ? 'footnotePrompt' : 'endnotePrompt')}</label>
    <textarea id="note-body" bind:this={input} bind:value={body} rows="4" dir="auto"
      aria-invalid={tooLong} aria-describedby="note-count"></textarea>
    <div id="note-count" class:invalid={tooLong}>
      {#if tooLong}
        <span role="alert">{translate(locale, 'noteBodyTooLong', { max: limit })}</span>
      {/if}
      <bdi>{length} / {limit}</bdi>
    </div>
    <div class="actions">
      <button value="cancel">{translate(locale, 'draftDecisionCancel')}</button>
      <button value="insert" disabled={!length || tooLong}>{translate(locale, editing ? 'apply' : 'insert')}</button>
    </div>
  </form>
</dialog>

<style>
  dialog {
    width: min(28rem, calc(100vw - 2rem));
    padding: 1.4rem;
    color: #203233;
    border: 1px solid #b2c4c0;
    border-radius: 12px;
    box-shadow: 0 16px 70px #11282338;
  }
  dialog::backdrop { background: #10232370; }
  form { display: grid; gap: 0.5rem; }
  h2 { margin: 0 0 0.5rem; font-size: 1.24rem; }
  label { font-size: 0.9rem; font-weight: 600; }
  textarea {
    resize: vertical;
    min-height: 4rem;
    max-height: 42vh;
    padding: 0.65rem;
    font: inherit;
    line-height: 1.45;
    border: 1px solid #90a6a0;
    border-radius: 6px;
  }
  textarea:focus { outline: 2px solid #147467; outline-offset: 1px; }
  .actions { display: flex; gap: 0.5rem; justify-content: flex-end; margin-top: 0.5rem; }
  button[value="insert"]:enabled { background: #0c6559; border-color: #0c6559; color: white; }
  #note-count { display: flex; gap: 0.6rem; font-size: 0.8rem; color: #566a66; }
  bdi { margin-inline-start: auto; white-space: nowrap; }
  #note-count.invalid { color: #962e2e; }
  .large button { min-height: 44px; }
  .contrast, .contrast textarea, .contrast button { border-color: black; }
</style>
