import { describe, expect, it } from 'vitest';
import { Fragment, Slice } from 'prosemirror-model';
import { EditorState, NodeSelection, TextSelection, type Transaction } from 'prosemirror-state';
import { Decoration } from 'prosemirror-view';
import {
  findEditorDocMatches,
  addEditorCommentTransaction,
  adjustSelectedListLevelTransaction,
  clearEditorDirectFormattingTransaction,
  continueListOnEnterTransaction,
  editorTopLevelInsertionIndex,
  editorDocPlainText,
  editorDocSpellText,
  editorStateSelectionFormatting,
  editTableStructureTransaction,
  imageScalePercentFromResizeDrag,
  insertDefaultTableTransaction,
  insertEditorLineBreakTransaction,
  insertEditorNoteReferenceTransaction,
  insertPageBreakTransaction,
  insertTableTransaction,
  joinAdjacentEditorTextblocksTransaction,
  mapSpellIssuesToEditorRanges,
  moveToAdjacentTableCellTransaction,
  orderedListMarkerPlugin,
  pastePlainTextAsBlocksTransaction,
  preservesInsertedParagraphBreaks,
  recordAdjacentDeletionTransaction,
  recordComposedTextTransaction,
  recordPastedTextTransaction,
  recordSelectedDeletionTransaction,
  recordTextInsertionTransaction,
  removeInheritedRevisionFromInput,
  removeEditorCommentTransaction,
  removePageBreakTransaction,
  removeEditorNoteReferenceTransaction,
  removeEditorLinkTransaction,
  removeEditorBlockBookmarkTransaction,
  replaceAllEditorText,
  replaceEditorSpellIssue,
  sanitizeEditorTextTransaction,
  setEditorParagraphFormatTransaction,
  setEditorBlockBookmarkTransaction,
  setSelectedImageAttrsTransaction,
  setSelectedTableCellAttrsTransaction,
  setSelectedTableColumnWidthTransaction,
  restoreEditorSelection,
  selectEditorTopLevelBlock,
  setEditorBlockType,
  setEditorBlockTypeTransaction,
  setEditorLinkTransaction,
  setEditorTextStyleTransaction,
  selectedEditorText,
  smartTypingInputTransaction,
  splitEditorTextblockTransaction,
  stripPastedTrackedChanges,
  toggleEditorMark,
  toggleEditorListTransaction,
  toggleEditorMarkTransaction
} from './editor';
import { supportedSchema } from './editorSchema';
import { editorDocToWordCoreBlocks } from './documentProjection';

describe('editor keyboard editing', () => {
  const normal = (text: string, bookmarkId: string | null = null) =>
    supportedSchema.node('paragraph', { bookmarkId }, supportedSchema.text(text));
  const note = supportedSchema.node('note_reference', { id: 'note-example', kind: 'footnote', label: '1' });
  const stateAt = (doc: ReturnType<typeof supportedSchema.node>, from: number, to = from) =>
    EditorState.create({ doc, selection: TextSelection.create(doc, from, to) });

  it('splits a body paragraph around a selected range and keeps one bookmark', () => {
    const doc = supportedSchema.node('doc', null, normal('LeftReplaceRight', 'bm-note'));
    const split = splitEditorTextblockTransaction(stateAt(doc, 5, 12));
    expect(split?.doc.childCount).toBe(2);
    expect(split?.doc.child(0).textContent).toBe('Left');
    expect(split?.doc.child(0).attrs.bookmarkId).toBe('bm-note');
    expect(split?.doc.child(1).textContent).toBe('Right');
    expect(split?.doc.child(1).attrs.bookmarkId).toBeNull();
    expect(split?.selection.$from.parentOffset).toBe(0);
    expect(split?.selection.$from.parent.textContent).toBe('Right');
  });

  it('keeps content and its bookmark when Enter inserts an empty line before a heading', () => {
    const heading = supportedSchema.node('heading', { level: 2, bookmarkId: 'bm-heading' }, [
      note,
      supportedSchema.text('Topic')
    ]);
    const doc = supportedSchema.node('doc', null, heading);
    const before = splitEditorTextblockTransaction(stateAt(doc, 1));
    expect(before?.doc.child(0).type.name).toBe('paragraph');
    expect(before?.doc.child(0).attrs.bookmarkId).toBeNull();
    expect(before?.doc.child(1).eq(heading)).toBe(true);

    const after = splitEditorTextblockTransaction(stateAt(doc, heading.nodeSize - 1));
    expect(after?.doc.child(0).eq(heading)).toBe(true);
    expect(after?.doc.child(1).type.name).toBe('paragraph');
    expect(after?.selection.$from.parent).toBe(after?.doc.child(1));
  });

  it('adds a soft newline in the current paragraph while keeping inline notes', () => {
    const paragraph = supportedSchema.node('paragraph', null, [supportedSchema.text('A'), note, supportedSchema.text('B')]);
    const doc = supportedSchema.node('doc', null, paragraph);
    const state = stateAt(doc, 2);
    const edit = insertEditorLineBreakTransaction(state);
    expect(edit?.doc.childCount).toBe(1);
    expect(edit?.doc.child(0).textContent).toBe('A\n1B');
    expect(edit?.doc.child(0).child(1).eq(note)).toBe(true);
    expect(editorDocToWordCoreBlocks(edit!.doc.toJSON())).toMatchObject([{
      type: 'Paragraph',
      value: {
        inlines: [
          { text: 'A\n' },
          { note_reference: { id: 'note-example', kind: 'footnote', label: '1' } },
          { text: 'B' }
        ]
      }
    }]);

    const tracking = { recording: true, author: 'Local User' };
    const tracked = insertEditorLineBreakTransaction(state, tracking);
    expect(tracked?.doc.child(0).child(1).text).toBe('\n');
    expect(tracked?.doc.child(0).child(1).marks[0].attrs.kind).toBe('insertion');
    expect(insertEditorLineBreakTransaction(stateAt(doc, 1, 2), tracking)).toBeUndefined();
  });

  it('joins ordinary paragraphs in both directions without dropping inline atoms or bookmarks', () => {
    const after = supportedSchema.node('paragraph', { bookmarkId: 'bm-after' }, [
      supportedSchema.text('Right', [supportedSchema.marks.bold.create()]),
      note
    ]);
    const before = normal('Left');
    const doc = supportedSchema.node('doc', null, [before, after]);
    for (const [pos, direction] of [[before.nodeSize + 1, -1], [before.nodeSize - 1, 1]] as const) {
      const edit = joinAdjacentEditorTextblocksTransaction(stateAt(doc, pos), direction);
      expect(edit?.doc.childCount).toBe(1);
      const merged = edit?.doc.child(0);
      expect(merged?.attrs.bookmarkId).toBe('bm-after');
      expect(merged?.textContent).toBe('LeftRight1');
      expect(merged?.child(1).marks[0].type).toBe(supportedSchema.marks.bold);
      expect(merged?.child(2).eq(note)).toBe(true);
      expect(edit?.selection.from).toBe(5);
    }
    const distinct = supportedSchema.node('doc', null, [normal('Left', 'bm-before'), after]);
    expect(joinAdjacentEditorTextblocksTransaction(stateAt(distinct, before.nodeSize + 1), -1)).toBeUndefined();
  });

  it('splits inside a table cell and joins only textblocks within that cell', () => {
    const state = tableStateWithSelection('A1');
    const range = textRange(state.doc, 'A1');
    const firstCell = (doc: typeof state.doc) => doc.child(0).child(0).child(0);
    const split = splitEditorTextblockTransaction(stateAt(state.doc, range.from + 1));
    expect(firstCell(split!.doc).childCount).toBe(2);
    expect(firstCell(split!.doc).child(0).textContent).toBe('A');
    expect(firstCell(split!.doc).child(1).textContent).toBe('1');
    const restored = joinAdjacentEditorTextblocksTransaction(stateAt(split!.doc, split!.selection.from), -1);
    expect(restored?.doc.eq(state.doc)).toBe(true);
    expect(joinAdjacentEditorTextblocksTransaction(stateAt(state.doc, textRange(state.doc, 'A2').from), -1)).toBeUndefined();
  });

  it('moves in row order between cells without changing the table and lets Tab leave at the edges', () => {
    const { doc } = tableStateWithSelection('A1');
    for (const [from, to, direction] of [['A1', 'A2', 1], ['A2', 'B1', 1], ['B1', 'A2', -1]] as const) {
      const edit = moveToAdjacentTableCellTransaction(stateAt(doc, textRange(doc, from).from), direction);
      expect(edit?.selection.from).toBe(textRange(doc, to).from);
      expect(edit?.docChanged).toBe(false);
    }
    expect(moveToAdjacentTableCellTransaction(stateAt(doc, textRange(doc, 'A1').from), -1)).toBeUndefined();
    expect(moveToAdjacentTableCellTransaction(stateAt(doc, textRange(doc, 'B2').from), 1)).toBeUndefined();
    const spanning = stateAt(doc, textRange(doc, 'A1').from, textRange(doc, 'A2').to);
    expect(moveToAdjacentTableCellTransaction(spanning, 1)).toBeUndefined();
  });

  it('continues a bookmarked list item without creating a duplicate anchor', () => {
    const item = supportedSchema.node('list_item', { level: 2 }, normal('OneTwo', 'bm-item'));
    const list = supportedSchema.node('ordered_list', null, item);
    const doc = supportedSchema.node('doc', null, list);
    const start = textRange(doc, 'OneTwo').from;
    const split = continueListOnEnterTransaction(stateAt(doc, start + 3));
    expect(split?.doc.child(0).child(0).child(0).attrs.bookmarkId).toBe('bm-item');
    expect(split?.doc.child(0).child(1).child(0).attrs.bookmarkId).toBeNull();
    expect(split?.doc.child(0).child(1).attrs.level).toBe(2);

    const before = continueListOnEnterTransaction(stateAt(doc, start));
    expect(before?.doc.child(0).child(0).child(0).attrs.bookmarkId).toBeNull();
    expect(before?.doc.child(0).child(1).child(0).eq(item.child(0))).toBe(true);
  });
});

