import type { Node } from 'prosemirror-model';
import { AllSelection, NodeSelection, TextSelection } from 'prosemirror-state';
import { describe, expect, it } from 'vitest';
import { mappedSelection } from './editSelection';
import { supportedSchema as schema } from './editorSchema';

function paragraph(text: string): Node {
  return schema.nodes.paragraph.create(null, text ? schema.text(text) : undefined);
}

function document(...blocks: Node[]): Node {
  return schema.nodes.doc.create(null, blocks);
}

function caret(doc: Node, block: number, offset: number): TextSelection {
  const position = doc.children.slice(0, block).reduce((size, node) => size + node.nodeSize, 1);
  return TextSelection.create(doc, position + offset);
}

describe('selection across editor rebuilds', () => {
  it('keeps focus positions in a later paragraph across undo and redo', () => {
    const before = document(paragraph('First paragraph.'), paragraph('IJKL apple MNOP'));
    const after = document(paragraph('First paragraph.'), paragraph('IJKLX apple MNOP'));
    const inserted = caret(after, 1, 5);
    const undone = mappedSelection(inserted, before);
    expect(undone.eq(caret(before, 1, 4))).toBe(true);
    expect(mappedSelection(undone, after).eq(inserted)).toBe(true);
  });

  it.each(['a', '😀'])('undoes and redoes repeated %s beside the cursor', (character) => {
    const before = document(paragraph(character.repeat(4)));
    const after = document(paragraph(character.repeat(5)));
    const inserted = caret(after, 0, character.length * 3);
    const undone = mappedSelection(inserted, before);
    expect(undone.eq(caret(before, 0, character.length * 2))).toBe(true);
    expect(mappedSelection(undone, after).eq(inserted)).toBe(true);
  });

  it('maps changes before a cursor and leaves changes after it alone', () => {
    const before = document(paragraph('Some interesting text'));
    const selection = caret(before, 0, 5);
    const prepended = document(paragraph('Look! Some interesting text'));
    const appended = document(paragraph('Some interesting text and more'));
    expect(mappedSelection(selection, prepended).eq(caret(prepended, 0, 11))).toBe(true);
    expect(mappedSelection(selection, appended).eq(caret(appended, 0, 5))).toBe(true);
  });

  it('keeps a unique unchanged paragraph between two edits', () => {
    const before = document(paragraph('Left'), paragraph('Read this paragraph'), paragraph('Right'));
    const after = document(paragraph('New left text'), paragraph('Read this paragraph'), paragraph('New right text'));
    expect(mappedSelection(caret(before, 1, 6), after).eq(caret(after, 1, 6))).toBe(true);
  });

  it('retains a backwards range when formatting and the block type change', () => {
    const before = document(paragraph('Some text'));
    const after = document(schema.nodes.heading.create({ level: 2 }, [
      schema.text('Some '),
      schema.text('te', [schema.marks.bold.create()]),
      schema.text('xt')
    ]));
    const previous = TextSelection.create(before, 10, 6);
    const result = mappedSelection(previous, after);
    expect(result.eq(TextSelection.create(after, 10, 6))).toBe(true);
    expect(after.textBetween(result.from, result.to)).toBe('text');
  });

  it('maps a backwards range around an insertion and excludes text added outside its start', () => {
    const before = document(paragraph('one two three'));
    const after = document(paragraph('one long two three'));
    const result = mappedSelection(TextSelection.create(before, 8, 5), after);
    expect(result.eq(TextSelection.create(after, 13, 10))).toBe(true);
    expect(after.textBetween(result.from, result.to)).toBe('two');
  });

  it('restores a text caret when the selected range or surrounding block was deleted', () => {
    const before = document(paragraph('First.'), paragraph('Delete this'), paragraph('Last.'));
    const after = document(paragraph('First.'), paragraph('Last.'));
    const start = caret(before, 1, 2).from;
    const end = caret(before, 1, 9).from;
    const result = mappedSelection(TextSelection.create(before, start, end), after);
    expect(result.eq(caret(after, 0, 'First.'.length))).toBe(true);
  });

  it('moves a caret through a paragraph split and join', () => {
    const joined = document(paragraph('First second'));
    const split = document(paragraph('First '), paragraph('second'));
    const selection = caret(joined, 0, 8);
    const splitSelection = mappedSelection(selection, split);
    expect(splitSelection.eq(caret(split, 1, 2))).toBe(true);
    expect(mappedSelection(splitSelection, joined).eq(selection)).toBe(true);
    expect(mappedSelection(caret(split, 1, 0), joined).eq(caret(joined, 0, 6))).toBe(true);
    expect(mappedSelection(caret(joined, 0, 6), split).eq(caret(split, 1, 0))).toBe(true);
  });

  it('keeps a cursor in a table cell when a block is inserted before the table', () => {
    const cell = schema.nodes.table_cell.create(null, paragraph('Second cell'));
    const row = schema.nodes.table_row.create(null, [
      schema.nodes.table_cell.create(null, paragraph('First cell')),
      cell
    ]);
    const table = schema.nodes.table.create(null, row);
    const first = paragraph('First paragraph.');
    const extra = paragraph('New paragraph.');
    const before = document(first, table);
    const after = document(first, extra, table);
    let position = 0;
    before.descendants((node, at) => {
      if (node === cell.firstChild) position = at + 1 + 3;
    });
    const previous = TextSelection.create(before, position);
    const result = mappedSelection(previous, after);
    expect(result.eq(TextSelection.create(after, position + extra.nodeSize))).toBe(true);
    expect(result.$head.parent.textContent).toBe('Second cell');
  });

  it('keeps a selected node after an insertion and falls back when the node is deleted', () => {
    const marker = schema.nodes.page_break.create();
    const first = paragraph('First.');
    const last = paragraph('Last.');
    const extra = paragraph('Extra.');
    const before = document(first, marker, last);
    const after = document(first, extra, marker, last);
    const removed = document(first, extra, last);
    const previous = NodeSelection.create(before, first.nodeSize);
    const selected = mappedSelection(previous, after);
    expect(selected.eq(NodeSelection.create(after, first.nodeSize + extra.nodeSize))).toBe(true);
    expect(mappedSelection(selected, removed).eq(caret(removed, 2, 0))).toBe(true);
  });

  it('does not select a different image that replaced a selected image', () => {
    const before = document(schema.nodes.image.create({ assetId: 'old-image' }), paragraph('Body'));
    const after = document(schema.nodes.image.create({ assetId: 'replacement' }), paragraph('Body'));
    expect(mappedSelection(NodeSelection.create(before, 0), after).eq(caret(after, 1, 0))).toBe(true);
  });

  it('keeps a selected container when only its contents change', () => {
    function table(text: string): Node {
      const cell = schema.nodes.table_cell.create(null, paragraph(text));
      return schema.nodes.table.create(null, schema.nodes.table_row.create(null, cell));
    }
    const before = document(table('Cell contents'), paragraph('Body'));
    const after = document(table('Edited cell contents'), paragraph('Body'));
    expect(mappedSelection(NodeSelection.create(before, 0), after).eq(NodeSelection.create(after, 0))).toBe(true);
  });

  it('keeps selections on equal documents and selects all on the replacement document', () => {
    const original = document(paragraph('Body'));
    const clone = document(paragraph('Body'));
    const changed = document(paragraph('Longer body.'), paragraph('End'));
    const previous = caret(original, 0, 2);
    expect(mappedSelection(previous, original)).toBe(previous);
    const clonedSelection = mappedSelection(previous, clone);
    expect(clonedSelection.eq(previous)).toBe(true);
    expect(clonedSelection.$head.doc).toBe(clone);
    expect(mappedSelection(new AllSelection(original), changed).eq(new AllSelection(changed))).toBe(true);
  });
});
