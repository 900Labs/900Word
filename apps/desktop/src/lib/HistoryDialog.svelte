<script lang="ts" module>
  export interface HistoryEntry {
    token: string;
    modified_at: string;
    word_count: number;
    block_count: number;
    preview: string;
  }
</script>

<script lang="ts">
  import { tick } from 'svelte';
  import { localeDirection, translate } from './i18n';
  import { navigateDialog } from './dialogKeys';
  import { isCompositionKeydown } from './keyboardShortcuts';

  let { locale, large, contrast }: { locale: string; large: boolean; contrast: boolean } = $props();
  let dialog: HTMLDialogElement;
  let entries = $state.raw<HistoryEntry[]>([]);
  let index = $state(0);
  let selected = $derived(entries[index]);
  let resolve: ((token?: string) => void) | undefined;
  let formatter = $derived(new Intl.DateTimeFormat(locale, { dateStyle: 'medium', timeStyle: 'medium' }));

  export async function request(history: HistoryEntry[]) {
    entries = history;
    index = 0;
    await tick();
    dialog.returnValue = 'cancel';
    dialog.showModal();
    focusEntry(0);
    return new Promise<string | undefined>(done => { resolve = done; });
  }

  function finish() {
    resolve?.(dialog.returnValue === 'restore' ? selected?.token : undefined);
    resolve = undefined;
    entries = [];
  }

  function focusEntry(next: number) {
    index = Math.max(0, Math.min(next, entries.length - 1));
    dialog.querySelectorAll<HTMLButtonElement>('.history-entry')[index]?.focus();
  }

  function navigate(event: KeyboardEvent) {
    if (isCompositionKeydown(event)) return;
    if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
      event.preventDefault();
      focusEntry(index + (event.key === 'ArrowDown' ? 1 : -1));
    }
  }

  function timestamp(value: string) {
    const time = Date.parse(value);
    return Number.isFinite(time) ? formatter.format(time) : '';
  }
</script>

<dialog bind:this={dialog} class="editing-dialog history-dialog" class:large class:contrast
  lang={locale} dir={localeDirection(locale)} aria-labelledby="history-heading" aria-describedby="history-help"
  onclose={finish} onkeydown={navigateDialog}>
  <header>
    <h2 id="history-heading">{translate(locale, 'revisionHistory')}</h2>
    <p id="history-help">{translate(locale, 'historyHint')}</p>
  </header>
  {#if selected}
    <div class="history-body">
      <div class="history-list">
        {#each entries as entry, i (entry.token)}
          <button type="button" class="history-entry" aria-pressed={i === index} tabindex={i === index ? 0 : -1}
            onclick={() => focusEntry(i)} onkeydown={navigate}>
            <strong>{i ? translate(locale, 'historySteps', { n: i + 1 }) : translate(locale, 'previousEdit')}</strong>
            <small>{timestamp(entry.modified_at)}</small>
          </button>
        {/each}
      </div>
      <section aria-live="polite">
        <h3>{translate(locale, 'historyExcerpt')}</h3>
        <small>{translate(locale, 'historyStats', { words: selected.word_count, blocks: selected.block_count })}</small>
        <p dir="auto">{selected.preview || translate(locale, 'historyBlank')}</p>
      </section>
    </div>
  {:else}
    <p class="history-empty">{translate(locale, 'historyEmpty')}</p>
  {/if}
  <footer>
    <button type="button" value="cancel" onclick={() => dialog.close('cancel')}>{translate(locale, 'draftDecisionCancel')}</button>
    <button type="button" value="restore" class="primary" disabled={!selected} onclick={() => dialog.close('restore')}>{translate(locale, 'restoreRevision')}</button>
  </footer>
</dialog>