describe('tracked typing and deletion', () => {
  const body = (...content: Array<ReturnType<typeof supportedSchema.text>>) =>
    supportedSchema.node('doc', null, supportedSchema.node('paragraph', null, content));
  const revision = supportedSchema.mark('trackedChange', {
    id: 'chg-existing', kind: 'insertion', author: 'Imported author', createdAt: '2025-01-01T00:00:00.000Z'
  });
  const note = supportedSchema.node('note_reference', { kind: 'footnote', id: 'note-kept', label: '1' });
  const stateAt = (doc: ReturnType<typeof supportedSchema.node>, from: number, to = from) =>
    EditorState.create({ doc, selection: TextSelection.create(doc, from, to) });

  it('records and advances across a whole grapheme in either direction', () => {
    const emoji = '👩🏽‍💻';
    const doc = body(supportedSchema.text('Aé' + emoji + 'B'));
    const from = 3;
    const to = from + emoji.length;
    for (const [position, direction, next] of [[to, -1, from], [from, 1, to], [from + 2, 1, to]] as const) {
      const state = stateAt(doc, position);
      const deletion = recordAdjacentDeletionTransaction(state, direction)!;
      expect(deletion.doc.textContent).toBe(doc.textContent);
      expect(deletion.doc.firstChild?.child(1).text).toBe(emoji);
      expect(deletion.doc.firstChild?.child(1).marks[0].attrs.kind).toBe('deletion');
      expect(deletion.selection.from).toBe(next);
      const repeated = recordAdjacentDeletionTransaction(state.apply(deletion), direction)!;
      expect(repeated.doc.textContent).toBe(doc.textContent);
      expect(repeated.selection.from).toBe(next + direction);
    }
  });

  it('keeps combining characters together across comment and formatting spans', () => {
    const comment = supportedSchema.mark('comment', { id: 'cmt-mark' });
    const bold = supportedSchema.mark('bold');
    const doc = body(supportedSchema.text('e', [comment]), supportedSchema.text('\u0301', [bold]));
    const deleted = recordAdjacentDeletionTransaction(stateAt(doc, 3), -1)!;
    const [base, accent] = deleted.doc.firstChild!.content.content;
    expect(base.marks).toContain(comment);
    expect(accent.marks).toContain(bold);
    const changes = [base, accent].map((node) => node.marks.find((mark) => mark.type.name === 'trackedChange'));
    expect(changes[0]?.attrs.kind).toBe('deletion');
    expect(changes[1]).toEqual(changes[0]);
    expect(recordSelectedDeletionTransaction(stateAt(doc, 1, 2))!.doc.eq(doc)).toBe(true);
    expect(recordTextInsertionTransaction(stateAt(doc, 2), 'x')).toBeUndefined();
  });

  it('preserves older revisions, note atoms, and unaffected text when deleting or replacing', () => {
    const comment = supportedSchema.mark('comment', { id: 'cmt-still-here' });
    const doc = supportedSchema.node('doc', null, supportedSchema.node('paragraph', null, [
      supportedSchema.text('a', [comment]), note, supportedSchema.text('rev', [revision]), supportedSchema.text('b')
    ]));
    const adjacentNote = recordAdjacentDeletionTransaction(stateAt(doc, 3), -1)!;
    expect(adjacentNote.docChanged).toBe(false);
    expect(adjacentNote.selection.from).toBe(2);
    const adjacentRevision = recordAdjacentDeletionTransaction(stateAt(doc, 3), 1)!;
    expect(adjacentRevision.docChanged).toBe(false);
    expect(adjacentRevision.selection.from).toBe(4);

    const selected = stateAt(doc, 1, 7);
    const deleted = recordSelectedDeletionTransaction(selected)!;
    const replacement = recordTextInsertionTransaction(selected, 'new')!;
    for (const edit of [deleted, replacement]) {
      const [left, remainingNote, existing, right] = edit.doc.firstChild!.content.content;
      const deletion = left.marks.find((mark) => mark.type.name === 'trackedChange');
      expect(deletion?.attrs.kind).toBe('deletion');
      expect(left.marks).toContain(comment);
      expect(remainingNote.eq(note)).toBe(true);
      expect(existing.marks).toEqual([revision]);
      expect(right.marks).toEqual([deletion]);
    }
    expect(replacement.doc.textContent).toBe('a1revbnew');
  });

  it('only extends an adjacent insertion when the caller provides its live typing mark', () => {
    const state = stateAt(body(), 1);
    const first = state.apply(recordTextInsertionTransaction(state, 'w')!);
    const currentMark = first.doc.firstChild!.firstChild!.marks[0];
    const continued = first.apply(recordTextInsertionTransaction(first, 'ord', undefined, 'Local User', currentMark)!);
    expect(continued.doc.firstChild?.childCount).toBe(1);
    expect(continued.doc.firstChild?.firstChild?.text).toBe('word');
    expect(continued.doc.firstChild?.firstChild?.marks).toEqual([currentMark]);

    const next = continued.apply(recordTextInsertionTransaction(continued, 'more')!);
    expect(next.doc.firstChild?.childCount).toBe(2);
    expect(next.doc.firstChild?.lastChild?.marks[0].attrs.id).not.toBe(currentMark.attrs.id);
  });

  it('records a single text paragraph pasted over a selection with its inline formatting intact', () => {
    const doc = body(supportedSchema.text('Old text'));
    const state = stateAt(doc, 1, 4);
    const bold = supportedSchema.mark('bold');
    const paragraph = supportedSchema.node('paragraph', null, [
      supportedSchema.text('New ', [bold]), supportedSchema.text('words')
    ]);
    const paste = recordPastedTextTransaction(state, new Slice(Fragment.from(paragraph), 1, 1))!;
    const [old, formatted, plain, rest] = paste.doc.firstChild!.content.content;
    expect([old.text, formatted.text, plain.text, rest.text]).toEqual(['Old', 'New ', 'words', ' text']);
    expect(old.marks[0].attrs.kind).toBe('deletion');
    const insertion = plain.marks[0];
    expect(insertion.attrs.kind).toBe('insertion');
    expect(formatted.marks).toEqual([bold, insertion]);
    expect(rest.marks).toEqual([]);
    expect(recordPastedTextTransaction(state, new Slice(Fragment.from(note), 0, 0))).toBeUndefined();
  });

  it('records a multiline replacement with paired breaks, a blank paragraph and the original tail', () => {
    const bold = supportedSchema.mark('bold');
    const heading = supportedSchema.node('heading', null, supportedSchema.text('Overview'));
    const paragraph = supportedSchema.node('paragraph', { bookmarkId: 'original', align: 'center' }, [
      supportedSchema.text('Status: OLD. Keep the checklist.'), note
    ]);
    const doc = supportedSchema.node('doc', null, [heading, paragraph]);
    const start = heading.nodeSize + 1 + 'Status: '.length;
    const state = stateAt(doc, start, start + 3);
    const pasted = new Slice(Fragment.fromArray([
      supportedSchema.node('paragraph', null, supportedSchema.text('Boxed', [bold, revision])),
      supportedSchema.node('paragraph'),
      supportedSchema.node('paragraph', null, supportedSchema.text('Ready'))
    ]), 1, 1);
    const result = recordPastedTextTransaction(state, pasted)!;
    const [existingHeading, first, blank, last] = result.doc.content.content;
    const firstBoundary = first.attrs.insertedBreakAfter;
    const secondBoundary = blank.attrs.insertedBreakAfter;
    expect(existingHeading).toBe(heading);
    expect([first.textContent, blank.textContent, last.textContent])
      .toEqual(['Status: OLDBoxed', '', 'Ready. Keep the checklist.1']);
    expect(first.attrs.bookmarkId).toBe('original');
    expect([blank.attrs.bookmarkId, last.attrs.bookmarkId]).toEqual([null, null]);
    expect([first.attrs.align, blank.attrs.align, last.attrs.align]).toEqual(['center', 'center', 'center']);
    expect(blank.attrs.insertedBreakBefore).toEqual({ ...firstBoundary, ordinal: 0 });
    expect(last.attrs.insertedBreakBefore).toEqual({ ...firstBoundary, ordinal: 1 });
    expect(secondBoundary).toEqual(last.attrs.insertedBreakBefore);
    expect(first.firstChild?.text).toBe('Status: ');
    expect(first.child(1).marks[0].attrs.kind).toBe('deletion');
    expect(first.child(1).marks[0].attrs.id).not.toBe(firstBoundary.id);
    expect(first.lastChild?.marks.map((mark) => mark.type.name)).toEqual(['bold', 'trackedChange']);
    expect(first.lastChild?.marks[1]?.attrs.id).toBe(firstBoundary.id);
    expect(firstBoundary.id).not.toBe(revision.attrs.id);
    expect(last.firstChild?.marks[0].attrs.id).toBe(firstBoundary.id);
    expect(last.lastChild).toBe(note);
    expect(result.selection.$from.parent).toBe(last);
    expect(result.selection.$from.parentOffset).toBe('Ready'.length);
    expect(preservesInsertedParagraphBreaks(doc, result.doc)).toBe(true);
    const exported = editorDocToWordCoreBlocks(result.doc.toJSON());
    expect(exported[2]).toMatchObject({ type: 'Paragraph', value: { inlines: [
      { text: '', tracked_change: { id: firstBoundary.id, kind: { paragraph_break: { ordinal: 0, side: 'before' } } } },
      { text: '', tracked_change: { id: firstBoundary.id, kind: { paragraph_break: { ordinal: 1, side: 'after' } } } }
    ] } });

    let restored = result.doc;
    for (let index = result.steps.length - 1; index >= 0; index -= 1) {
      restored = result.steps[index].invert(result.docs[index]).apply(restored).doc!;
    }
    expect(restored.eq(doc)).toBe(true);
  });

  it('protects paired boundaries from unsupported edits and removes their identity from copies', () => {
    const node = supportedSchema.node('paragraph', null, supportedSchema.text('line'));
    const pasted = new Slice(Fragment.fromArray([node, node]), 1, 1);
    const base = body(supportedSchema.text('Before and after'));
    const pastedState = stateAt(base, 8).apply(recordPastedTextTransaction(stateAt(base, 8), pasted)!);
    const { doc } = pastedState;
    const before = doc.firstChild!;
    const after = doc.lastChild!;
    const afterStart = before.nodeSize + 1;

    const gap = (pos: number) => editorTopLevelInsertionIndex(
      { state: stateAt(doc, pos) } as Parameters<typeof editorTopLevelInsertionIndex>[0]
    );
    expect(gap(2)).toBeUndefined();
    expect(gap(afterStart + 1)).toBe(2);
    expect(recordPastedTextTransaction(pastedState, pasted)).toBeUndefined();
    expect(splitEditorTextblockTransaction(pastedState)).toBeUndefined();
    expect(joinAdjacentEditorTextblocksTransaction(stateAt(doc, afterStart), -1)).toBeUndefined();
    expect(setEditorBlockTypeTransaction(pastedState, 'heading', { level: 2 })).toBeUndefined();
    expect(setEditorParagraphFormatTransaction(pastedState, { align: 'center' })).toBeUndefined();
    expect(toggleEditorListTransaction(pastedState, 'bullet_list')).toBeUndefined();
    expect(insertPageBreakTransaction(pastedState)).toBeUndefined();
    const orphaned = supportedSchema.node('doc', null, after);
    const dropped = supportedSchema.node('doc', null, before.copy(before.content));
    const newRight = after.type.create({ ...after.attrs, align: 'right' }, after.content);
    const reformatted = supportedSchema.node('doc', null, [before, newRight]);
    expect(preservesInsertedParagraphBreaks(doc, orphaned)).toBe(false);
    expect(preservesInsertedParagraphBreaks(doc, dropped)).toBe(false);
    expect(preservesInsertedParagraphBreaks(doc, reformatted)).toBe(false);
    expect(preservesInsertedParagraphBreaks(doc, pastedState.tr.insertText('x').doc)).toBe(true);

    const copied = stripPastedTrackedChanges(new Slice(doc.content, 1, 1));
    expect(copied.content.firstChild?.attrs.insertedBreakAfter).toBeNull();
    expect(copied.content.lastChild?.attrs.insertedBreakBefore).toBeNull();
    expect(copied.content.firstChild?.lastChild?.marks).toEqual([]);
  });

  it('leaves headings, cross-paragraph selections and structured incoming slices unchanged', () => {
    const paragraph = supportedSchema.node('paragraph', null, supportedSchema.text('Body'));
    const heading = supportedSchema.node('heading', null, supportedSchema.text('Heading'));
    const list = supportedSchema.node('bullet_list', null, supportedSchema.node('list_item', null, paragraph));
    const multi = new Slice(Fragment.fromArray([paragraph, paragraph]), 1, 1);
    const doc = supportedSchema.node('doc', null, [heading, paragraph]);
    expect(recordPastedTextTransaction(stateAt(doc, 2), multi)).toBeUndefined();
    expect(recordPastedTextTransaction(stateAt(doc, 2, heading.nodeSize + 2), multi)).toBeUndefined();
    const state = stateAt(doc, heading.nodeSize + 2);
    expect(recordPastedTextTransaction(state, new Slice(Fragment.from(list), 2, 2))).toBeUndefined();
    expect(recordPastedTextTransaction(state, new Slice(Fragment.from(heading), 1, 1))).toBeUndefined();
  });

  it('refuses partial replacements and paste inside a pending deletion', () => {
    const deletion = supportedSchema.mark('trackedChange', { ...revision.attrs, kind: 'deletion' });
    const text = body(supportedSchema.text('Old', [deletion]), supportedSchema.text('e\u0301'), note);
    const paragraph = supportedSchema.node('paragraph', null, supportedSchema.text('New'));
    for (const lines of [[paragraph], [paragraph, paragraph]]) {
      const slice = new Slice(Fragment.fromArray(lines), 1, 1);
      expect(recordPastedTextTransaction(stateAt(text, 2), slice)).toBeUndefined();
      expect(recordPastedTextTransaction(stateAt(text, 1, 6), slice)).toBeUndefined();
      expect(recordPastedTextTransaction(stateAt(text, 5, 6), slice)).toBeUndefined();
      expect(recordPastedTextTransaction(stateAt(text, 4, 7), slice)).toBeUndefined();
      expect(recordPastedTextTransaction(stateAt(text, 4, 6), slice)).toBeDefined();
    }
  });

  it('gives a pasted copy of revised text a new insertion identity', () => {
    const deletion = supportedSchema.mark('trackedChange', { ...revision.attrs, id: 'chg-old-delete', kind: 'deletion' });
    const bold = supportedSchema.mark('bold');
    const source = body(supportedSchema.text('Old', [bold, revision]), supportedSchema.text(' edit', [deletion]));
    const state = stateAt(source, source.content.size - 1);
    const copy = new Slice(source.content, 1, 1);
    const paste = recordPastedTextTransaction(state, stripPastedTrackedChanges(copy))!;
    const [existingInsertion, existingDeletion, pastedBold, pastedPlain] = paste.doc.firstChild!.content.content;
    expect(existingInsertion.marks).toEqual([bold, revision]);
    expect(existingDeletion.marks).toEqual([deletion]);
    const newRevision = pastedPlain.marks[0];
    expect(newRevision.attrs.kind).toBe('insertion');
    expect([revision.attrs.id, deletion.attrs.id]).not.toContain(newRevision.attrs.id);
    expect(pastedBold.marks).toEqual([bold, newRevision]);
    expect(paste.doc.textContent).toBe('Old editOld edit');
  });

  it('removes revision marks from nested clipboard content while keeping links, comments, and notes', () => {
    const comment = supportedSchema.mark('comment', { id: 'cmt-imported' });
    const link = supportedSchema.mark('link', { href: 'https://example.test/guide' });
    const deletion = supportedSchema.mark('trackedChange', { ...revision.attrs, id: 'chg-old-delete', kind: 'deletion' });
    const marked = supportedSchema.text('Revised link', [link, comment, revision, deletion]);
    const paragraph = supportedSchema.node('paragraph', null, [marked, note]);
    const item = supportedSchema.node('list_item', null, paragraph);
    const list = supportedSchema.node('bullet_list', null, item);
    const copy = new Slice(Fragment.from(list), 2, 1);
    const cleaned = stripPastedTrackedChanges(copy);
    expect(cleaned.openStart).toBe(2);
    expect(cleaned.openEnd).toBe(1);
    const cleanParagraph = cleaned.content.firstChild!.firstChild!.firstChild!;
    expect(cleanParagraph.firstChild?.text).toBe(marked.text);
    expect(cleanParagraph.firstChild?.marks).toEqual([link, comment]);
    expect(cleanParagraph.lastChild).toBe(note);
    expect(paragraph.firstChild?.marks).toEqual([link, comment, revision, deletion]);
    expect(stripPastedTrackedChanges(cleaned)).toBe(cleaned);
  });

  it('removes an inherited deletion from new unrecorded text without changing its neighbors', () => {
    const bold = supportedSchema.mark('bold');
    const comment = supportedSchema.mark('comment', { id: 'cmt-imported' });
    const deletion = supportedSchema.mark('trackedChange', { ...revision.attrs, kind: 'deletion' });
    const doc = body(supportedSchema.text('old', [bold, comment, deletion]));
    const state = stateAt(doc, 2);
    const input = removeInheritedRevisionFromInput(state.tr.insertText('x', 2, 2), 2, 'x');
    const [before, inserted, after] = input.doc.firstChild!.content.content;
    expect([before.text, inserted.text, after.text]).toEqual(['o', 'x', 'ld']);
    expect(inserted.marks).toEqual([bold, comment]);
    expect(before.marks).toEqual([bold, comment, deletion]);
    expect(after.marks).toEqual([bold, comment, deletion]);
    expect(input.selection.from).toBe(3);

    const newline = insertEditorLineBreakTransaction(state)!;
    expect(newline.doc.firstChild?.child(1).text).toBe('\n');
    expect(newline.doc.firstChild?.child(1).marks).toEqual([bold, comment]);
  });

  it('keeps Smart Typing from replacing earlier pending text', () => {
    const settings = { typo_replacements: true, list_triggers: true };
    for (const before of ['teh', '-']) {
      const doc = body(supportedSchema.text(before, [revision]));
      const cursor = 1 + before.length;
      const state = stateAt(doc, cursor);
      expect(smartTypingInputTransaction(state, cursor, cursor, ' ', {
        capitalize_sentences: false, smart_quotes: false, smart_dashes: false, ...settings
      })).toBeUndefined();
    }
  });
});

