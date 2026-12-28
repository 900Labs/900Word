import type { Node, Slice } from 'prosemirror-model';
import { EditorState, NodeSelection, TextSelection } from 'prosemirror-state';
import type { EditorView } from 'prosemirror-view';
import { describe, expect, it, vi } from 'vitest';
import { recordPastedTextTransaction, recordSelectedDeletionTransaction, stripPastedTrackedChanges } from './editor';
import { supportedSchema as schema } from './editorSchema';
import { captureRevisionDrag, planRevisionDrop, type RevisionDropOptions } from './revisionDrop';

const options: RevisionDropOptions = {
  recording: true,
  author: 'Drop reviewer',
  recordInsertion: recordPastedTextTransaction,
  recordDeletion: (state, author) => recordSelectedDeletionTransaction(state, undefined, author),
  stripRevisions: stripPastedTrackedChanges
};

function paragraph(...content: (string | Node)[]): Node {
  return schema.nodes.paragraph.create(null, content.map(node => typeof node === 'string' ? schema.text(node) : node));
}

function document(...blocks: Node[]): Node {
  return schema.nodes.doc.create(null, blocks);
}

function markedText(text: string, id: string, kind: 'insertion' | 'deletion' = 'insertion'): Node {
  return schema.text(text, [schema.marks.trackedChange.create({
    id, kind, author: 'Original reviewer', createdAt: '2026-01-03T10:00:00Z'
  })]);
}

function review(doc: Node) {
  const marks: { text: string; id: string; kind: string; author: string }[] = [];
  doc.descendants(node => {
    const mark = node.marks.find(mark => mark.type === schema.marks.trackedChange);
    if (node.isText && mark) {
      marks.push({ text: node.text!, id: mark.attrs.id, kind: mark.attrs.kind, author: mark.attrs.author });
    }
  });
  return marks;
}

function drop(state: EditorState, at: number, slice: Slice, moved: boolean, source = state.selection, recording = true) {
  return planRevisionDrop(state, { pos: at, inside: -1 }, slice, moved, { selection: source }, { ...options, recording });
}

function range(doc: Node, from: number, to: number) {
  return EditorState.create({ doc, selection: TextSelection.create(doc, from, to) });
}

