<script lang="ts">
  import { tick } from 'svelte';
  import { localeDirection, translate } from './i18n';
  import { navigateDialog } from './dialogKeys';
  import { asEntry, contentsLimit, contentsRows, validContentsText, type ContentsDecision, type ContentsHeading } from './contentsEditing';
  import type { ContentsEntryEdit, TableOfContentsBlock } from './documentProjection';

  let { locale, large, contrast }: { locale: string; large: boolean; contrast: boolean } = $props();
  let dialog: HTMLDialogElement;
  let input: HTMLInputElement;
  let title = $state('');
  let refresh = $state(false);
  let headings = $state.raw<ContentsHeading[]>([]);
  let rows = $state<ContentsEntryEdit[]>([]);
  let resolve: ((decision?: ContentsDecision) => void) | undefined;

  let targets = $derived(new Map(headings.map(h => [h.target_block_index, h.text])));
  let used = $derived(new Set(rows.map(row => row.target_block_index)));
  let available = $derived(headings.filter(h => !used.has(h.target_block_index)));
  let broken = $derived.by(() => {
    const seen = new Set<number>();
    return rows.map(({ target_block_index: index }) => {
      const bad = !targets.has(index) || seen.has(index);
      seen.add(index);
      return bad;
    });
  });
  let customRows = $derived(!refresh && (rows.length !== headings.length || rows.some((row, i) => {
    const heading = headings[i];
    return heading.target_block_index !== row.target_block_index || heading.level !== row.level ||
      heading.text !== row.text.trim();
  })));
  let invalidText = $derived(!validContentsText(title, 120) || rows.some(row => !validContentsText(row.text, 240)));
  let invalid = $derived(invalidText || broken.some(Boolean) || rows.length > contentsLimit);

  export async function request(block: TableOfContentsBlock, options: ContentsHeading[], regenerate: boolean) {
    title = block.value.title;
    headings = options;
    refresh = regenerate;
    rows = refresh ? options.slice(0, contentsLimit).map(asEntry) : contentsRows(block.value.entries, options);
    await tick();
    dialog.returnValue = 'cancel';
    dialog.showModal();
    input.focus();
    input.select();
    return new Promise<ContentsDecision | undefined>(done => { resolve = done; });
  }

  function finish() {
    if (dialog.returnValue === 'apply' && !invalid) {
      resolve?.({ kind: 'update', title: title.trim(), entries: rows.map(row => ({ ...asEntry(row), text: row.text.trim() })) });
    } else if (dialog.returnValue === 'remove' && !refresh) {
      resolve?.({ kind: 'remove' });
    } else resolve?.();
    resolve = undefined;
    rows = [];
    headings = [];
    title = '';
  }

  async function focusLabel(index: number) {
    await tick();
    (dialog.querySelectorAll<HTMLInputElement>('.contents-label')[index] ?? input).focus();
  }

  function add(select: HTMLSelectElement) {
    const heading = available.find(item => String(item.target_block_index) === select.value);
    if (!heading || rows.length >= contentsLimit) return;
    rows.push(asEntry(heading));
    select.value = '';
    void focusLabel(rows.length - 1);
  }

  function move(index: number, step: number) {
    const [row] = rows.splice(index, 1);
    if (step) rows.splice(index + step, 0, row);
    void focusLabel(Math.min(index + step, rows.length - 1));
  }
</script>

<dialog bind:this={dialog} class="editing-dialog contents-dialog" class:large class:contrast
  lang={locale} dir={localeDirection(locale)} aria-labelledby="contents-heading" aria-describedby={customRows ? 'contents-help writer-index-hint' : 'contents-help'}
  onclose={finish} onkeydown={navigateDialog}>
  <header>
    <h2 id="contents-heading">{translate(locale, refresh ? 'refreshContents' : 'editContents')}</h2>
    <p id="contents-help">{translate(locale, refresh ? 'refreshHint' : 'contentsHint')}</p>
  </header>
  <div class="draft-scroll">
    {#if customRows}
      <p class="privacy-note" id="writer-index-hint">{translate(locale, 'writerIndexHint')}</p>
    {/if}
    <label for="contents-title">{translate(locale, 'contentsTitle')}</label>
    <input id="contents-title" dir="auto" bind:this={input} bind:value={title} aria-invalid={!validContentsText(title, 120)} />
    {#each rows as row, i (row)}
      {@const n = i + 1}
      <div class="contents-row">
        <div class="contents-text" style:--depth={row.level - 1}>
          <input class="contents-label" dir="auto" aria-label={translate(locale, 'entryLabel', { n })}
            aria-invalid={!validContentsText(row.text, 240) || broken[i]} bind:value={row.text} />
          {#if broken[i]}
            <small class="invalid-target">{translate(locale, 'missingTarget')}</small>
          {:else if row.text !== targets.get(row.target_block_index)}
            <small dir="auto"><span aria-hidden="true">↳ </span>{targets.get(row.target_block_index)}</small>
          {/if}
        </div>
        <div class="contents-actions">
          <select aria-label={translate(locale, 'entryLevel', { n })} bind:value={row.level}>
            {#each [1, 2, 3] as level}
              <option value={level}>{translate(locale, 'entryIndent', { n: level })}</option>
            {/each}
          </select>
          <button type="button" disabled={!i} title={translate(locale, 'entryUp', { n })} aria-label={translate(locale, 'entryUp', { n })} onclick={() => move(i, -1)}>↑</button>
          <button type="button" disabled={n === rows.length} title={translate(locale, 'entryDown', { n })} aria-label={translate(locale, 'entryDown', { n })} onclick={() => move(i, 1)}>↓</button>
          <button type="button" title={translate(locale, 'removeEntry', { n })} aria-label={translate(locale, 'removeEntry', { n })} onclick={() => move(i, 0)}>×</button>
        </div>
      </div>
    {/each}
    {#if !headings.length}
      <p>{translate(locale, 'contentsEmpty')}</p>
    {:else if available.length && rows.length < contentsLimit}
      <select class="add-heading" aria-label={translate(locale, 'contentsTarget')} onchange={event => add(event.currentTarget)}>
        <option value="">{translate(locale, 'contentsTarget')}</option>
        {#each available as heading}
          <option value={String(heading.target_block_index)}>{translate(locale, 'headingLevel', { level: heading.level })} · {heading.text}</option>
        {/each}
      </select>
    {/if}
    {#if headings.length > contentsLimit || rows.length > contentsLimit}<p>{translate(locale, 'contentsLimit')}</p>{/if}
  </div>
  {#if invalidText}<p role="alert">{translate(locale, 'contentsError')}</p>{/if}
  <footer>
    {#if !refresh}
      <button type="button" value="remove" onclick={() => dialog.close('remove')}>{translate(locale, 'removeContents')}</button>
    {/if}
    <button type="button" value="cancel" onclick={() => dialog.close('cancel')}>{translate(locale, 'draftDecisionCancel')}</button>
    <button class="primary" type="button" value="apply" disabled={invalid} onclick={() => dialog.close('apply')}>{translate(locale, 'apply')}</button>
  </footer>
</dialog>