describe('ordered list marker decorations', () => {
  function list(type: 'ordered_list' | 'bullet_list', levels: number[]) {
    return supportedSchema.node(type, null, levels.map((level) =>
      supportedSchema.node('list_item', { level }, supportedSchema.node('paragraph', null, supportedSchema.text('Item')))
    ));
  }

  it('updates independent ordered markers after indentation and keeps adjacent lists separate', () => {
    const first = list('ordered_list', [1, 2, 2, 1, 2]);
    const second = list('ordered_list', [1, 2]);
    const bullets = list('bullet_list', [1, 2, 2, 1, 2]);
    const doc = supportedSchema.node('doc', null, [first, second, bullets]);
    const state = EditorState.create({ doc, plugins: [orderedListMarkerPlugin] });
    const itemSize = first.child(0).nodeSize;
    const marker = (listStart: number, itemIndex: number, value: string) => {
      const from = listStart + 1 + itemIndex * itemSize;
      return Decoration.node(from, from + itemSize, { value });
    };
    const markers = orderedListMarkerPlugin.getState(state);

    expect(markers?.find()).toEqual([
      marker(0, 1, '1'), marker(0, 3, '2'), marker(0, 4, '1'), marker(first.nodeSize, 1, '1')
    ]);

    const selection = TextSelection.create(doc, 3 + 2 * itemSize);
    const moved = state.apply(state.tr.setSelection(selection));
    expect(orderedListMarkerPlugin.getState(moved)).toBe(markers);

    const edit = adjustSelectedListLevelTransaction(moved, 1);
    expect(edit).toBeDefined();
    const edited = moved.apply(edit!);
    expect(orderedListMarkerPlugin.getState(edited)?.find()).toEqual([
      marker(0, 1, '1'), marker(0, 2, '1'), marker(0, 4, '1'), marker(first.nodeSize, 1, '1')
    ]);
    expect(edited.doc.child(0).child(2).attrs).toEqual({ level: 3 });
    expect(edited.doc.textContent).toBe(doc.textContent);
  });
});

describe('recordComposedTextTransaction', () => {
  function initialState(text: string, from: number, to = from) {
    const doc = supportedSchema.node('doc', null, [supportedSchema.node('paragraph', null, [supportedSchema.text(text)])]);
    return EditorState.create({ doc, selection: TextSelection.create(doc, from, to) });
  }

  it('records only the committed word when provisional candidates changed', () => {
    const before = initialState('Known ', 7);
    const firstCandidate = before.apply(before.tr.insertText('に', 7));
    const composed = firstCandidate.tr.insertText('日本語', 7, 8).doc;
    const commit = recordComposedTextTransaction(before, composed);

    expect(commit?.doc.textContent).toBe('Known 日本語');
    const inserted = commit?.doc.firstChild?.lastChild;
    expect(inserted?.text).toBe('日本語');
    expect(inserted?.marks.map((mark) => mark.attrs.kind)).toEqual(['insertion']);
    expect(commit?.selection.head).toBe(10);
  });

  it('records the actual pre-composition text as a deletion when replacing it', () => {
    const before = initialState('Known old text', 7, 10);
    const composed = before.tr.insertText('新', 7, 10).doc;
    const commit = recordComposedTextTransaction(before, composed);

    expect(commit?.doc.textContent).toBe('Known old新 text');
    expect(commit?.doc.firstChild?.child(1).marks.map((mark) => mark.attrs.kind)).toEqual(['deletion']);
    expect(commit?.doc.firstChild?.child(2).marks.map((mark) => mark.attrs.kind)).toEqual(['insertion']);
  });

  it('matches edits to surrounding text and skips canceled compositions', () => {
    const before = initialState('cafe', 5);
    const composed = before.tr.insertText('é', 4, 5).doc;
    const commit = recordComposedTextTransaction(before, composed);

    expect(commit?.doc.textContent).toBe('cafeé');
    expect(commit?.doc.firstChild?.child(1).text).toBe('e');
    expect(commit?.doc.firstChild?.child(1).marks.map((mark) => mark.attrs.kind)).toEqual(['deletion']);
    expect(recordComposedTextTransaction(before, before.doc)).toBeUndefined();
  });

  it('keeps complete Unicode characters when the surrounding-text diff shares a surrogate', () => {
    const before = initialState('A😀B', 4);
    const composed = before.tr.insertText('😁', 2, 4).doc;
    const commit = recordComposedTextTransaction(before, composed);

    expect(commit?.doc.textContent).toBe('A😀😁B');
    expect(commit?.doc.firstChild?.child(1).text).toBe('😀');
    expect(commit?.doc.firstChild?.child(2).text).toBe('😁');
  });
});

