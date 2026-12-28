import type { Node, ResolvedPos, Slice } from 'prosemirror-model';
import { EditorState, Selection, TextSelection, type Transaction } from 'prosemirror-state';
import type { EditorView } from 'prosemirror-view';

export interface RevisionDragSource {
  selection: Selection;
}

export interface RevisionDropOptions {
  recording: boolean;
  author?: string;
  paused?: boolean;
  recordInsertion: (state: EditorState, slice: Slice, author?: string) => Transaction | undefined;
  recordDeletion: (state: EditorState, author?: string) => Transaction | undefined;
  stripRevisions: (slice: Slice) => Slice;
  onBlocked?: () => void;
}

type DropTarget = { pos: number; inside: number };
type DropPlan = Transaction | 'native' | 'blocked' | 'unchanged';

export function captureRevisionDrag(view: EditorView, event: DragEvent): RevisionDragSource | null {
  const { selection } = view.state;
  if (!event.dataTransfer || selection.empty) return null;
  const origin = view.posAtCoords({ left: event.clientX, top: event.clientY });
  return origin && selection.from <= origin.pos && origin.pos <= selection.to ? { selection } : null;
}

export function applyRevisionDrop(
  view: EditorView,
  event: DragEvent,
  slice: Slice,
  moved: boolean,
  source: RevisionDragSource | null,
  options: RevisionDropOptions
): boolean {
  if (!view.editable || view.composing || options.paused) return true;
  const target = view.posAtCoords({ left: event.clientX, top: event.clientY });
  if (!target) return true;
  const plan = planRevisionDrop(view.state, target, slice, moved, source, options);
  if (plan === 'native') return false;
  if (plan === 'blocked') options.onBlocked?.();
  if (typeof plan !== 'string') {
    view.focus();
    view.dispatch(plan.setMeta('uiEvent', 'drop').scrollIntoView());
  }
  return true;
}

export function planRevisionDrop(
  state: EditorState,
  target: DropTarget,
  slice: Slice,
  moved: boolean,
  source: RevisionDragSource | null,
  options: RevisionDropOptions
): DropPlan {
  if (slice.size === 0) return 'unchanged';
  const { doc } = state;
  if (target.pos < 0 || target.pos > doc.content.size) return 'blocked';
  const cursor = doc.resolve(target.pos);
  if (protectedTarget(cursor, target.inside)) return 'blocked';

  const origin = moved ? source?.selection : undefined;
  if (origin && !origin.$from.doc.eq(doc)) return 'blocked';
  if (origin && origin.from <= cursor.pos && cursor.pos <= origin.to) return 'unchanged';
  if (!options.recording) {
    if (moved) {
      // The native drop retains identities. Without a captured selection, let
      // ProseMirror move only a draggable node whose source it tracks itself.
      if (!origin) {
        const node = slice.openStart === 0 && slice.openEnd === 0 && slice.content.childCount === 1
          ? slice.content.firstChild
          : null;
        return node?.type.spec.draggable ? 'native' : 'blocked';
      }
      if (origin.eq(state.selection)) return 'native';
      return moveCapturedText(state, origin, cursor, slice);
    }
    const clean = options.stripRevisions(slice);
    if (clean.eq(slice)) return 'native';
    const transaction = state.tr.replaceRange(cursor.pos, cursor.pos, clean);
    if (!transaction.docChanged) return 'blocked';
    return transaction.setSelection(Selection.near(transaction.doc.resolve(transaction.mapping.map(cursor.pos)), -1));
  }

  if (!editableTextblock(cursor.parent) || (moved && !origin)) return 'blocked';
  const clean = options.stripRevisions(slice);
  if (!origin) {
    const insertion = options.recordInsertion(stateWithCursor(doc, cursor.pos), clean, options.author);
    return insertion?.docChanged ? combine(state, insertion) : 'blocked';
  }

  // Keep the source in place as a deletion. Validate every selected character
  // before committing the destination, since a deletion can skip existing marks
  // and incomplete graphemes.
  if (!(origin instanceof TextSelection) || !canRecordTextMove(origin) || containsRevision(origin, 'any')) return 'blocked';
  const sourceState = EditorState.create({ doc, selection: origin.getBookmark().resolve(doc) });
  const deletion = options.recordDeletion(sourceState, options.author);
  if (!deletion?.docChanged || deletion.doc.content.size !== doc.content.size ||
      !containsRevision(origin, 'every-deletion', deletion.doc)) return 'blocked';
  const insertion = options.recordInsertion(stateWithCursor(deletion.doc, cursor.pos), clean, options.author);
  return insertion?.docChanged ? combine(state, deletion, insertion) : 'blocked';
}

