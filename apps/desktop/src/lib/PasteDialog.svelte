<script lang="ts">
  import { tick } from 'svelte';
  import { localeDirection, translate } from './i18n';
  import { navigateDialog } from './dialogKeys';
  import { isCompositionKeydown } from './keyboardShortcuts';
  import { sanitizeModelText } from './editorSecurity';

  let { locale, large, contrast, shortcut }: {
    locale: string; large: boolean; contrast: boolean; shortcut: string
  } = $props();
  let dialog: HTMLDialogElement;
  let input: HTMLTextAreaElement;
  let text = $state('');
  let recording = $state(false);
  let blocked = $state(false);
  let apply: ((text: string) => boolean) | undefined;
  let resolve: (() => void) | undefined;

  export async function request(record: boolean, insert: (text: string) => boolean) {
    apply = insert;
    recording = record;
    blocked = false;
    await tick();
    dialog.showModal();
    input.focus();
    return new Promise<void>(done => { resolve = done; });
  }

  function submit() {
    if (!text) return;
    if (apply?.(text)) dialog.close();
    else {
      blocked = true;
      input.focus();
    }
  }

  function finish() {
    text = '';
    apply = undefined;
    resolve?.();
    resolve = undefined;
  }

  function onKey(event: KeyboardEvent) {
    if (!isCompositionKeydown(event) && event.key === 'Enter' && (event.ctrlKey || event.metaKey)) {
      event.preventDefault();
      submit();
    } else navigateDialog(event);
  }
</script>

<dialog bind:this={dialog} class="editing-dialog paste-dialog" class:large class:contrast
  lang={locale} dir={localeDirection(locale)} aria-labelledby="paste-heading" aria-describedby="paste-help"
  onclose={finish} onkeydown={onKey}>
  <header>
    <h2 id="paste-heading">{translate(locale, 'pasteTitle')}</h2>
    <p id="paste-help">{translate(locale, 'pasteHint', { shortcut })}</p>
  </header>
  <div class="draft-scroll">
    <label for="paste-text">{translate(locale, 'pasteLabel')}</label>
    <textarea id="paste-text" dir="auto" bind:this={input} rows="6" value={text}
      oninput={() => { text = sanitizeModelText(input.value); blocked = false; }}></textarea>
    {#if recording}<p>{translate(locale, 'pasteRecording')}</p>{/if}
  </div>
  {#if blocked}<p role="alert">{translate(locale, 'reviewPasteLimit')}</p>{/if}
  <footer>
    <button type="button" value="cancel" onclick={() => dialog.close()}>{translate(locale, 'draftDecisionCancel')}</button>
    <button class="primary" type="button" disabled={!text} onclick={submit}>{translate(locale, 'insert')}</button>
  </footer>
</dialog>

<style>
  textarea {
    display: block;
    width: 100%;
    padding: 0.6em;
    border: 1px solid #879e98;
    border-radius: 6px;
    resize: vertical;
    font: inherit;
    color: inherit;
    background: white;
  }
  .contrast textarea { border-color: black; }
</style>