describe('findEditorDocMatches', () => {
  it('replaces only the matched original characters after a lowercase expansion', () => {
    const doc = supportedSchema.node('doc', null, [
      supportedSchema.node('paragraph', null, [supportedSchema.text('İa😀a')]),
      supportedSchema.node('paragraph', null, [supportedSchema.text('a')])
    ]);
    const view = editingView(EditorState.create({ doc }));
    const ranges = findEditorDocMatches(doc, 'a');

    expect(ranges.map(({ from, to }) => doc.textBetween(from, to))).toEqual(['a', 'a', 'a']);
    expect(replaceAllEditorText(view.asEditorView, ranges, 'X')).toBe(true);
    expect(editorDocPlainText(view.state.doc)).toBe('İX😀X\nX');
  });

  it('does not replace a range that crosses an inline note reference', () => {
    const doc = supportedSchema.node('doc', null, [
      supportedSchema.node('paragraph', null, [
        supportedSchema.text('ab'),
        supportedSchema.node('note_reference', { id: 'note-one', kind: 'footnote', label: '1' }),
        supportedSchema.text('cd')
      ])
    ]);

    expect(findEditorDocMatches(doc, 'b c')).toEqual([]);
    expect(findEditorDocMatches(doc, 'bc')).toEqual([]);
    expect(findEditorDocMatches(doc, 'cd').map(({ from, to }) => doc.textBetween(from, to))).toEqual(['cd']);
  });
  it('does not match across paragraph boundaries', () => {
    const doc = supportedSchema.nodeFromJSON({
      type: 'doc',
      content: [
        { type: 'paragraph', attrs: { style: 'body' }, content: [{ type: 'text', text: 'ab' }] },
        { type: 'paragraph', attrs: { style: 'body' }, content: [{ type: 'text', text: 'cd' }] }
      ]
    });

    expect(findEditorDocMatches(doc, 'bc')).toEqual([]);
  });

  it('matches within one paragraph even when marks split text nodes', () => {
    const doc = supportedSchema.nodeFromJSON({
      type: 'doc',
      content: [
        {
          type: 'paragraph',
          attrs: { style: 'body' },
          content: [
            { type: 'text', text: 'ab' },
            { type: 'text', text: 'cd', marks: [{ type: 'bold' }] }
          ]
        }
      ]
    });

    const matches = findEditorDocMatches(doc, 'bc');

    expect(matches).toHaveLength(1);
    expect(matches[0].length).toBe(2);
    expect(matches[0].to).toBeGreaterThan(matches[0].from);
  });

  it('applies marks to a fallback text selection when toolbar focus collapses the live selection', () => {
    const doc = supportedSchema.nodeFromJSON({
      type: 'doc',
      content: [
        {
          type: 'paragraph',
          attrs: { style: 'body' },
          content: [{ type: 'text', text: 'Hello world' }]
        }
      ]
    });
    const state = EditorState.create({ doc });

    const transaction = toggleEditorMarkTransaction(state, 'bold', {
      from: 1,
      to: 6,
      empty: false
    });

    expect(transaction).toBeDefined();
    const nextState = state.apply(transaction!);
    const firstText = nextState.doc.firstChild?.firstChild;
    expect(firstText?.marks.map((mark) => mark.type.name)).toEqual(['bold']);
    expect(firstText?.text).toBe('Hello');
  });

  it('inserts footnote reference atoms at a fallback cursor without replacing selected text', () => {
    const doc = supportedSchema.nodeFromJSON({
      type: 'doc',
      content: [
        {
          type: 'paragraph',
          attrs: { style: 'body' },
          content: [{ type: 'text', text: 'Claim text' }]
        }
      ]
    });
    const state = EditorState.create({ doc });

    const transaction = insertEditorNoteReferenceTransaction(state, 'note-source', 'footnote', '1', {
      from: 1,
      to: 6,
      empty: false
    });

    expect(transaction).toBeDefined();
    const nextState = state.apply(transaction!);
    expect(nextState.doc.toJSON()).toMatchObject({
      type: 'doc',
      content: [
        {
          type: 'paragraph',
          attrs: { style: 'body' },
          content: [
            { type: 'text', text: 'Claim' },
            { type: 'note_reference', attrs: { id: 'note-source', kind: 'footnote', label: '1' } },
            { type: 'text', text: ' text' }
          ]
        }
      ]
    });
  });

  it('removes failed note reference atoms without leaving citation text behind', () => {
    const doc = supportedSchema.nodeFromJSON({
      type: 'doc',
      content: [
        {
          type: 'paragraph',
          attrs: { style: 'body' },
          content: [
            { type: 'text', text: 'Claim' },
            { type: 'note_reference', attrs: { id: 'note-source', kind: 'footnote', label: '1' } },
            { type: 'text', text: ' text' }
          ]
        }
      ]
    });
    const state = EditorState.create({ doc });

    const transaction = removeEditorNoteReferenceTransaction(state, 'note-source');

    expect(transaction).toBeDefined();
    const nextState = state.apply(transaction!);
    expect(nextState.doc.toJSON()).toMatchObject({
      type: 'doc',
      content: [
        {
          type: 'paragraph',
          attrs: { style: 'body' },
          content: [{ type: 'text', text: 'Claim text' }]
        }
      ]
    });
  });

  it('changes the selected block type from a fallback toolbar selection', () => {
    const doc = supportedSchema.nodeFromJSON({
      type: 'doc',
      content: [
        {
          type: 'paragraph',
          attrs: { style: 'body' },
          content: [{ type: 'text', text: 'Heading text' }]
        }
      ]
    });
    const selectedState = EditorState.create({ doc }).apply(
      EditorState.create({ doc }).tr.setSelection(TextSelection.create(doc, 1, 8))
    );
    const collapsedState = selectedState.apply(
      selectedState.tr.setSelection(TextSelection.create(selectedState.doc, 1, 1))
    );

    const transaction = setEditorBlockTypeTransaction(collapsedState, 'heading', { level: 1 }, {
      from: 1,
      to: 8,
      empty: false
    });

    expect(transaction).toBeDefined();
    const nextState = collapsedState.apply(transaction!);
    expect(nextState.doc.firstChild?.type.name).toBe('heading');
    expect(nextState.doc.firstChild?.attrs.level).toBe(1);
  });

  it('restores a toolbar selection before applying editor commands', () => {
    const doc = supportedSchema.nodeFromJSON({
      type: 'doc',
      content: [
        {
          type: 'paragraph',
          attrs: { style: 'body' },
          content: [{ type: 'text', text: 'Hello world' }]
        }
      ]
    });
    let state = EditorState.create({ doc });
    const view = {
      state,
      dispatch(transaction: Transaction) {
        state = state.apply(transaction);
        this.state = state;
      }
    };

    const restored = restoreEditorSelection(view as unknown as Parameters<typeof restoreEditorSelection>[0], {
      from: 1,
      to: 6,
      empty: false
    });

    expect(restored).toBe(true);
    expect(view.state.selection.empty).toBe(false);
    expect(view.state.selection.from).toBe(1);
    expect(view.state.selection.to).toBe(6);
  });

  it('toggles a mark through the toolbar command path with a fallback selection', () => {
    const doc = supportedSchema.nodeFromJSON({
      type: 'doc',
      content: [
        {
          type: 'paragraph',
          attrs: { style: 'body' },
          content: [{ type: 'text', text: 'Hello world' }]
        }
      ]
    });
    let state = EditorState.create({ doc });
    const view = {
      state,
      dispatch(transaction: Transaction) {
        state = state.apply(transaction);
        this.state = state;
      },
      focus() {}
    };

    const changed = toggleEditorMark(view as unknown as Parameters<typeof toggleEditorMark>[0], 'bold', {
      from: 1,
      to: 6,
      empty: false
    });

    expect(changed).toBe(true);
    expect(view.state.doc.firstChild?.firstChild?.marks.map((mark) => mark.type.name)).toEqual(['bold']);
  });

  it('toggles each toolbar inline mark on a saved text selection after focus collapses', () => {
    const marks: Array<Parameters<typeof toggleEditorMark>[1]> = [
      'bold',
      'italic',
      'underline',
      'superscript',
      'subscript'
    ];

    for (const mark of marks) {
      const doc = supportedSchema.nodeFromJSON({
        type: 'doc',
        content: [
          {
            type: 'paragraph',
            attrs: { style: 'body' },
            content: [{ type: 'text', text: 'Hello world' }]
          }
        ]
      });
      let state = EditorState.create({ doc });
      state = state.apply(state.tr.setSelection(TextSelection.create(doc, 1)));
      const view = {
        state,
        dispatch(transaction: Transaction) {
          state = state.apply(transaction);
          this.state = state;
        },
        focus() {}
      };

      const changed = toggleEditorMark(view as unknown as Parameters<typeof toggleEditorMark>[0], mark, {
        from: 1,
        to: 6,
        empty: false
      });

      expect(changed, mark).toBe(true);
      const markedText = view.state.doc.firstChild?.firstChild;
      expect(markedText?.text, mark).toBe('Hello');
      expect(markedText?.marks.map((appliedMark) => appliedMark.type.name), mark).toContain(mark);
    }
  });

  it('changes block type through the toolbar command path with a fallback selection', () => {
    const doc = supportedSchema.nodeFromJSON({
      type: 'doc',
      content: [
        {
          type: 'paragraph',
          attrs: { style: 'body' },
          content: [{ type: 'text', text: 'Heading text' }]
        }
      ]
    });
    let state = EditorState.create({ doc });
    const view = {
      state,
      dispatch(transaction: Transaction) {
        state = state.apply(transaction);
        this.state = state;
      },
      focus() {}
    };

    const changed = setEditorBlockType(
      view as unknown as Parameters<typeof setEditorBlockType>[0],
      'heading',
      { level: 1 },
      {
        from: 1,
        to: 8,
        empty: false
      }
    );

    expect(changed).toBe(true);
    expect(view.state.doc.firstChild?.type.name).toBe('heading');
    expect(view.state.doc.firstChild?.attrs.level).toBe(1);
  });

  it('applies toolbar block commands to a saved block selection after focus collapses', () => {
    const commands: Array<{
      label: string;
      initialBlock: Record<string, unknown>;
      blockName: Parameters<typeof setEditorBlockType>[1];
      attrs: Parameters<typeof setEditorBlockType>[2];
      expectedType: string;
      expectedAttrs: Record<string, unknown>;
    }> = [
      {
        label: 'paragraph',
        initialBlock: {
          type: 'heading',
          attrs: { level: 1 },
          content: [{ type: 'text', text: 'Heading text' }]
        },
        blockName: 'paragraph',
        attrs: { style: 'body' },
        expectedType: 'paragraph',
        expectedAttrs: { style: 'body' }
      },
      {
        label: 'heading 1',
        initialBlock: {
          type: 'paragraph',
          attrs: { style: 'body' },
          content: [{ type: 'text', text: 'Heading text' }]
        },
        blockName: 'heading',
        attrs: { level: 1 },
        expectedType: 'heading',
        expectedAttrs: { level: 1 }
      },
      {
        label: 'heading 2',
        initialBlock: {
          type: 'paragraph',
          attrs: { style: 'body' },
          content: [{ type: 'text', text: 'Heading text' }]
        },
        blockName: 'heading',
        attrs: { level: 2 },
        expectedType: 'heading',
        expectedAttrs: { level: 2 }
      },
      {
        label: 'heading 3',
        initialBlock: {
          type: 'paragraph',
          attrs: { style: 'body' },
          content: [{ type: 'text', text: 'Heading text' }]
        },
        blockName: 'heading',
        attrs: { level: 3 },
        expectedType: 'heading',
        expectedAttrs: { level: 3 }
      }
    ];

    for (const command of commands) {
      const doc = supportedSchema.nodeFromJSON({
        type: 'doc',
        content: [command.initialBlock]
      });
      let state = EditorState.create({ doc });
      state = state.apply(state.tr.setSelection(TextSelection.create(doc, 1)));
      const view = {
        state,
        dispatch(transaction: Transaction) {
          state = state.apply(transaction);
          this.state = state;
        },
        focus() {}
      };

      const changed = setEditorBlockType(
        view as unknown as Parameters<typeof setEditorBlockType>[0],
        command.blockName,
        command.attrs,
        {
          from: 1,
          to: 8,
          empty: false
        }
      );

      expect(changed, command.label).toBe(true);
      expect(view.state.doc.firstChild?.type.name, command.label).toBe(command.expectedType);
      expect(view.state.doc.firstChild?.attrs, command.label).toMatchObject(command.expectedAttrs);
    }
  });

  it('applies direct text style to the selected text', () => {
    const doc = supportedSchema.nodeFromJSON({
      type: 'doc',
      content: [
        {
          type: 'paragraph',
          attrs: { style: 'body' },
          content: [{ type: 'text', text: 'Hello world' }]
        }
      ]
    });
    const state = EditorState.create({ doc });

    const transaction = setEditorTextStyleTransaction(
      state,
      { fontFamily: 'serif', fontSizePt: 14, textColor: '#1f2937' },
      { from: 1, to: 6, empty: false }
    );

    expect(transaction).toBeDefined();
    const nextState = state.apply(transaction!);
    expect(nextState.doc.firstChild?.firstChild?.marks[0].type.name).toBe('textStyle');
    expect(nextState.doc.firstChild?.firstChild?.marks[0].attrs.fontFamily).toBe('serif');
  });

  it('applies and removes safe link marks on a selected range', () => {
    const doc = supportedSchema.nodeFromJSON({
      type: 'doc',
      content: [
        {
          type: 'paragraph',
          attrs: { style: 'body' },
          content: [{ type: 'text', text: 'Visit example' }]
        }
      ]
    });
    const state = EditorState.create({ doc });

    const linked = setEditorLinkTransaction(state, 'https://example.invalid', { from: 1, to: 6, empty: false });
    expect(linked).toBeDefined();
    let nextState = state.apply(linked!);
    expect(nextState.doc.firstChild?.firstChild?.marks[0].type.name).toBe('link');
    expect(nextState.doc.firstChild?.firstChild?.marks[0].attrs.href).toBe('https://example.invalid');

    const removed = removeEditorLinkTransaction(nextState, { from: 1, to: 6, empty: false });
    expect(removed).toBeDefined();
    nextState = nextState.apply(removed!);
    expect(nextState.doc.firstChild?.firstChild?.marks).toEqual([]);
  });

  it('adds a comment mark only to non-empty selected text', () => {
    const doc = supportedSchema.nodeFromJSON({
      type: 'doc',
      content: [
        {
          type: 'paragraph',
          attrs: { style: 'body' },
          content: [{ type: 'text', text: 'Comment this text' }]
        }
      ]
    });
    const state = EditorState.create({ doc });

    const transaction = addEditorCommentTransaction(state, 'cmt-abc123', {
      from: 1,
      to: 8,
      empty: false
    });

    expect(transaction).toBeDefined();
    const nextState = state.apply(transaction!);
    expect(nextState.doc.firstChild?.firstChild?.marks.map((mark) => mark.type.name)).toContain('comment');
    expect(nextState.doc.firstChild?.firstChild?.marks.find((mark) => mark.type.name === 'comment')?.attrs.id).toBe(
      'cmt-abc123'
    );
    expect(selectedEditorText({ state: nextState } as Parameters<typeof selectedEditorText>[0], {
      from: 1,
      to: 8,
      empty: false
    })).toBe('Comment');
    expect(addEditorCommentTransaction(state, 'cmt-abc123', { from: 1, to: 1, empty: true })).toBeUndefined();
    expect(addEditorCommentTransaction(state, '../bad', { from: 1, to: 8, empty: false })).toBeUndefined();
  });

  it('keeps overlapping comment marks from editor operations', () => {
    const doc = supportedSchema.nodeFromJSON({
      type: 'doc',
      content: [
        {
          type: 'paragraph',
          attrs: { style: 'body' },
          content: [{ type: 'text', text: 'abcdef' }]
        }
      ]
    });
    let state = EditorState.create({ doc });

    const first = addEditorCommentTransaction(state, 'cmt-first', { from: 1, to: 5, empty: false });
    expect(first).toBeDefined();
    state = state.apply(first!);

    state = state.apply(state.tr.setSelection(TextSelection.create(state.doc, 3, 7)));
    const second = addEditorCommentTransaction(state, 'cmt-second');
    expect(second).toBeDefined();
    state = state.apply(second!);

    const segments: Array<{ text: string | undefined; commentIds: string[] }> = [];
    state.doc.descendants((node) => {
      if (node.isText) {
        segments.push({
          text: node.text,
          commentIds: node.marks
            .filter((mark) => mark.type.name === 'comment')
            .map((mark) => String(mark.attrs.id))
            .sort()
        });
      }
      return true;
    });
    expect(segments).toEqual([
      { text: 'ab', commentIds: ['cmt-first'] },
      { text: 'cd', commentIds: ['cmt-first', 'cmt-second'] },
      { text: 'ef', commentIds: ['cmt-second'] }
    ]);
  });

  it('removes all anchors for a deleted comment id', () => {
    const doc = supportedSchema.nodeFromJSON({
      type: 'doc',
      content: [
        {
          type: 'paragraph',
          attrs: { style: 'body' },
          content: [
            { type: 'text', text: 'One', marks: [{ type: 'comment', attrs: { id: 'cmt-remove' } }] },
            { type: 'text', text: ' two', marks: [{ type: 'comment', attrs: { id: 'cmt-keep' } }] }
          ]
        }
      ]
    });
    const state = EditorState.create({ doc });

    const transaction = removeEditorCommentTransaction(state, 'cmt-remove');

    expect(transaction).toBeDefined();
    const nextState = state.apply(transaction!);
    expect(nextState.doc.firstChild?.child(0).marks).toEqual([]);
    expect(nextState.doc.firstChild?.child(1).marks[0].attrs.id).toBe('cmt-keep');
  });

  it('removes only the requested comment mark from overlapping anchors', () => {
    const doc = supportedSchema.nodeFromJSON({
      type: 'doc',
      content: [
        {
          type: 'paragraph',
          attrs: { style: 'body' },
          content: [
            {
              type: 'text',
              text: 'Shared',
              marks: [
                { type: 'comment', attrs: { id: 'cmt-remove' } },
                { type: 'comment', attrs: { id: 'cmt-keep' } }
              ]
            }
          ]
        }
      ]
    });
    const state = EditorState.create({ doc });

    const transaction = removeEditorCommentTransaction(state, 'cmt-remove');

    expect(transaction).toBeDefined();
    const nextState = state.apply(transaction!);
    expect(nextState.doc.firstChild?.firstChild?.marks.map((mark) => mark.attrs.id)).toEqual(['cmt-keep']);
  });

  it('records inserted text with a tracked insertion mark', () => {
    const doc = supportedSchema.nodeFromJSON({
      type: 'doc',
      content: [{ type: 'paragraph', attrs: { style: 'body' } }]
    });
    const state = EditorState.create({ doc });

    const transaction = recordTextInsertionTransaction(state, 'Hello', { from: 1, to: 1, empty: true });

    expect(transaction).toBeDefined();
    const nextState = state.apply(transaction!);
    const firstText = nextState.doc.firstChild?.firstChild;
    expect(firstText?.text).toBe('Hello');
    const tracked = firstText?.marks.find((mark) => mark.type.name === 'trackedChange');
    expect(tracked?.attrs.kind).toBe('insertion');
    expect(tracked?.attrs.author).toBe('Local User');
    expect(String(tracked?.attrs.id)).toMatch(/^chg-[A-Za-z0-9_-]+$/);
  });

  it('marks selected text as a tracked deletion instead of removing it', () => {
    const doc = supportedSchema.nodeFromJSON({
      type: 'doc',
      content: [
        {
          type: 'paragraph',
          attrs: { style: 'body' },
          content: [{ type: 'text', text: 'Keep this text' }]
        }
      ]
    });
    const state = EditorState.create({ doc }).apply(
      EditorState.create({ doc }).tr.setSelection(TextSelection.create(doc, 6, 10))
    );

    const transaction = recordSelectedDeletionTransaction(state);

    expect(transaction).toBeDefined();
    const nextState = state.apply(transaction!);
    expect(nextState.doc.textContent).toBe('Keep this text');
    const changed = nextState.doc.firstChild?.child(1);
    expect(changed?.text).toBe('this');
    const tracked = changed?.marks.find((mark) => mark.type.name === 'trackedChange');
    expect(tracked?.attrs.kind).toBe('deletion');
  });

  it('records whitespace-only selected text as a tracked deletion', () => {
    const doc = supportedSchema.nodeFromJSON({
      type: 'doc',
      content: [
        {
          type: 'paragraph',
          attrs: { style: 'body' },
          content: [{ type: 'text', text: 'Keep  text' }]
        }
      ]
    });
    const state = EditorState.create({ doc }).apply(
      EditorState.create({ doc }).tr.setSelection(TextSelection.create(doc, 5, 7))
    );

    const transaction = recordSelectedDeletionTransaction(state);

    expect(transaction).toBeDefined();
    const nextState = state.apply(transaction!);
    expect(nextState.doc.textContent).toBe('Keep  text');
    const changed = nextState.doc.firstChild?.child(1);
    expect(changed?.text).toBe('  ');
    expect(changed?.marks.find((mark) => mark.type.name === 'trackedChange')?.attrs.kind).toBe('deletion');
  });

  it('keeps replacement text after the tracked deleted selection', () => {
    const doc = supportedSchema.nodeFromJSON({
      type: 'doc',
      content: [
        {
          type: 'paragraph',
          attrs: { style: 'body' },
          content: [{ type: 'text', text: 'Keep old text' }]
        }
      ]
    });
    const state = EditorState.create({ doc }).apply(
      EditorState.create({ doc }).tr.setSelection(TextSelection.create(doc, 6, 9))
    );

    const transaction = recordTextInsertionTransaction(state, 'new');

    expect(transaction).toBeDefined();
    const nextState = state.apply(transaction!);
    expect(nextState.doc.textContent).toBe('Keep oldnew text');
    const deleted = nextState.doc.firstChild?.child(1);
    const inserted = nextState.doc.firstChild?.child(2);
    expect(deleted?.text).toBe('old');
    expect(deleted?.marks.find((mark) => mark.type.name === 'trackedChange')?.attrs.kind).toBe('deletion');
    expect(inserted?.text).toBe('new');
    expect(inserted?.marks.find((mark) => mark.type.name === 'trackedChange')?.attrs.kind).toBe('insertion');
  });

  it('applies smart typing replacements only through typed-input transactions', () => {
    const doc = supportedSchema.nodeFromJSON({
      type: 'doc',
      content: [{ type: 'paragraph', attrs: { style: 'body' }, content: [{ type: 'text', text: 'teh' }] }]
    });
    const state = EditorState.create({ doc }).apply(
      EditorState.create({ doc }).tr.setSelection(TextSelection.create(doc, 4))
    );

    const transaction = smartTypingInputTransaction(state, 4, 4, ' ', {
      capitalize_sentences: false,
      smart_quotes: false,
      smart_dashes: false,
      typo_replacements: true,
      list_triggers: false
    });

    expect(transaction).toBeDefined();
    expect(state.apply(transaction!).doc.textContent).toBe('the ');
  });

  it('converts a start-of-paragraph dash trigger into an empty bullet list item', () => {
    const doc = supportedSchema.nodeFromJSON({
      type: 'doc',
      content: [{ type: 'paragraph', attrs: { style: 'body' }, content: [{ type: 'text', text: '-' }] }]
    });
    const state = EditorState.create({ doc }).apply(
      EditorState.create({ doc }).tr.setSelection(TextSelection.create(doc, 2))
    );

    const transaction = smartTypingInputTransaction(state, 2, 2, ' ', {
      capitalize_sentences: false,
      smart_quotes: false,
      smart_dashes: false,
      typo_replacements: false,
      list_triggers: true
    });

    expect(transaction).toBeDefined();
    const nextState = state.apply(transaction!);
    expect(nextState.doc.firstChild?.type.name).toBe('bullet_list');
    expect(nextState.doc.textContent).toBe('');
  });

  it('does not apply smart dash replacement inside a URL token', () => {
    const text = 'https://example.invalid/path-';
    const doc = supportedSchema.nodeFromJSON({
      type: 'doc',
      content: [{ type: 'paragraph', attrs: { style: 'body' }, content: [{ type: 'text', text }] }]
    });
    const cursor = 1 + text.length;
    const state = EditorState.create({ doc }).apply(
      EditorState.create({ doc }).tr.setSelection(TextSelection.create(doc, cursor))
    );

    expect(
      smartTypingInputTransaction(state, cursor, cursor, '-', {
        capitalize_sentences: false,
        smart_quotes: false,
        smart_dashes: true,
        typo_replacements: false,
        list_triggers: false
      })
    ).toBeUndefined();
  });

  it('does not apply smart typing inside bare-domain URL-like tokens', () => {
    const text = 'example.invalid/teh';
    const doc = supportedSchema.nodeFromJSON({
      type: 'doc',
      content: [{ type: 'paragraph', attrs: { style: 'body' }, content: [{ type: 'text', text }] }]
    });
    const cursor = 1 + text.length;
    const state = EditorState.create({ doc }).apply(
      EditorState.create({ doc }).tr.setSelection(TextSelection.create(doc, cursor))
    );

    expect(
      smartTypingInputTransaction(state, cursor, cursor, ' ', {
        capitalize_sentences: false,
        smart_quotes: false,
        smart_dashes: false,
        typo_replacements: true,
        list_triggers: false
      })
    ).toBeUndefined();
  });

  it('keeps multiline pasted text out of smart typing corrections', () => {
    const doc = supportedSchema.nodeFromJSON({
      type: 'doc',
      content: [{ type: 'paragraph', attrs: { style: 'body' } }]
    });
    const state = EditorState.create({ doc });

    const transaction = pastePlainTextAsBlocksTransaction(state, 'teh\nadress');

    expect(transaction).toBeDefined();
    const nextState = state.apply(transaction!);
    expect(nextState.doc.child(0).textContent).toBe('teh');
    expect(nextState.doc.child(1).textContent).toBe('adress');
  });

  it('rejects unsafe link marks from toolbar transactions', () => {
    const doc = supportedSchema.nodeFromJSON({
      type: 'doc',
      content: [{ type: 'paragraph', attrs: { style: 'body' }, content: [{ type: 'text', text: 'Unsafe' }] }]
    });
    const state = EditorState.create({ doc });

    expect(setEditorLinkTransaction(state, 'javascript:alert(1)', { from: 1, to: 7, empty: false })).toBeUndefined();
  });

  it('applies and removes a bookmark id on the selected text block', () => {
    const doc = supportedSchema.nodeFromJSON({
      type: 'doc',
      content: [{ type: 'paragraph', attrs: { style: 'body' }, content: [{ type: 'text', text: 'Target' }] }]
    });
    const state = EditorState.create({ doc });

    const added = setEditorBlockBookmarkTransaction(state, 'bm-target', { from: 1, to: 3, empty: false });
    expect(added).toBeDefined();
    let nextState = state.apply(added!);
    expect(nextState.doc.firstChild?.attrs.bookmarkId).toBe('bm-target');

    const removed = removeEditorBlockBookmarkTransaction(nextState, { from: 1, to: 3, empty: false });
    expect(removed).toBeDefined();
    nextState = nextState.apply(removed!);
    expect(nextState.doc.firstChild?.attrs.bookmarkId).toBeNull();
  });

  it('preserves a bookmark id when changing paragraph to heading', () => {
    const doc = supportedSchema.nodeFromJSON({
      type: 'doc',
      content: [
        {
          type: 'paragraph',
          attrs: { style: 'body', bookmarkId: 'bm-existing' },
          content: [{ type: 'text', text: 'Heading text' }]
        }
      ]
    });
    const state = EditorState.create({ doc });

    const transaction = setEditorBlockTypeTransaction(state, 'heading', { level: 2 }, { from: 1, to: 8, empty: false });
    expect(transaction).toBeDefined();
    const nextState = state.apply(transaction!);

    expect(nextState.doc.firstChild?.type.name).toBe('heading');
    expect(nextState.doc.firstChild?.attrs.bookmarkId).toBe('bm-existing');
  });

  it('edits an existing link when the cursor is inside linked text', () => {
    const doc = supportedSchema.nodeFromJSON({
      type: 'doc',
      content: [
        {
          type: 'paragraph',
          attrs: { style: 'body' },
          content: [
            {
              type: 'text',
              text: 'Linked',
              marks: [{ type: 'link', attrs: { href: 'https://old.example.invalid' } }]
            }
          ]
        }
      ]
    });
    const state = EditorState.create({ doc }).apply(
      EditorState.create({ doc }).tr.setSelection(TextSelection.create(doc, 3))
    );

    const transaction = setEditorLinkTransaction(state, 'https://new.example.invalid');
    expect(transaction).toBeDefined();
    const nextState = state.apply(transaction!);

    expect(nextState.doc.firstChild?.firstChild?.marks[0].attrs.href).toBe('https://new.example.invalid');
  });

  it('does not treat a cursor immediately before a link as inside the link', () => {
    const doc = supportedSchema.nodeFromJSON({
      type: 'doc',
      content: [
        {
          type: 'paragraph',
          attrs: { style: 'body' },
          content: [
            { type: 'text', text: 'Intro ' },
            {
              type: 'text',
              text: 'Linked',
              marks: [{ type: 'link', attrs: { href: 'https://old.example.invalid' } }]
            }
          ]
        }
      ]
    });
    const beforeLink = 1 + 'Intro '.length;
    const state = EditorState.create({ doc }).apply(
      EditorState.create({ doc }).tr.setSelection(TextSelection.create(doc, beforeLink))
    );

    expect(editorStateSelectionFormatting(state).linkHref).toBeNull();
    expect(removeEditorLinkTransaction(state)).toBeUndefined();

    const transaction = setEditorLinkTransaction(state, 'https://new.example.invalid');
    expect(transaction).toBeDefined();
    const nextState = state.apply(transaction!);
    expect(nextState.doc.firstChild?.child(1).marks[0].attrs.href).toBe('https://old.example.invalid');
  });

  it('does not treat a cursor immediately after a link as inside the link', () => {
    const doc = supportedSchema.nodeFromJSON({
      type: 'doc',
      content: [
        {
          type: 'paragraph',
          attrs: { style: 'body' },
          content: [
            {
              type: 'text',
              text: 'Linked',
              marks: [{ type: 'link', attrs: { href: 'https://old.example.invalid' } }]
            },
            { type: 'text', text: ' plain' }
          ]
        }
      ]
    });
    const afterLink = 1 + 'Linked'.length;
    const state = EditorState.create({ doc }).apply(
      EditorState.create({ doc }).tr.setSelection(TextSelection.create(doc, afterLink))
    );

    expect(editorStateSelectionFormatting(state).linkHref).toBeNull();
    expect(removeEditorLinkTransaction(state)).toBeUndefined();

    const transaction = setEditorLinkTransaction(state, 'https://new.example.invalid');
    expect(transaction).toBeDefined();
    const nextState = state.apply(transaction!);
    expect(nextState.doc.firstChild?.firstChild?.marks[0].attrs.href).toBe('https://old.example.invalid');
  });

  it('detects active link formatting from the selected text', () => {
    const doc = supportedSchema.nodeFromJSON({
      type: 'doc',
      content: [
        {
          type: 'paragraph',
          attrs: { style: 'body' },
          content: [
            {
              type: 'text',
              text: 'Linked',
              marks: [{ type: 'link', attrs: { href: 'mailto:test@example.invalid' } }]
            }
          ]
        }
      ]
    });
    const state = EditorState.create({ doc }).apply(
      EditorState.create({ doc }).tr.setSelection(TextSelection.create(doc, 2, 5))
    );

    expect(editorStateSelectionFormatting(state).linkHref).toBe('mailto:test@example.invalid');
  });

  it('does not report adjacent links as active for plain selected text', () => {
    const doc = supportedSchema.nodeFromJSON({
      type: 'doc',
      content: [
        {
          type: 'paragraph',
          attrs: { style: 'body' },
          content: [
            {
              type: 'text',
              text: 'Linked',
              marks: [{ type: 'link', attrs: { href: 'https://example.invalid' } }]
            },
            { type: 'text', text: ' plain' }
          ]
        }
      ]
    });
    const plainStart = 1 + 'Linked '.length;
    const state = EditorState.create({ doc }).apply(
      EditorState.create({ doc }).tr.setSelection(TextSelection.create(doc, plainStart, plainStart + 5))
    );

    expect(editorStateSelectionFormatting(state).linkHref).toBeNull();
  });

  it('composes sequential direct text style updates on the same selection', () => {
    const doc = supportedSchema.nodeFromJSON({
      type: 'doc',
      content: [
        {
          type: 'paragraph',
          attrs: { style: 'body' },
          content: [{ type: 'text', text: 'Hello world' }]
        }
      ]
    });
    let state = EditorState.create({ doc });

    const family = setEditorTextStyleTransaction(state, { fontFamily: 'serif' }, { from: 1, to: 6, empty: false });
    state = state.apply(family!);
    const size = setEditorTextStyleTransaction(state, { fontSizePt: 14 }, { from: 1, to: 6, empty: false });
    state = state.apply(size!);
    const color = setEditorTextStyleTransaction(state, { textColor: '#1f2937' }, { from: 1, to: 6, empty: false });
    state = state.apply(color!);

    const attrs = state.doc.firstChild?.firstChild?.marks[0].attrs;
    expect(attrs?.fontFamily).toBe('serif');
    expect(attrs?.fontSizePt).toBe(14);
    expect(attrs?.textColor).toBe('#1f2937');
  });

  it('applies paragraph format attrs to selected paragraphs', () => {
    const doc = supportedSchema.nodeFromJSON({
      type: 'doc',
      content: [
        {
          type: 'paragraph',
          attrs: { style: 'body' },
          content: [{ type: 'text', text: 'Paragraph' }]
        }
      ]
    });
    const state = EditorState.create({ doc });

    const transaction = setEditorParagraphFormatTransaction(
      state,
      { align: 'center', lineSpacing: 1500, spacingAfter: 4 },
      { from: 1, to: 4, empty: false }
    );

    expect(transaction).toBeDefined();
    const nextState = state.apply(transaction!);
    expect(nextState.doc.firstChild?.attrs.align).toBe('center');
    expect(nextState.doc.firstChild?.attrs.lineSpacing).toBe(1500);
    expect(nextState.doc.firstChild?.attrs.spacingAfter).toBe(4);
  });

  it('updates selected image atom metadata', () => {
    const doc = supportedSchema.nodeFromJSON({
      type: 'doc',
      content: [
        {
          type: 'image',
          attrs: {
            assetId: 'image-1.png',
            altText: 'Image',
            alignment: 'inline',
            scalePercent: 100,
            caption: null,
            src: 'data:image/png;base64,iVBORw0KGgo='
          }
        }
      ]
    });
    const state = EditorState.create({ doc });
    const selectedState = state.apply(state.tr.setSelection(NodeSelection.create(doc, 0)));

    const snapshot = editorStateSelectionFormatting(selectedState);
    expect(snapshot.image?.alignment).toBe('inline');

    const transaction = setSelectedImageAttrsTransaction(selectedState, {
      altText: 'Chart alt',
      alignment: 'right',
      scalePercent: 125,
      caption: 'Chart caption'
    });

    expect(transaction).toBeDefined();
    const nextState = selectedState.apply(transaction!);
    expect(nextState.doc.firstChild?.attrs.altText).toBe('Chart alt');
    expect(nextState.doc.firstChild?.attrs.alignment).toBe('right');
    expect(nextState.doc.firstChild?.attrs.scalePercent).toBe(125);
    expect(nextState.doc.firstChild?.attrs.caption).toBe('Chart caption');
  });

  it('bounds direct image resize drag scale metadata', () => {
    expect(
      imageScalePercentFromResizeDrag({
        initialScalePercent: 100,
        initialWidthPx: 400,
        deltaXPx: 100
      })
    ).toBe(125);
    expect(
      imageScalePercentFromResizeDrag({
        initialScalePercent: 100,
        initialWidthPx: 400,
        deltaXPx: -380
      })
    ).toBe(25);
    expect(
      imageScalePercentFromResizeDrag({
        initialScalePercent: 150,
        initialWidthPx: 300,
        deltaXPx: 300
      })
    ).toBe(200);
  });

  it('clears direct inline and paragraph formatting without changing paragraph style', () => {
    const doc = supportedSchema.nodeFromJSON({
      type: 'doc',
      content: [
        {
          type: 'paragraph',
          attrs: { style: 'caption', align: 'right' },
          content: [{ type: 'text', text: 'Styled', marks: [{ type: 'bold' }] }]
        }
      ]
    });
    const state = EditorState.create({ doc });

    const transaction = clearEditorDirectFormattingTransaction(state, { from: 1, to: 6, empty: false });

    expect(transaction).toBeDefined();
    const nextState = state.apply(transaction!);
    expect(nextState.doc.firstChild?.attrs.style).toBe('caption');
    expect(nextState.doc.firstChild?.attrs.align).toBeNull();
    expect(nextState.doc.firstChild?.firstChild?.marks).toEqual([]);
  });

  it('clears visual formatting without removing comment anchors', () => {
    const doc = supportedSchema.nodeFromJSON({
      type: 'doc',
      content: [
        {
          type: 'paragraph',
          attrs: { style: 'body', align: 'center' },
          content: [
            {
              type: 'text',
              text: 'Commented',
              marks: [
                { type: 'bold' },
                { type: 'comment', attrs: { id: 'cmt-abc123' } }
              ]
            }
          ]
        }
      ]
    });
    const state = EditorState.create({ doc });

    const transaction = clearEditorDirectFormattingTransaction(state, { from: 1, to: 10, empty: false });

    expect(transaction).toBeDefined();
    const nextState = state.apply(transaction!);
    expect(nextState.doc.firstChild?.attrs.align).toBeNull();
    expect(nextState.doc.firstChild?.firstChild?.marks.map((mark) => mark.type.name)).toEqual(['comment']);
  });

  it('converts selected top-level paragraphs into a real list node', () => {
    const doc = supportedSchema.nodeFromJSON({
      type: 'doc',
      content: [
        { type: 'paragraph', attrs: { style: 'body' }, content: [{ type: 'text', text: 'One' }] },
        { type: 'paragraph', attrs: { style: 'body' }, content: [{ type: 'text', text: 'Two' }] }
      ]
    });
    const state = EditorState.create({ doc });

    const transaction = toggleEditorListTransaction(state, 'bullet_list', { from: 1, to: doc.content.size - 1, empty: false });

    expect(transaction).toBeDefined();
    const nextState = state.apply(transaction!);
    expect(nextState.doc.firstChild?.type.name).toBe('bullet_list');
    expect(nextState.doc.firstChild?.childCount).toBe(2);
  });

  it('unwraps every child block from list items instead of dropping extra blocks', () => {
    const doc = supportedSchema.nodeFromJSON({
      type: 'doc',
      content: [
        {
          type: 'bullet_list',
          content: [
            {
              type: 'list_item',
              attrs: { level: 1 },
              content: [
                { type: 'paragraph', attrs: { style: 'body' }, content: [{ type: 'text', text: 'One' }] },
                { type: 'paragraph', attrs: { style: 'body' }, content: [{ type: 'text', text: 'Two' }] }
              ]
            }
          ]
        }
      ]
    });
    const state = EditorState.create({ doc });

    const transaction = toggleEditorListTransaction(state, 'bullet_list', { from: 1, to: doc.content.size - 1, empty: false });

    expect(transaction).toBeDefined();
    const nextState = state.apply(transaction!);
    expect(nextState.doc.childCount).toBe(2);
    expect(nextState.doc.child(0).textContent).toBe('One');
    expect(nextState.doc.child(1).textContent).toBe('Two');
  });

  it('detects active formatting from the selected text and containing list item', () => {
    const doc = supportedSchema.nodeFromJSON({
      type: 'doc',
      content: [
        {
          type: 'bullet_list',
          content: [
            {
              type: 'list_item',
              attrs: { level: 2 },
              content: [
                {
                  type: 'paragraph',
                  attrs: { style: 'quote', align: 'center', lineSpacing: 1500 },
                  content: [
                    {
                      type: 'text',
                      text: 'Item',
                      marks: [
                        { type: 'bold' },
                        { type: 'textStyle', attrs: { fontFamily: 'serif', fontSizePt: 14 } }
                      ]
                    }
                  ]
                }
              ]
            }
          ]
        }
      ]
    });
    const range = textRange(doc, 'Item');
    const state = EditorState.create({ doc }).apply(
      EditorState.create({ doc }).tr.setSelection(TextSelection.create(doc, range.from, range.to))
    );

    const snapshot = editorStateSelectionFormatting(state);

    expect(snapshot.styleId).toBe('quote');
    expect(snapshot.paragraphFormat.align).toBe('center');
    expect(snapshot.textStyle.fontFamily).toBe('serif');
    expect(snapshot.marks.bold).toBe(true);
    expect(snapshot.list).toEqual({ type: 'bullet_list', level: 2 });
    expect(snapshot.selectionWordCount).toBe(1);
  });

  it('continues a non-empty list item on Enter', () => {
    const doc = supportedSchema.nodeFromJSON({
      type: 'doc',
      content: [
        {
          type: 'ordered_list',
          attrs: { definitionId: '900w-ordered' },
          content: [
            {
              type: 'list_item',
              attrs: { level: 1 },
              content: [{ type: 'paragraph', attrs: { style: 'body' }, content: [{ type: 'text', text: 'One' }] }]
            }
          ]
        }
      ]
    });
    const cursor = textEnd(doc, 'One');
    const state = EditorState.create({ doc }).apply(
      EditorState.create({ doc }).tr.setSelection(TextSelection.create(doc, cursor))
    );

    const transaction = continueListOnEnterTransaction(state);

    expect(transaction).toBeDefined();
    const nextState = state.apply(transaction!);
    expect(nextState.doc.firstChild?.childCount).toBe(2);
    expect(nextState.doc.firstChild?.child(1).attrs.level).toBe(1);
  });

  it('exits a list when Enter is pressed on an empty list item', () => {
    const doc = supportedSchema.nodeFromJSON({
      type: 'doc',
      content: [
        {
          type: 'bullet_list',
          attrs: { definitionId: '900w-unordered' },
          content: [
            {
              type: 'list_item',
              attrs: { level: 1 },
              content: [{ type: 'paragraph', attrs: { style: 'body' } }]
            }
          ]
        }
      ]
    });
    const cursor = firstTextblockStart(doc);
    const state = EditorState.create({ doc }).apply(
      EditorState.create({ doc }).tr.setSelection(TextSelection.create(doc, cursor))
    );

    const transaction = continueListOnEnterTransaction(state);

    expect(transaction).toBeDefined();
    const nextState = state.apply(transaction!);
    expect(nextState.doc.firstChild?.type.name).toBe('paragraph');
  });

  it('pastes simple bullet lines as a list', () => {
    const doc = supportedSchema.nodeFromJSON({
      type: 'doc',
      content: [{ type: 'paragraph', attrs: { style: 'body' } }]
    });
    const state = EditorState.create({ doc });

    const transaction = pastePlainTextAsBlocksTransaction(state, '- One\n- Two');

    expect(transaction).toBeDefined();
    const nextState = state.apply(transaction!);
    expect(nextState.doc.firstChild?.type.name).toBe('bullet_list');
    expect(nextState.doc.firstChild?.childCount).toBe(2);
  });

  it('preserves a bookmark id when converting a paragraph into a list', () => {
    const doc = supportedSchema.nodeFromJSON({
      type: 'doc',
      content: [
        {
          type: 'paragraph',
          attrs: { style: 'body', bookmarkId: 'bm-target' },
          content: [{ type: 'text', text: 'Bookmarked item' }]
        }
      ]
    });
    const state = EditorState.create({ doc });

    const transaction = toggleEditorListTransaction(state, 'bullet_list', { from: 1, to: 5, empty: false });

    expect(transaction).toBeDefined();
    const nextState = state.apply(transaction!);
    const listParagraph = nextState.doc.firstChild?.firstChild?.firstChild;
    expect(listParagraph?.type.name).toBe('paragraph');
    expect(listParagraph?.attrs.bookmarkId).toBe('bm-target');
  });

  it('pastes simple newline text as paragraphs', () => {
    const doc = supportedSchema.nodeFromJSON({
      type: 'doc',
      content: [{ type: 'paragraph', attrs: { style: 'body' } }]
    });
    const state = EditorState.create({ doc });

    const transaction = pastePlainTextAsBlocksTransaction(state, 'One\nTwo');

    expect(transaction).toBeDefined();
    const nextState = state.apply(transaction!);
    expect(nextState.doc.childCount).toBe(2);
    expect(nextState.doc.child(1).textContent).toBe('Two');
  });

  it('pastes simple TSV text as a supported table', () => {
    const doc = supportedSchema.nodeFromJSON({
      type: 'doc',
      content: [{ type: 'paragraph', attrs: { style: 'body' } }]
    });
    const state = EditorState.create({ doc });

    const transaction = pastePlainTextAsBlocksTransaction(state, 'A1\tA2\nB1\tB2');

    expect(transaction).toBeDefined();
    const nextState = state.apply(transaction!);
    const table = nextState.doc.child(0);
    expect(table.type.name).toBe('table');
    expect(table.childCount).toBe(2);
    expect(table.child(0).childCount).toBe(2);
    expect(table.child(0).child(0).textContent).toBe('A1');
    expect(table.child(1).child(1).textContent).toBe('B2');
    expect(selectionAncestorNames(nextState)).toContain('table_cell');
    expect(editorDocToWordCoreBlocks(nextState.doc.toJSON())).toEqual([
      {
        type: 'Table',
        value: {
          rows: [
            {
              cells: [
                { blocks: [{ type: 'Paragraph', value: { style: 'body', inlines: [{ text: 'A1', marks: [], link: null }] } }] },
                { blocks: [{ type: 'Paragraph', value: { style: 'body', inlines: [{ text: 'A2', marks: [], link: null }] } }] }
              ]
            },
            {
              cells: [
                { blocks: [{ type: 'Paragraph', value: { style: 'body', inlines: [{ text: 'B1', marks: [], link: null }] } }] },
                { blocks: [{ type: 'Paragraph', value: { style: 'body', inlines: [{ text: 'B2', marks: [], link: null }] } }] }
              ]
            }
          ]
        }
      }
    ]);
  });

  it('normalizes CRLF TSV paste into table rows', () => {
    const doc = supportedSchema.nodeFromJSON({
      type: 'doc',
      content: [{ type: 'paragraph', attrs: { style: 'body' } }]
    });
    const state = EditorState.create({ doc });

    const transaction = pastePlainTextAsBlocksTransaction(state, 'A1\tA2\r\nB1\tB2');

    expect(transaction).toBeDefined();
    const nextState = state.apply(transaction!);
    expect(nextState.doc.child(0).type.name).toBe('table');
    expect(nextState.doc.child(0).child(1).child(0).textContent).toBe('B1');
  });

  it('normalizes CR-only TSV paste into table rows', () => {
    const doc = supportedSchema.nodeFromJSON({
      type: 'doc',
      content: [{ type: 'paragraph', attrs: { style: 'body' } }]
    });
    const state = EditorState.create({ doc });

    const transaction = pastePlainTextAsBlocksTransaction(state, 'A1\tA2\rB1\tB2');

    expect(transaction).toBeDefined();
    const nextState = state.apply(transaction!);
    expect(nextState.doc.child(0).type.name).toBe('table');
    expect(nextState.doc.child(0).child(1).child(0).textContent).toBe('B1');
  });

  it('pads a simple short TSV row with an editable empty cell', () => {
    const doc = supportedSchema.nodeFromJSON({
      type: 'doc',
      content: [{ type: 'paragraph', attrs: { style: 'body' } }]
    });
    const state = EditorState.create({ doc });

    const transaction = pastePlainTextAsBlocksTransaction(state, 'A1\tA2\nB1');

    expect(transaction).toBeDefined();
    const nextState = state.apply(transaction!);
    const table = nextState.doc.child(0);
    const paddedCell = table.child(1).child(1);
    expect(table.type.name).toBe('table');
    expect(paddedCell.attrs.sourceEmpty).toBe(false);
    expect(paddedCell.textContent).toBe('');
    expect(paddedCell.child(0).type.name).toBe('paragraph');
  });

  it('falls back to paragraph paste for too-irregular TSV text', () => {
    const doc = supportedSchema.nodeFromJSON({
      type: 'doc',
      content: [{ type: 'paragraph', attrs: { style: 'body' } }]
    });
    const state = EditorState.create({ doc });

    const transaction = pastePlainTextAsBlocksTransaction(state, 'A1\tA2\tA3\nB1');

    expect(transaction).toBeDefined();
    const nextState = state.apply(transaction!);
    expect(nextState.doc.childCount).toBe(2);
    expect(nextState.doc.child(0).type.name).toBe('paragraph');
    expect(nextState.doc.child(0).textContent).toBe('A1\tA2\tA3');
  });

  it('falls back to paragraph paste for blank interior TSV rows', () => {
    const doc = supportedSchema.nodeFromJSON({
      type: 'doc',
      content: [{ type: 'paragraph', attrs: { style: 'body' } }]
    });
    const state = EditorState.create({ doc });

    const transaction = pastePlainTextAsBlocksTransaction(state, 'A1\tA2\n\t\nB1\tB2');

    expect(transaction).toBeDefined();
    const nextState = state.apply(transaction!);
    expect(nextState.doc.child(0).type.name).toBe('paragraph');
    expect(nextState.doc.child(0).textContent).toBe('A1\tA2');
    expect(nextState.doc.child(1).textContent).toBe('B1\tB2');
  });

  it('falls back to paragraph paste when TSV dimensions exceed table bounds', () => {
    const doc = supportedSchema.nodeFromJSON({
      type: 'doc',
      content: [{ type: 'paragraph', attrs: { style: 'body' } }]
    });
    const state = EditorState.create({ doc });

    const transaction = pastePlainTextAsBlocksTransaction(state, '1\t2\t3\t4\t5\t6\t7\t8\t9\nA\tB\tC\tD\tE\tF\tG\tH\tI');

    expect(transaction).toBeDefined();
    const nextState = state.apply(transaction!);
    expect(nextState.doc.child(0).type.name).toBe('paragraph');
    expect(nextState.doc.child(1).textContent).toBe('A\tB\tC\tD\tE\tF\tG\tH\tI');
  });

  it('inserts a default 2x2 table at the toolbar selection', () => {
    const doc = supportedSchema.nodeFromJSON({
      type: 'doc',
      content: [
        {
          type: 'paragraph',
          attrs: { style: 'body' },
          content: [{ type: 'text', text: 'Intro' }]
        }
      ]
    });
    const state = EditorState.create({ doc });

    const transaction = insertDefaultTableTransaction(state, { from: 1, to: 1, empty: true });

    expect(transaction).toBeDefined();
    const nextState = state.apply(transaction!);
    expect(nextState.doc.childCount).toBe(2);
    expect(nextState.doc.child(0).textContent).toBe('Intro');
    const table = nextState.doc.child(1);
    expect(table.type.name).toBe('table');
    expect(table.childCount).toBe(2);
    expect(table.child(0).childCount).toBe(2);
    expect(nextState.selection.from).toBeGreaterThan(doc.child(0).nodeSize);
    expect(selectionAncestorNames(nextState)).toContain('table_cell');
    expect(nextState.selection.$from.parent.type.name).toBe('paragraph');
  });

  it('replaces an empty paragraph with the default table', () => {
    const doc = supportedSchema.nodeFromJSON({
      type: 'doc',
      content: [{ type: 'paragraph', attrs: { style: 'body' } }]
    });
    const state = EditorState.create({ doc });

    const transaction = insertDefaultTableTransaction(state, { from: 1, to: 1, empty: true });

    expect(transaction).toBeDefined();
    const nextState = state.apply(transaction!);
    expect(nextState.doc.childCount).toBe(1);
    expect(nextState.doc.child(0).type.name).toBe('table');
    expect(selectionAncestorNames(nextState)).toContain('table_cell');
  });

  it('inserts a bounded custom-size table', () => {
    const doc = supportedSchema.nodeFromJSON({
      type: 'doc',
      content: [{ type: 'paragraph', attrs: { style: 'body' } }]
    });
    const state = EditorState.create({ doc });

    const transaction = insertTableTransaction(state, 3, 4, { from: 1, to: 1, empty: true });

    expect(transaction).toBeDefined();
    const nextState = state.apply(transaction!);
    const table = nextState.doc.child(0);
    expect(table.type.name).toBe('table');
    expect(table.childCount).toBe(3);
    expect(table.child(0).childCount).toBe(4);
    expect(selectionAncestorNames(nextState)).toContain('table_cell');
  });

  it('rejects unsafe table insertion dimensions', () => {
    const doc = supportedSchema.nodeFromJSON({
      type: 'doc',
      content: [{ type: 'paragraph', attrs: { style: 'body' } }]
    });
    const state = EditorState.create({ doc });

    expect(insertTableTransaction(state, 0, 2)).toBeUndefined();
    expect(insertTableTransaction(state, 2, 9)).toBeUndefined();
  });

  it('adds and deletes rows around the selected table cell', () => {
    const state = tableStateWithSelection('A1');

    const added = editTableStructureTransaction(state, 'add_row_below');

    expect(added).toBeDefined();
    const withRow = state.apply(added!);
    expect(withRow.doc.child(0).childCount).toBe(3);
    expect(withRow.doc.textContent).toContain('A1');
    expect(withRow.doc.textContent).toContain('B2');
    expect(selectionAncestorNames(withRow)).toContain('table_cell');

    const deleted = editTableStructureTransaction(withRow, 'delete_row');

    expect(deleted).toBeDefined();
    const withoutInsertedRow = withRow.apply(deleted!);
    expect(withoutInsertedRow.doc.child(0).childCount).toBe(2);
  });

  it('adds and deletes columns around the selected table cell', () => {
    const state = tableStateWithSelection('A2');

    const added = editTableStructureTransaction(state, 'add_column_left');

    expect(added).toBeDefined();
    const withColumn = state.apply(added!);
    expect(withColumn.doc.child(0).child(0).childCount).toBe(3);
    expect(withColumn.doc.child(0).child(1).childCount).toBe(3);
    expect(withColumn.doc.textContent).toContain('A1');
    expect(withColumn.doc.textContent).toContain('B2');
    expect(selectionAncestorNames(withColumn)).toContain('table_cell');

    const deleted = editTableStructureTransaction(withColumn, 'delete_column');

    expect(deleted).toBeDefined();
    const withoutInsertedColumn = withColumn.apply(deleted!);
    expect(withoutInsertedColumn.doc.child(0).child(0).childCount).toBe(2);
    expect(withoutInsertedColumn.doc.child(0).child(1).childCount).toBe(2);
  });

  it('keeps table column widths consistent when adding and deleting columns', () => {
    const state = tableStateWithSelection('A2', [250, 750]);

    const added = editTableStructureTransaction(state, 'add_column_left');

    expect(added).toBeDefined();
    const withColumn = state.apply(added!);
    expect(withColumn.doc.child(0).attrs.columnWidths).toEqual([176, 333, 491]);

    const deleted = editTableStructureTransaction(withColumn, 'delete_column');

    expect(deleted).toBeDefined();
    const withoutInsertedColumn = withColumn.apply(deleted!);
    expect(withoutInsertedColumn.doc.child(0).attrs.columnWidths).toEqual([250, 750]);
  });

  it('updates selected table column width and reports it in selection formatting', () => {
    const state = tableStateWithSelection('A2', [250, 750]);

    const transaction = setSelectedTableColumnWidthTransaction(state, 60);

    expect(transaction).toBeDefined();
    const nextState = state.apply(transaction!);
    expect(nextState.doc.child(0).attrs.columnWidths).toEqual([400, 600]);
    expect(selectionAncestorNames(nextState)).toContain('table_cell');
    expect(editorStateSelectionFormatting(nextState).table?.column).toMatchObject({
      index: 1,
      widthPercent: 60,
      minPercent: 5,
      maxPercent: 95
    });
  });

  it('updates selected table cell styling and reports it in selection formatting', () => {
    const state = tableStateWithSelection('A1');

    const transaction = setSelectedTableCellAttrsTransaction(state, {
      backgroundColor: '#dbeafe',
      align: 'center',
      border: 'hidden'
    });

    expect(transaction).toBeDefined();
    const nextState = state.apply(transaction!);
    const cell = nextState.doc.child(0).child(0).child(0);
    expect(cell.attrs.backgroundColor).toBe('#dbeafe');
    expect(cell.attrs.align).toBe('center');
    expect(cell.attrs.border).toBe('hidden');
    expect(nextState.doc.child(0).child(0).child(1).attrs.backgroundColor).toBeNull();

    const formatting = editorStateSelectionFormatting(nextState);
    expect(formatting.table?.cell).toEqual({
      backgroundColor: '#dbeafe',
      align: 'center',
      border: 'hidden'
    });
  });

  it('deletes a selected table and leaves an editable paragraph when it is the only block', () => {
    const state = tableStateWithSelection('A1');

    const transaction = editTableStructureTransaction(state, 'delete_table');

    expect(transaction).toBeDefined();
    const nextState = state.apply(transaction!);
    expect(nextState.doc.childCount).toBe(1);
    expect(nextState.doc.child(0).type.name).toBe('paragraph');
    expect(nextState.selection.$from.parent.type.name).toBe('paragraph');
  });

  it('refuses to delete the last row or last column', () => {
    const doc = supportedSchema.nodeFromJSON({
      type: 'doc',
      content: [
        {
          type: 'table',
          content: [
            {
              type: 'table_row',
              content: [
                {
                  type: 'table_cell',
                  attrs: { unsupported: false, sourceEmpty: false },
                  content: [
                    { type: 'paragraph', attrs: { style: 'body' }, content: [{ type: 'text', text: 'Only' }] }
                  ]
                }
              ]
            }
          ]
        }
      ]
    });
    const cursor = textRange(doc, 'Only').from;
    const initial = EditorState.create({ doc });
    const state = initial.apply(initial.tr.setSelection(TextSelection.create(doc, cursor)));

    expect(editorStateSelectionFormatting(state).table).toMatchObject({
      rows: 1,
      columns: 1,
      canDeleteRow: false,
      canDeleteColumn: false
    });
    expect(editTableStructureTransaction(state, 'delete_row')).toBeUndefined();
    expect(editTableStructureTransaction(state, 'delete_column')).toBeUndefined();
  });

  it('refuses structure edits for irregular or source-empty tables', () => {
    const irregular = supportedSchema.nodeFromJSON({
      type: 'doc',
      content: [
        {
          type: 'table',
          content: [
            {
              type: 'table_row',
              content: [
                {
                  type: 'table_cell',
                  attrs: { unsupported: false, sourceEmpty: false },
                  content: [
                    { type: 'paragraph', attrs: { style: 'body' }, content: [{ type: 'text', text: 'A1' }] }
                  ]
                },
                {
                  type: 'table_cell',
                  attrs: { unsupported: false, sourceEmpty: false },
                  content: [
                    { type: 'paragraph', attrs: { style: 'body' }, content: [{ type: 'text', text: 'A2' }] }
                  ]
                }
              ]
            },
            {
              type: 'table_row',
              content: [
                {
                  type: 'table_cell',
                  attrs: { unsupported: false, sourceEmpty: false },
                  content: [
                    { type: 'paragraph', attrs: { style: 'body' }, content: [{ type: 'text', text: 'B1' }] }
                  ]
                }
              ]
            }
          ]
        }
      ]
    });
    const irregularCursor = textRange(irregular, 'A1').from;
    const irregularInitial = EditorState.create({ doc: irregular });
    const irregularState = irregularInitial.apply(
      irregularInitial.tr.setSelection(TextSelection.create(irregular, irregularCursor))
    );

    expect(editorStateSelectionFormatting(irregularState).table).toBeNull();
    expect(editTableStructureTransaction(irregularState, 'add_column_right')).toBeUndefined();

    const sourceEmpty = supportedSchema.nodeFromJSON({
      type: 'doc',
      content: [
        {
          type: 'table',
          content: [
            {
              type: 'table_row',
              content: [
                {
                  type: 'table_cell',
                  attrs: { unsupported: false, sourceEmpty: true },
                  content: [{ type: 'paragraph', attrs: { style: 'body' } }]
                }
              ]
            }
          ]
        }
      ]
    });
    const sourceEmptyInitial = EditorState.create({ doc: sourceEmpty });
    const sourceEmptyState = sourceEmptyInitial.apply(sourceEmptyInitial.tr.setSelection(TextSelection.create(sourceEmpty, 3)));

    expect(editorStateSelectionFormatting(sourceEmptyState).table).toBeNull();
    expect(editTableStructureTransaction(sourceEmptyState, 'add_row_below')).toBeUndefined();
  });

  it('keeps table structure commands harmless outside editable tables', () => {
    const doc = supportedSchema.nodeFromJSON({
      type: 'doc',
      content: [{ type: 'paragraph', attrs: { style: 'body' }, content: [{ type: 'text', text: 'Outside' }] }]
    });
    const state = EditorState.create({ doc });

    expect(editorStateSelectionFormatting(state).table).toBeNull();
    expect(editTableStructureTransaction(state, 'add_row_below')).toBeUndefined();
  });

  it('lets the native paste path handle multiline text inside non-empty paragraphs', () => {
    const doc = supportedSchema.nodeFromJSON({
      type: 'doc',
      content: [
        {
          type: 'paragraph',
          attrs: { style: 'body' },
          content: [{ type: 'text', text: 'Existing text' }]
        }
      ]
    });
    const cursor = textEnd(doc, 'Existing text');
    const state = EditorState.create({ doc }).apply(
      EditorState.create({ doc }).tr.setSelection(TextSelection.create(doc, cursor))
    );

    const transaction = pastePlainTextAsBlocksTransaction(state, 'One\nTwo');

    expect(transaction).toBeUndefined();
  });

  it('lets the native paste path handle partial multiline replacements inside paragraphs', () => {
    const doc = supportedSchema.nodeFromJSON({
      type: 'doc',
      content: [
        {
          type: 'paragraph',
          attrs: { style: 'body' },
          content: [{ type: 'text', text: 'Hello world!' }]
        }
      ]
    });
    const range = textRange(doc, 'Hello world!');
    const state = EditorState.create({ doc }).apply(
      EditorState.create({ doc }).tr.setSelection(TextSelection.create(doc, range.from + 6, range.to - 1))
    );

    const transaction = pastePlainTextAsBlocksTransaction(state, 'One\nTwo');

    expect(transaction).toBeUndefined();
  });

  it('uses the same newline-separated text representation for spell input and mapping', () => {
    const doc = supportedSchema.nodeFromJSON({
      type: 'doc',
      content: [
        { type: 'paragraph', attrs: { style: 'body' }, content: [{ type: 'text', text: 'Hello' }] },
        { type: 'paragraph', attrs: { style: 'body' }, content: [{ type: 'text', text: 'qwerty' }] }
      ]
    });

    expect(editorDocPlainText(doc)).toBe('Hello\nqwerty');
  });

  it('includes table of contents atoms in editor plain text', () => {
    const doc = supportedSchema.nodeFromJSON({
      type: 'doc',
      content: [
        {
          type: 'table_of_contents',
          attrs: {
            title: 'Contents',
            entries: [
              { level: 1, text: 'Overview', target_bookmark_id: 'bm-overview' },
              { level: 3, text: 'Details', target_bookmark_id: 'bm-details' }
            ]
          }
        },
        { type: 'heading', attrs: { level: 1, bookmarkId: 'bm-overview' }, content: [{ type: 'text', text: 'Overview' }] }
      ]
    });

    expect(editorDocPlainText(doc)).toBe('Contents\nOverview\n    Details\nOverview');
  });

  it('selects a top-level block by navigator index', () => {
    const doc = supportedSchema.nodeFromJSON({
      type: 'doc',
      content: [
        { type: 'heading', attrs: { level: 1 }, content: [{ type: 'text', text: 'One' }] },
        { type: 'heading', attrs: { level: 2 }, content: [{ type: 'text', text: 'Two' }] }
      ]
    });
    let state = EditorState.create({ doc });
    const view = {
      state,
      dispatch(transaction: Transaction) {
        state = state.apply(transaction);
        this.state = state;
      },
      focus() {}
    };

    expect(selectEditorTopLevelBlock(view as unknown as Parameters<typeof selectEditorTopLevelBlock>[0], 1)).toBe(true);
    expect(view.state.selection.from).toBe(doc.child(0).nodeSize + 1);
  });

  it('maps byte-based spell issues to editor decoration ranges', () => {
    const doc = supportedSchema.nodeFromJSON({
      type: 'doc',
      content: [
        { type: 'paragraph', attrs: { style: 'body' }, content: [{ type: 'text', text: 'Hello' }] },
        { type: 'paragraph', attrs: { style: 'body' }, content: [{ type: 'text', text: 'qwerty' }] }
      ]
    });

    const ranges = mapSpellIssuesToEditorRanges(
      doc,
      [{ word: 'qwerty', byte_start: 6, byte_end: 12, suggestions: ['query'] }],
      'Hello\nqwerty'
    );

    expect(ranges).toHaveLength(1);
    expect(ranges[0].word).toBe('qwerty');
    expect(ranges[0].to).toBeGreaterThan(ranges[0].from);
  });

  it('checks original UTF-8 bytes after empty blocks and preserves mixed marks on correction', () => {
    const doc = supportedSchema.node('doc', null, [
      supportedSchema.node('paragraph', null, [supportedSchema.text('é😀')]),
      supportedSchema.node('paragraph'),
      supportedSchema.node('paragraph', null, [
        supportedSchema.text('x '),
        supportedSchema.text('he', [supportedSchema.mark('italic')]),
        supportedSchema.text('lo', [supportedSchema.mark('bold')]),
        supportedSchema.text(' rest')
      ])
    ]);
    const text = editorDocSpellText(doc);
    const issue = { word: 'helo', byte_start: 10, byte_end: 14, suggestions: ['hello'] };
    const [range] = mapSpellIssuesToEditorRanges(doc, [issue], text);

    expect(text).toBe('é😀\n\nx helo rest');
    expect(doc.textBetween(range.from, range.to)).toBe('helo');
    expect(mapSpellIssuesToEditorRanges(doc, [issue], text.replace('\n\n', '\n'))).toEqual([]);
    expect(mapSpellIssuesToEditorRanges(doc, [
      { word: 'é', byte_start: 0, byte_end: 1 },
      { ...issue, byte_end: 100 },
      { ...issue, word: 'else' }
    ], text)).toEqual([]);

    const view = editingView(EditorState.create({ doc }));
    expect(replaceEditorSpellIssue(view.asEditorView, range, 'hello')).toBe(true);
    expect(editorDocSpellText(view.state.doc)).toBe('é😀\n\nx hello rest');
    const corrected = view.state.doc.child(2);
    expect(corrected.child(1).text).toBe('he');
    expect(corrected.child(1).marks.map((mark) => mark.type.name)).toEqual(['italic']);
    expect(corrected.child(2).text).toBe('llo');
    expect(corrected.child(2).marks.map((mark) => mark.type.name)).toEqual(['bold']);
    expect(replaceEditorSpellIssue(view.asEditorView, range, 'help')).toBe(false);

    const editedMarks = EditorState.create({ doc }).tr.addMark(range.from, range.to, supportedSchema.mark('underline'));
    const sameTextView = editingView(EditorState.create({ doc: editedMarks.doc }));
    expect(editorDocSpellText(sameTextView.state.doc)).toBe(text);
    expect(replaceEditorSpellIssue(sameTextView.asEditorView, range, 'help')).toBe(false);
  });

  it('uses the same text and positions inside table cells with note references', () => {
    const doc = supportedSchema.node('doc', null, [
      supportedSchema.node('table', null, [
        supportedSchema.node('table_row', null, [
          supportedSchema.node('table_cell', null, [supportedSchema.node('paragraph')]),
          supportedSchema.node('table_cell', null, [supportedSchema.node('paragraph', null, [
            supportedSchema.text('One'),
            supportedSchema.node('note_reference', { id: 'note-one', kind: 'footnote', label: '1' }),
            supportedSchema.text('helo')
          ])])
        ])
      ])
    ]);
    const text = editorDocSpellText(doc);
    expect(text).toBe('\nOne helo');
    const ranges = mapSpellIssuesToEditorRanges(doc, [
      { word: 'helo', byte_start: 5, byte_end: 9 },
      { word: 'One helo', byte_start: 1, byte_end: 9 }
    ], text);
    expect(ranges).toHaveLength(1);
    expect(doc.textBetween(ranges[0].from, ranges[0].to)).toBe('helo');
  });

  it('keeps a comment and link on a word when correction replaces every character', () => {
    const marks = [
      supportedSchema.mark('comment', { id: 'cmt-one' }),
      supportedSchema.mark('link', { href: 'https://example.invalid' })
    ];
    const doc = supportedSchema.node('doc', null, [
      supportedSchema.node('paragraph', null, [supportedSchema.text('foo', marks)])
    ]);
    const [range] = mapSpellIssuesToEditorRanges(doc, [{ word: 'foo', byte_start: 0, byte_end: 3 }], 'foo');
    const view = editingView(EditorState.create({ doc }));

    expect(replaceEditorSpellIssue(view.asEditorView, range, 'bar')).toBe(true);
    expect(view.state.doc.textContent).toBe('bar');
    expect(view.state.doc.firstChild?.firstChild?.marks.map((mark) => mark.type.name)).toEqual(['link', 'comment']);
  });

  it('uses the core word-count policy for a selected multilingual text range', () => {
    const text = 'hello\u0085world こんにちは 한글 ก\u0E49';
    const doc = supportedSchema.node('doc', null, [supportedSchema.node('paragraph', null, [supportedSchema.text(text)])]);
    const state = EditorState.create({ doc, selection: TextSelection.create(doc, 1, 1 + text.length) });
    expect(editorStateSelectionFormatting(state).selectionWordCount).toBe(10);
  });

  it('removes invalid text before a transaction can diverge from the core model', () => {
    const doc = supportedSchema.node('doc', null, [supportedSchema.node('paragraph', null, [supportedSchema.text('abc')])]);
    const state = EditorState.create({ doc });
    const invalidOnly = state.tr.insertText('\f\u007F', 2);
    sanitizeEditorTextTransaction(invalidOnly);
    expect(invalidOnly.doc.eq(doc)).toBe(true);

    const mixed = state.tr.insertText('😀\uFFFEx\f\uD800y', 2);
    sanitizeEditorTextTransaction(mixed);
    expect(mixed.doc.textContent).toBe('a😀xybc');
  });
});

