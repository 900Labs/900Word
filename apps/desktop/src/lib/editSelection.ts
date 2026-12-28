import { Schema, type Node } from 'prosemirror-model';
import { AllSelection, NodeSelection, Selection, TextSelection } from 'prosemirror-state';

// Every node in this schema occupies the same number of positions as its source.
// Ignoring presentation keeps a change of marks, paragraph style or cell width
// from looking like the deletion and replacement of the affected text.
const layoutSchema = new Schema({
  nodes: {
    doc: { content: 'block*' },
    container: { group: 'block', content: 'block*' },
    textblock: { group: 'block', content: 'inline*' },
    blockAtom: { group: 'block', attrs: { kind: {}, id: { default: null } } },
    inlineAtom: { inline: true, group: 'inline', attrs: { kind: {}, id: { default: null } } },
    text: { group: 'inline' }
  }
});

type Change = { from: number; beforeEnd: number; afterEnd: number };

export function mappedSelection(previous: Selection, nextDoc: Node): Selection {
  const previousDoc = previous.$anchor.doc;
  if (previousDoc === nextDoc) return previous;
  if (previous instanceof AllSelection) return new AllSelection(nextDoc);
  if (previousDoc.eq(nextDoc)) return previous.getBookmark().resolve(nextDoc);

  const before = layoutSchema.nodes.doc.create(null, previousDoc.children.map(layoutNode));
  const after = layoutSchema.nodes.doc.create(null, nextDoc.children.map(layoutNode));
  const change = layoutChange(before, after, previous.head);
  if (!change) return previous.getBookmark().resolve(nextDoc);

  if (previous instanceof NodeSelection) {
    const position = mapPosition(previous.from, 1, change);
    const atPosition = nextDoc.resolve(position);
    const target = before.nodeAt(previous.from);
    const sameNode = target && after.nodeAt(position)?.eq(target);
    const containsChange = previous.from < change.from && change.beforeEnd < previous.to;
    if (atPosition.nodeAfter?.type === previous.node.type && (sameNode || containsChange) &&
        NodeSelection.isSelectable(atPosition.nodeAfter)) {
      return new NodeSelection(atPosition);
    }
    const moved = target && uniqueNodePosition(before, target) !== undefined
      ? uniqueNodePosition(after, target)
      : undefined;
    const movedNode = moved === undefined ? null : nextDoc.resolve(moved).nodeAfter;
    if (moved !== undefined && movedNode && NodeSelection.isSelectable(movedNode)) {
      return NodeSelection.create(nextDoc, moved);
    }
    return Selection.findFrom(atPosition, 1, true) ?? Selection.findFrom(atPosition, -1, true) ??
      Selection.near(atPosition);
  }

  const resolve = (position: number, association: -1 | 1) => {
    if (position > change.from && position < change.beforeEnd) {
      // Separate edits on either side can make the outer diff cover an unchanged
      // paragraph. Preserve its offset when the paragraph has a unique match.
      const { parent, parentOffset } = before.resolve(position);
      if (parent.isTextblock && uniqueNodePosition(before, parent) !== undefined) {
        const match = uniqueNodePosition(after, parent);
        if (match !== undefined) return nextDoc.resolve(match + 1 + parentOffset);
      }
    }
    return nextDoc.resolve(mapPosition(position, association, change));
  };

  if (previous.empty) {
    const cursor = resolve(previous.head, 1);
    return TextSelection.between(cursor, cursor);
  }
  const forward = previous.anchor < previous.head;
  const anchor = resolve(previous.anchor, forward ? 1 : -1);
  const head = resolve(previous.head, forward ? -1 : 1);
  // A range that was entirely replaced can collapse; do not make it run backwards.
  return TextSelection.between((anchor.pos < head.pos) === forward ? anchor : head, head);
}

function layoutNode(node: Node): Node {
  if (node.isText) return layoutSchema.text(node.text!);
  if (node.isLeaf) {
    const identity = node.attrs.assetId ?? node.attrs.id;
    const atom = node.isInline ? layoutSchema.nodes.inlineAtom : layoutSchema.nodes.blockAtom;
    return atom.create({ kind: node.type.name, id: typeof identity === 'string' ? identity : null });
  }
  const container = node.isTextblock ? layoutSchema.nodes.textblock : layoutSchema.nodes.container;
  return container.create(null, node.children.map(layoutNode));
}

function layoutChange(before: Node, after: Node, preferred: number): Change | undefined {
  const from = before.content.findDiffStart(after.content);
  const end = before.content.findDiffEnd(after.content);
  if (from === null || !end) return undefined;
  const sizeDelta = after.content.size - before.content.size;

  // Identical characters or blocks can allow the equal prefix and suffix to
  // overlap. Prefer insertion at the cursor or removal immediately before it.
  if (sizeDelta > 0 && end.a < from) {
    const start = Math.max(end.a, Math.min(preferred, from));
    return { from: start, beforeEnd: start, afterEnd: start + sizeDelta };
  }
  if (sizeDelta < 0 && end.b < from) {
    const start = Math.max(end.b, Math.min(preferred + sizeDelta, from));
    return { from: start, beforeEnd: start - sizeDelta, afterEnd: start };
  }
  return { from, beforeEnd: end.a, afterEnd: end.b };
}

function mapPosition(position: number, association: -1 | 1, change: Change): number {
  if (position < change.from) return position;
  if (position > change.beforeEnd) return position + change.afterEnd - change.beforeEnd;
  if (change.from === change.beforeEnd) return association < 0 ? change.from : change.afterEnd;
  if (position === change.from) return change.from;
  if (position === change.beforeEnd) return change.afterEnd;
  return association < 0 ? change.from : change.afterEnd;
}

function uniqueNodePosition(doc: Node, target: Node): number | undefined {
  let match: number | undefined;
  let multiple = false;
  doc.descendants((node, position) => {
    if (multiple) return false;
    if (!node.eq(target)) return true;
    multiple = match !== undefined;
    match = position;
    return false;
  });
  return multiple ? undefined : match;
}