describe('recorded text drop', () => {
  it('records source and destination once without consuming the unrelated live selection', () => {
    const doc = document(paragraph('Move this text.'), paragraph('Destination'));
    const source = TextSelection.create(doc, 1, 5);
    const liveSelection = TextSelection.create(doc, 6, 10);
    const state = EditorState.create({ doc, selection: liveSelection });
    const target = doc.content.size - 1;
    const plan = drop(state, target, source.content(), true, source);
    if (typeof plan === 'string') throw Error(plan);
    expect(plan.before).toBe(doc);
    expect(plan.doc.textBetween(0, plan.doc.content.size, '|')).toBe('Move this text.|DestinationMove');
    const [deletion, insertion] = review(plan.doc);
    expect(deletion).toMatchObject({ text: 'Move', kind: 'deletion', author: 'Drop reviewer' });
    expect(insertion).toMatchObject({ text: 'Move', kind: 'insertion', author: 'Drop reviewer' });
    expect(insertion.id).not.toBe(deletion.id);
    expect(plan.selection.empty).toBe(true);
    expect(plan.selection.head).toBe(target + 4);
  });

  it('makes a fresh tracked copy regardless of the source revision ID', () => {
    const doc = document(paragraph(markedText('extra', 'chg-original'), ' apples.'));
    const state = range(doc, 1, 6);
    const plan = drop(state, doc.content.size - 1, state.selection.content(), false);
    if (typeof plan === 'string') throw Error(plan);
    const [original, copy] = review(plan.doc);
    expect(original).toMatchObject({ text: 'extra', kind: 'insertion', id: 'chg-original' });
    expect(copy).toMatchObject({ text: 'extra', kind: 'insertion', author: 'Drop reviewer' });
    expect(copy.id).not.toBe(original.id);
  });

  it('records an external formatted text payload at the drop point', () => {
    const doc = document(paragraph('First text'), paragraph('Second text'));
    const state = range(doc, 1, 6);
    const payload = document(paragraph(schema.text('NEW', [schema.marks.bold.create()])));
    const plan = planRevisionDrop(state, { pos: doc.content.size - 1, inside: -1 },
      payload.slice(1, 4), false, null, options);
    if (typeof plan === 'string') throw Error(plan);
    expect(plan.doc.textBetween(0, plan.doc.content.size, '|')).toBe('First text|Second textNEW');
    expect(plan.doc.lastChild?.lastChild?.marks.some(mark => mark.type === schema.marks.bold)).toBe(true);
    expect(review(plan.doc)).toEqual([expect.objectContaining({ text: 'NEW', kind: 'insertion' })]);
  });

  it('records the moved text from both paragraphs and the inserted paragraph boundary', () => {
    const first = paragraph('First source');
    const second = paragraph('Second source');
    const doc = document(first, second, paragraph('Destination'));
    const state = range(doc, 1, first.nodeSize + 1 + 'Second'.length);
    const plan = drop(state, doc.content.size - 1, state.selection.content(), true);
    if (typeof plan === 'string') throw Error(plan);
    expect(plan.doc.children.map(block => block.textContent)).toEqual([
      'First source', 'Second source', 'DestinationFirst source', 'Second'
    ]);
    const [firstDeletion, secondDeletion, firstInsertion, secondInsertion] = review(plan.doc);
    expect(firstDeletion).toMatchObject({ text: 'First source', kind: 'deletion' });
    expect(secondDeletion).toMatchObject({ text: 'Second', kind: 'deletion', id: firstDeletion.id });
    expect(firstInsertion).toMatchObject({ text: 'First source', kind: 'insertion' });
    expect(secondInsertion).toMatchObject({ text: 'Second', kind: 'insertion', id: firstInsertion.id });
    expect(firstInsertion.id).not.toBe(firstDeletion.id);
    expect(plan.doc.child(2).attrs.insertedBreakAfter).toMatchObject({ id: firstInsertion.id, ordinal: 0 });
    expect(plan.doc.child(3).attrs.insertedBreakBefore).toMatchObject({ id: firstInsertion.id, ordinal: 0 });
  });

  it('leaves the source alone if the insertion cannot be made', () => {
    const doc = document(paragraph('Apple and pear'));
    const state = range(doc, 1, 6);
    const recordInsertion = vi.fn(() => undefined);
    const plan = planRevisionDrop(state, { pos: 14, inside: -1 }, state.selection.content(), true,
      { selection: state.selection }, { ...options, recordInsertion });
    expect(plan).toBe('blocked');
    expect(recordInsertion).toHaveBeenCalledOnce();
    expect(review(state.doc)).toEqual([]);
    expect(state.doc.textContent).toBe('Apple and pear');
  });

  it('blocks a stale source, an earlier revision and a split grapheme', () => {
    const doc = document(paragraph('whole apple'));
    const state = range(doc, 7, 12);
    const stale = range(document(paragraph('green apple')), 7, 12).selection;
    expect(drop(state, 1, state.selection.content(), true, stale)).toBe('blocked');

    const revised = range(document(paragraph(markedText('old', 'chg-original'), ' pending change')), 1, 4);
    expect(drop(revised, 13, revised.selection.content(), true)).toBe('blocked');

    const grapheme = range(document(paragraph('a\u0301 and pear')), 1, 2);
    expect(drop(grapheme, 9, grapheme.selection.content(), true)).toBe('blocked');
  });

  it('leaves a drop inside or adjacent to the source selection unchanged', () => {
    const state = range(document(paragraph('whole apple')), 7, 12);
    for (const pos of [7, 8, 12]) {
      expect(drop(state, pos, state.selection.content(), true)).toBe('unchanged');
    }
  });

  it('refuses to insert inside a pending deletion, over a break, or into a protected cell', () => {
    const cell = schema.nodes.table_cell.create({ unsupported: true }, paragraph('Cell'));
    const table = schema.nodes.table.create(null, schema.nodes.table_row.create(null, cell));
    const source = paragraph('apple');
    const marker = schema.nodes.page_break.create();
    const marked = paragraph(markedText('removed', 'chg-removed', 'deletion'));
    const doc = document(source, marker, marked, table);
    const state = range(doc, 1, 6);
    const slice = state.selection.content();
    expect(drop(state, source.nodeSize + marker.nodeSize + 3, slice, true)).toBe('blocked');
    expect(planRevisionDrop(state, { pos: source.nodeSize, inside: source.nodeSize }, slice,
      true, { selection: state.selection }, options)).toBe('blocked');
    const cellPosition = source.nodeSize + marker.nodeSize + marked.nodeSize + 5;
    expect(drop(state, cellPosition, slice, true)).toBe('blocked');
    expect(drop(state, cellPosition, slice, true, state.selection, false)).toBe('blocked');
    expect(review(state.doc)).toHaveLength(1);
  });

  it('does not turn a dragged page break into a text revision', () => {
    const doc = document(schema.nodes.page_break.create(), paragraph('Draft'));
    const state = EditorState.create({ doc, selection: NodeSelection.create(doc, 0) });
    expect(drop(state, 4, state.selection.content(), true)).toBe('blocked');
    expect(drop(state, 4, state.selection.content(), false)).toBe('blocked');
  });
});