function editingView(state: EditorState) {
  const view = {
    editable: true,
    state,
    dispatch(transaction: Transaction) {
      this.state = this.state.apply(transaction);
    },
    focus() {}
  };
  return {
    asEditorView: view as unknown as Parameters<typeof replaceEditorSpellIssue>[0],
    get state() { return view.state; }
  };
}

function textRange(doc: ReturnType<typeof supportedSchema.nodeFromJSON>, text: string) {
  let range: { from: number; to: number } | undefined;
  doc.descendants((node, pos) => {
    if (range || !node.isTextblock || node.textContent !== text) {
      return !range;
    }
    range = { from: pos + 1, to: pos + 1 + text.length };
    return false;
  });
  if (!range) {
    throw new Error(`Text not found: ${text}`);
  }
  return range;
}

function textEnd(doc: ReturnType<typeof supportedSchema.nodeFromJSON>, text: string) {
  return textRange(doc, text).to;
}

function firstTextblockStart(doc: ReturnType<typeof supportedSchema.nodeFromJSON>) {
  let found: number | undefined;
  doc.descendants((node, pos) => {
    if (found || !node.isTextblock) {
      return !found;
    }
    found = pos + 1;
    return false;
  });
  if (!found) {
    throw new Error('Textblock not found');
  }
  return found;
}

