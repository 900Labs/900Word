import { describe, expect, it } from 'vitest';
import { asEntry, contentsHeadings, contentsRows, validContentsText } from './contentsEditing';
import type { HeadingBlock, Inline } from './documentProjection';

function heading(level: number, inlines: Inline[], bookmark_id?: string): HeadingBlock {
  return { type: 'Heading', value: { level, inlines, bookmark_id } };
}

describe('editing a table of contents', () => {
  it('previews visible top-level headings at their original block indexes', () => {
    const deletion: Inline = { text: 'Old', tracked_change: { id: 'r', kind: 'deletion', author: 'A', created_at: '2026-01-01T00:00:00Z' } };
    const headings = contentsHeadings([
      { type: 'PageBreak' }, heading(1, [deletion]), heading(4, [{ text: 'Other' }]),
      heading(2, [deletion, { text: '  Near\n' }, { text: 'the gate' }], 'gate'),
      heading(3, [{ text: '🌳'.repeat(241) }])
    ]);
    expect(headings.map(asEntry)).toEqual([
      { text: 'Near the gate', level: 2, target_block_index: 3 },
      { text: '🌳'.repeat(240), level: 3, target_block_index: 4 }
    ]);
  });

  it('keeps custom order, level and label and flags missing or ambiguous bookmarks', () => {
    const headings = contentsHeadings(['a', 'b', 'a', 'c'].map(id => heading(1, [{ text: 'Same' }], id)));
    const existing = ['c', 'a', 'gone', 'b'].map(id => ({ target_bookmark_id: id, level: 2, text: 'Manual ' + id }));
    const rows = contentsRows(existing, headings);
    expect(rows.map(row => row.target_block_index)).toEqual([3, -1, -1, 1]);
    expect(rows[0]).toEqual({ level: 2, text: 'Manual c', target_block_index: 3 });
  });

  it('validates trimmed scalar counts and rejects invisible controls or broken UTF-16', () => {
    expect(validContentsText(' ' + '🌳'.repeat(120) + ' ', 120)).toBe(true);
    for (const text of ['🌳'.repeat(121), '   ', 'a\u0085b', '\ud800', 'a\nb']) {
      expect(validContentsText(text, 120)).toBe(false);
    }
  });
});