describe('drops with recording off', () => {
  it('leaves an ordinary internal move with a stable selection to the native handler', () => {
    const state = range(document(paragraph(markedText('review', 'chg-original'), ' body')), 1, 7);
    expect(drop(state, 12, state.selection.content(), true, state.selection, false)).toBe('native');
  });

  it('moves captured text with its identity when the live selection changed', () => {
    const doc = document(paragraph(markedText('review', 'chg-original'), ' body'));
    const state = range(doc, 8, 12);
    const origin = TextSelection.create(doc, 1, 7);
    const plan = drop(state, 12, origin.content(), true, origin, false);
    if (typeof plan === 'string') throw Error(plan);
    expect(plan.doc.textContent).toBe(' bodyreview');
    expect(review(plan.doc)).toEqual([expect.objectContaining({ text: 'review', id: 'chg-original' })]);
  });

  it('refuses to delete the live selection if an internal text drag has no captured source', () => {
    const state = range(document(paragraph('old text and new selection')), 14, 17);
    const slice = state.doc.slice(1, 4);
    expect(planRevisionDrop(state, { pos: 8, inside: -1 }, slice, true, null,
      { ...options, recording: false })).toBe('blocked');
  });

  it('strips a revision ID from the copied payload and keeps the source mark', () => {
    const doc = document(paragraph(markedText('review', 'chg-original'), ' body'));
    const state = range(doc, 1, 7);
    const plan = drop(state, 12, state.selection.content(), false, state.selection, false);
    if (typeof plan === 'string') throw Error(plan);
    expect(plan.doc.textContent).toBe('review bodyreview');
    expect(review(plan.doc)).toEqual([expect.objectContaining({ text: 'review', id: 'chg-original' })]);
  });
});

it('captures only a drag started inside the actual editor selection', () => {
  const state = range(document(paragraph('whole apple')), 7, 12);
  const posAtCoords = vi.fn(() => ({ pos: 8, inside: 0 }));
  const view = { state, posAtCoords } as unknown as EditorView;
  const event = { clientX: 43, clientY: 87, dataTransfer: {} } as unknown as DragEvent;
  expect(captureRevisionDrag(view, event)?.selection).toBe(state.selection);
  expect(posAtCoords).toHaveBeenCalledWith({ left: 43, top: 87 });
  posAtCoords.mockReturnValue({ pos: 4, inside: 0 });
  expect(captureRevisionDrag(view, event)).toBeNull();
});
