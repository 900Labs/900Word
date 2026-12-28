import {
  hasInlineContent, pageFieldFallbackText,
  type Block, type ContentsEntryEdit, type TableOfContentsEntry
} from './documentProjection';
import { sanitizeModelText } from './editorSecurity';

export const contentsLimit = 512;
export type ContentsHeading = ContentsEntryEdit & { bookmark?: string | null };
export type ContentsDecision =
  | { kind: 'remove' }
  | { kind: 'update'; title: string; entries: ContentsEntryEdit[] };

// Keep the refresh preview in step with word-core's table_of_contents_heading_text.
export function contentsHeadings(blocks: Block[]): ContentsHeading[] {
  return blocks.flatMap((block, index) => {
    if (!hasInlineContent(block) || block.type !== 'Heading') return [];
    const { level, bookmark_id, inlines } = block.value;
    if (![1, 2, 3].includes(level)) return [];
    const text = inlines.filter(run => run.tracked_change?.kind !== 'deletion')
      .map(run => run.note_reference?.label ?? (run.field ? pageFieldFallbackText(run.field) : run.text)).join('');
    const clean = sanitizeModelText(text).replace(/[\t\r\n]/g, ' ').replace(/\p{Cc}/gu, '').trimStart();
    const label = Array.from(clean).slice(0, 240).join('').trimEnd();
    return label ? [{ level, text: label, target_block_index: index, bookmark: bookmark_id }] : [];
  });
}

export function asEntry({ level, text, target_block_index }: ContentsEntryEdit): ContentsEntryEdit {
  return { level, text, target_block_index };
}

export function contentsRows(entries: TableOfContentsEntry[], headings: ContentsHeading[]): ContentsEntryEdit[] {
  // A stale or ambiguous link must remain visible until explicitly removed or refreshed.
  const indexes = new Map<string, number>();
  for (const { bookmark, target_block_index } of headings) {
    if (bookmark) indexes.set(bookmark, indexes.has(bookmark) ? -1 : target_block_index);
  }
  return entries.map(({ text, level, target_bookmark_id }) =>
    ({ text, level, target_block_index: indexes.get(target_bookmark_id) ?? -1 }));
}

export function validContentsText(value: string, limit: number) {
  const clean = value.trim();
  return clean.length > 0 && Array.from(clean).length <= limit &&
    clean === sanitizeModelText(clean) && !/\p{Cc}/u.test(clean);
}