function tableStateWithSelection(cellText: string, columnWidths?: number[]) {
  const doc = supportedSchema.nodeFromJSON({
    type: 'doc',
    content: [
      {
        type: 'table',
        ...(columnWidths ? { attrs: { columnWidths } } : {}),
        content: [
          {
            type: 'table_row',
            content: [
              {
                type: 'table_cell',
                attrs: { unsupported: false, sourceEmpty: false },
                content: [
                  { type: 'paragraph', attrs: { style: 'body' }, content: [{ type: 'text', text: 'A1' }] }
                ]
              },
              {
                type: 'table_cell',
                attrs: { unsupported: false, sourceEmpty: false },
                content: [
                  { type: 'paragraph', attrs: { style: 'body' }, content: [{ type: 'text', text: 'A2' }] }
                ]
              }
            ]
          },
          {
            type: 'table_row',
            content: [
              {
                type: 'table_cell',
                attrs: { unsupported: false, sourceEmpty: false },
                content: [
                  { type: 'paragraph', attrs: { style: 'body' }, content: [{ type: 'text', text: 'B1' }] }
                ]
              },
              {
                type: 'table_cell',
                attrs: { unsupported: false, sourceEmpty: false },
                content: [
                  { type: 'paragraph', attrs: { style: 'body' }, content: [{ type: 'text', text: 'B2' }] }
                ]
              }
            ]
          }
        ]
      }
    ]
  });
  const cursor = textRange(doc, cellText).from;
  const initial = EditorState.create({ doc });
  return initial.apply(initial.tr.setSelection(TextSelection.create(doc, cursor)));
}