function protectedTarget(cursor: ResolvedPos, inside: number): boolean {
  const hit = inside < 0 ? null : cursor.doc.nodeAt(inside);
  if (hit && !hit.isText && hit.isAtom) return true;
  if (hit?.attrs.unsupported) return true;
  for (let depth = cursor.depth; depth > 0; depth--) {
    if (cursor.node(depth).attrs.unsupported) return true;
  }
  const text = cursor.textOffset ? cursor.parent.maybeChild(cursor.index()) : null;
  return Boolean(text?.marks.some(mark => mark.type.name === 'trackedChange' && mark.attrs.kind === 'deletion'));
}

function editableTextblock(node: Node): boolean {
  return node.type.name === 'paragraph' || node.type.name === 'heading';
}

function canRecordTextMove(selection: TextSelection): boolean {
  const { $from, $to } = selection;
  if (protectedTarget($from, -1) || protectedTarget($to, -1) ||
      !editableTextblock($from.parent) || !editableTextblock($to.parent)) return false;
  if (!$from.sameParent($to) && !($from.depth === 1 && $to.depth === 1)) return false;
  let text = false;
  let supported = true;
  $from.doc.nodesBetween($from.pos, $to.pos, node => {
    if (!editableTextblock(node) && !node.isText && (!$from.sameParent($to) || node.isAtom)) supported = false;
    if (node.isText) text = true;
    return supported;
  });
  return text && supported;
}

function containsRevision(selection: TextSelection, test: 'any' | 'every-deletion', doc = selection.$from.doc): boolean {
  const expectDeletion = test === 'every-deletion';
  let matches = expectDeletion;
  doc.nodesBetween(selection.from, selection.to, node => {
    if (node.isText) {
      const found = node.marks.some(mark => mark.type.name === 'trackedChange' &&
        (!expectDeletion || mark.attrs.kind === 'deletion'));
      matches = expectDeletion ? matches && found : matches || found;
    }
    return expectDeletion ? matches : !matches;
  });
  return matches;
}

function moveCapturedText(state: EditorState, origin: Selection, cursor: ResolvedPos, slice: Slice): DropPlan {
  // The live selection can change during the gesture. Use the captured range for
  // a simple text move, and leave the draft alone if the destination cannot hold it.
  if (!(origin instanceof TextSelection) || !origin.$from.sameParent(origin.$to) ||
      !canRecordTextMove(origin) || !editableTextblock(cursor.parent)) return 'blocked';
  const content = origin.$from.parent.content.cut(origin.$from.parentOffset, origin.$to.parentOffset);
  if (content.size !== slice.size || !content.eq(slice.content.firstChild?.isTextblock ?
        slice.content.firstChild.content : slice.content)) return 'blocked';
  const transaction = state.tr.delete(origin.from, origin.to);
  const position = transaction.mapping.map(cursor.pos);
  if (!editableTextblock(transaction.doc.resolve(position).parent)) return 'blocked';
  transaction.insert(position, content);
  return transaction.setSelection(TextSelection.create(transaction.doc, position + content.size));
}

function stateWithCursor(doc: Node, position: number): EditorState {
  return EditorState.create({ doc, selection: TextSelection.create(doc, position) });
}

function combine(state: EditorState, ...parts: Transaction[]): Transaction {
  const transaction = state.tr;
  for (const part of parts) {
    for (const step of part.steps) transaction.step(step);
  }
  const last = parts[parts.length - 1];
  return transaction.setSelection(last.selection.getBookmark().resolve(transaction.doc));
}