function selectionAncestorNames(state: EditorState) {
  const names: string[] = [];
  for (let depth = 0; depth <= state.selection.$from.depth; depth += 1) {
    names.push(state.selection.$from.node(depth).type.name);
  }
  return names;
}

describe('insertPageBreakTransaction', () => {
  const paragraph = (text: string) => supportedSchema.node(
    'paragraph', null, text ? supportedSchema.text(text) : undefined
  );

  it('splits formatted text and leaves a caret after the break with only one original bookmark', () => {
    const bold = supportedSchema.mark('bold');
    const original = supportedSchema.node(
      'paragraph',
      { style: 'caption', align: 'center', bookmarkId: 'original' },
      supportedSchema.text('Before😀After', [bold])
    );
    const doc = supportedSchema.node('doc', null, [original, paragraph('Next')]);
    const cursor = 1 + 'Before😀'.length;
    const state = EditorState.create({ doc, selection: TextSelection.create(doc, cursor) });
    const transaction = insertPageBreakTransaction(state)!;
    const [before, separator, after, next] = transaction.doc.content.content;

    expect(before.textContent).toBe('Before😀');
    expect(before.attrs).toEqual(original.attrs);
    expect(separator.toJSON()).toEqual({ type: 'page_break' });
    expect(after.textContent).toBe('After');
    expect(after.attrs).toEqual({ ...original.attrs, bookmarkId: null });
    expect(before.firstChild?.marks).toEqual([bold]);
    expect(after.firstChild?.marks).toEqual([bold]);
    expect(next).toBe(doc.lastChild);
    expect(transaction.selection.$from.parent).toBe(after);
    expect(transaction.selection.$from.parentOffset).toBe(0);
    expect(transaction.insertText('New ').doc.child(2).textContent).toBe('New After');
  });

  it('inserts before an unchanged heading at its start, including when restoring a toolbar caret', () => {
    const heading = supportedSchema.node(
      'heading', { level: 2, bookmarkId: 'original' }, supportedSchema.text('Heading')
    );
    const doc = supportedSchema.node('doc', null, [heading]);
    const state = EditorState.create({ doc, selection: TextSelection.create(doc, 4) });
    const transaction = insertPageBreakTransaction(state, { from: 1, to: 1, empty: true })!;

    expect(transaction.doc.childCount).toBe(2);
    expect(transaction.doc.firstChild?.type.name).toBe('page_break');
    expect(transaction.doc.lastChild).toBe(heading);
    expect(transaction.selection).toEqual(TextSelection.create(transaction.doc, 2));
  });

  it('adds an empty body paragraph only when no textblock follows a break at the end of a block', () => {
    const original = paragraph('Before');
    for (const following of [[], [paragraph('Next')]]) {
      const doc = supportedSchema.node('doc', null, [original, ...following]);
      const state = EditorState.create({ doc, selection: TextSelection.create(doc, original.nodeSize - 1) });
      const transaction = insertPageBreakTransaction(state)!;

      expect(transaction.doc.childCount).toBe(3);
      expect(transaction.doc.firstChild).toBe(original);
      expect(transaction.doc.child(1).type.name).toBe('page_break');
      expect(transaction.doc.lastChild).toEqual(following[0] ?? paragraph(''));
      expect(transaction.selection.$from.parent).toBe(transaction.doc.lastChild);
      expect(transaction.selection.$from.parentOffset).toBe(0);
    }
  });

  it('keeps an existing empty paragraph as the caret after the break', () => {
    const empty = paragraph('');
    const state = EditorState.create({ doc: supportedSchema.node('doc', null, [empty]) });
    const transaction = insertPageBreakTransaction(state)!;

    expect(transaction.doc.childCount).toBe(2);
    expect(transaction.doc.firstChild?.type.name).toBe('page_break');
    expect(transaction.doc.lastChild).toBe(empty);
    expect(transaction.selection.$from.parent).toBe(empty);
  });

  it('leaves nested or expanded selections and an invalid Unicode split untouched', () => {
    const body = paragraph('A😀B');
    const doc = supportedSchema.node('doc', null, [body]);
    const list = supportedSchema.node('bullet_list', null, supportedSchema.node('list_item', null, body));
    const cell = supportedSchema.node('table_cell', null, body);
    const table = supportedSchema.node('table', null, supportedSchema.node('table_row', null, cell));
    for (const container of [list, table]) {
      const nested = supportedSchema.node('doc', null, [container]);
      expect(insertPageBreakTransaction(EditorState.create({ doc: nested }))).toBeUndefined();
    }
    const selected = EditorState.create({ doc, selection: TextSelection.create(doc, 1, 2) });
    const insideEmoji = EditorState.create({ doc, selection: TextSelection.create(doc, 3) });
    expect(insertPageBreakTransaction(selected)).toBeUndefined();
    expect(insertPageBreakTransaction(insideEmoji)).toBeUndefined();
    expect(insertPageBreakTransaction(selected, { from: 99, to: 99, empty: true })).toBeUndefined();
  });
});

describe('removePageBreakTransaction', () => {
  const marker = supportedSchema.node('page_break');

  it('removes only the adjacent marker from either side or when selected', () => {
    const note = supportedSchema.node('note_reference', { kind: 'footnote', id: 'note-keep', label: '1' });
    const before = supportedSchema.node('paragraph', { bookmarkId: 'keep-left' }, [supportedSchema.text('Before'), note]);
    const after = supportedSchema.node('heading', { level: 2, bookmarkId: 'keep-right' }, supportedSchema.text('After'));
    const doc = supportedSchema.node('doc', null, [before, marker, after]);
    const caretBefore = before.nodeSize - 1;
    const caretAfter = before.nodeSize + marker.nodeSize + 1;
    const selections = [
      [TextSelection.create(doc, caretBefore), 1, caretBefore],
      [TextSelection.create(doc, caretAfter), -1, caretAfter - marker.nodeSize],
      [NodeSelection.create(doc, before.nodeSize), 1, caretAfter - marker.nodeSize],
      [NodeSelection.create(doc, before.nodeSize), -1, caretBefore]
    ] as const;
    for (const [selection, direction, expectedCaret] of selections) {
      const state = EditorState.create({ doc, selection });
      const removal = removePageBreakTransaction(state, direction)!;
      expect(removal.doc.content.content).toEqual([before, after]);
      expect(removal.selection).toEqual(TextSelection.create(removal.doc, expectedCaret));
      expect(removal.steps).toHaveLength(1);
      expect(removal.steps[0].invert(doc).apply(removal.doc).doc?.eq(doc)).toBe(true);
    }
  });

  it('preserves one editable blank paragraph when deleting the only block', () => {
    const doc = supportedSchema.node('doc', null, marker);
    const state = EditorState.create({ doc, selection: NodeSelection.create(doc, 0) });
    const removal = removePageBreakTransaction(state, -1)!;
    expect(removal.doc.content.content).toEqual([supportedSchema.node('paragraph')]);
    expect(removal.selection.from).toBe(1);
  });

  it('leaves page breaks outside the current textblock boundary untouched', () => {
    const body = supportedSchema.node('paragraph', null, supportedSchema.text('Body'));
    const list = supportedSchema.node('bullet_list', null, supportedSchema.node('list_item', null, body));
    const cell = supportedSchema.node('table_cell', null, body);
    const table = supportedSchema.node('table', null, supportedSchema.node('table_row', null, cell));
    for (const block of [list, table]) {
      const doc = supportedSchema.node('doc', null, [block, marker]);
      const selection = TextSelection.create(doc, textRange(doc, 'Body').to);
      expect(removePageBreakTransaction(EditorState.create({ doc, selection }), 1)).toBeUndefined();
    }

    const doc = supportedSchema.node('doc', null, [body, marker]);
    const interior = TextSelection.create(doc, 2);
    const range = TextSelection.create(doc, 2, body.nodeSize - 1);
    const selectedBody = NodeSelection.create(doc, 0);
    for (const selection of [interior, range, selectedBody]) {
      expect(removePageBreakTransaction(EditorState.create({ doc, selection }), 1)).toBeUndefined();
    }
  });
});
