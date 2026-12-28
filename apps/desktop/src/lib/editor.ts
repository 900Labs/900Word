import { DOMParser, Fragment, Slice, type Mark, type MarkType, type Node as ProseMirrorNode, type ParseOptions, type ResolvedPos } from 'prosemirror-model';
import { EditorState, NodeSelection, Plugin, Selection, TextSelection, type Transaction } from 'prosemirror-state';
import { Decoration, DecorationSet, EditorView } from 'prosemirror-view';
import 'prosemirror-view/style/prosemirror.css';
import {
  documentToEditorDoc,
  editorDocToWordCoreBlocks,
  sanitizeCommentId,
  sanitizeNoteId,
  sanitizeNoteLabel,
  type DocumentState,
  type EditorDoc,
  type EditorProjectedChange,
  type InsertedParagraphBreak,
  type NoteKind
} from './documentProjection';
import { countWords } from './documentStats';
import { findTextRanges, type FindRange } from './findReplace';
import { supportedSchema } from './editorSchema';
import { disallowedModelTextMatches, sanitizeBookmarkId, sanitizeEditorHref, sanitizeModelText } from './editorSecurity';
import { isCompositionKeydown, isDialogTab } from './keyboardShortcuts';
import { applyRevisionDrop, captureRevisionDrag, type RevisionDragSource } from './revisionDrop';
import { smartTypingEnabled, smartTypingReplacement, type SmartTypingSettings } from './smartTyping';

export type SupportedMarkName =
  | 'bold'
  | 'italic'
  | 'underline'
  | 'strikethrough'
  | 'superscript'
  | 'subscript';

export type SupportedBlockName = 'paragraph' | 'heading';
export type SupportedListName = 'bullet_list' | 'ordered_list';

export interface SupportedTextStyleAttrs {
  fontFamily?: string | null;
  fontSizePt?: number | null;
  textColor?: string | null;
  highlightColor?: string | null;
}

export interface SupportedParagraphAttrs {
  align?: 'left' | 'center' | 'right' | 'justify' | null;
  lineSpacing?: number | null;
  spacingBefore?: number | null;
  spacingAfter?: number | null;
  indentStart?: number | null;
  indentEnd?: number | null;
  firstLineIndent?: number | null;
}

export interface SupportedImageAttrs {
  altText?: string | null;
  alignment?: 'inline' | 'left' | 'center' | 'right' | null;
  scalePercent?: number | null;
  caption?: string | null;
}

export interface SupportedTableCellAttrs {
  backgroundColor?: '#f1f5f9' | '#fff3bf' | '#dbeafe' | '#dcfce7' | null;
  align?: 'left' | 'center' | 'right' | 'justify' | null;
  border?: 'visible' | 'hidden' | null;
}

export interface EditorFindMatch extends FindRange {
  from: number;
  to: number;
}

export interface EditorSelectionSnapshot {
  from: number;
  to: number;
  empty: boolean;
}

export interface EditorFormattingSnapshot {
  blockType: SupportedBlockName | null;
  styleId: string;
  paragraphFormat: SupportedParagraphAttrs;
  textStyle: SupportedTextStyleAttrs;
  marks: Record<SupportedMarkName, boolean>;
  linkHref: string | null;
  blockBookmarkId: string | null;
  list: {
    type: SupportedListName;
    level: number;
  } | null;
  table: EditorTableSnapshot | null;
  image: SupportedImageAttrs | null;
  selectionWordCount: number;
}

export type SupportedTableEditAction =
  | 'add_row_above'
  | 'add_row_below'
  | 'delete_row'
  | 'add_column_left'
  | 'add_column_right'
  | 'delete_column'
  | 'delete_table';

export interface EditorTableSnapshot {
  rows: number;
  columns: number;
  cell: SupportedTableCellAttrs;
  column: {
    index: number;
    widthPercent: number;
    minPercent: number;
    maxPercent: number;
  };
  canAddRow: boolean;
  canDeleteRow: boolean;
  canAddColumn: boolean;
  canDeleteColumn: boolean;
  canDeleteTable: boolean;
}

export interface EditorSpellIssue {
  word: string;
  byte_start: number;
  byte_end: number;
  suggestions?: string[];
}

export interface EditorSpellIssueRange extends EditorSpellIssue {
  from: number;
  to: number;
  document: ProseMirrorNode;
}

export interface ImageResizeDragSnapshot {
  initialScalePercent: number;
  initialWidthPx: number;
  deltaXPx: number;
}

interface CreateEditorOptions {
  editable: boolean;
  trackChanges?: {
    recording: boolean;
    author?: string;
  };
  smartTyping?: () => SmartTypingSettings;
  onReviewLimit?: (kind: 'paste' | 'delete' | 'drop' | 'boundary') => void;
  onSelectionChange?: (selection: EditorSelectionSnapshot) => void;
}

interface SpellDecorationHolder {
  value: DecorationSet;
}

export const MIN_TABLE_ROWS = 1;
export const MAX_TABLE_ROWS = 8;
export const MIN_TABLE_COLUMNS = 1;
export const MAX_TABLE_COLUMNS = 8;
const TABLE_COLUMN_WIDTH_TOTAL_PER_MILLE = 1000;
const MIN_TABLE_COLUMN_WIDTH_PER_MILLE = 50;

const spellDecorationStore = new WeakMap<EditorView, SpellDecorationHolder>();
const pendingTrackedComposition = new WeakMap<EditorView, () => void>();
const REFRESH_SELECTION_FORMATTING_META = '900word-refresh-selection-formatting';
const LOCAL_TRACKED_CHANGE_AUTHOR = 'Local User';
const TRACKED_TYPING_PAUSE_MS = 1000;
const MAX_TRACKED_PARAGRAPH_ORDINAL = 0xffff;
const graphemeSegmenter = typeof Intl.Segmenter === 'function'
  ? new Intl.Segmenter(undefined, { granularity: 'grapheme' })
  : undefined;

interface OrderedListMarker {
  from: number;
  to: number;
  value: number;
}

// ProseMirror keeps unchanged nodes across transactions. Store ranges relative
// to each node's content so typing before a list cannot invalidate its numbering.
const orderedListMarkersByNode = new WeakMap<ProseMirrorNode, OrderedListMarker[]>();

function orderedListMarkers(node: ProseMirrorNode): OrderedListMarker[] {
  if (node.isTextblock || node.isLeaf || node.type === supportedSchema.nodes.bullet_list) {
    return [];
  }
  const cached = orderedListMarkersByNode.get(node);
  if (cached) {
    return cached;
  }

  const markers: OrderedListMarker[] = [];
  if (node.type === supportedSchema.nodes.ordered_list) {
    const ancestors: number[] = [];
    const counts = Array<number>(8).fill(0);
    let precedingValue = 0;
    node.forEach((item, offset) => {
      const level = Number(item.attrs.level);
      // Use the nearest present ancestor for skipped levels, as the exporters do.
      while (ancestors.length > 0 && ancestors[ancestors.length - 1] > level) {
        ancestors.pop();
      }
      if (ancestors.at(-1) !== level) {
        ancestors.push(level);
      }
      const depth = ancestors.length - 1;
      const value = ++counts[depth];
      counts.fill(0, depth + 1);
      if (value !== precedingValue + 1) {
        markers.push({ from: offset, to: offset + item.nodeSize, value });
      }
      precedingValue = value;
    });
  } else {
    node.forEach((child, offset) => {
      const contentStart = offset + 1;
      for (const { from, to, value } of orderedListMarkers(child)) {
        markers.push({ from: contentStart + from, to: contentStart + to, value });
      }
    });
  }
  orderedListMarkersByNode.set(node, markers);
  return markers;
}

function orderedListMarkerDecorations(doc: ProseMirrorNode): DecorationSet {
  // Native li[value] markers remain outside the editable text and work in WebKit.
  return DecorationSet.create(doc, orderedListMarkers(doc).map(({ from, to, value }) =>
    Decoration.node(from, to, { value: String(value) })
  ));
}

export const orderedListMarkerPlugin = new Plugin<DecorationSet>({
  state: {
    init: (_, state) => orderedListMarkerDecorations(state.doc),
    apply: (transaction, previous) => transaction.docChanged
      ? orderedListMarkerDecorations(transaction.doc)
      : previous
  },
  props: {
    decorations(state) {
      return this.getState(state);
    }
  }
});

function preserveEditorLineBreaks(options: ParseOptions): ParseOptions {
  // The view uses pre-wrap and the document stores soft breaks as literal newlines.
  // ProseMirror leaves this option false for external HTML clipboard content.
  return options.preserveWhitespace === true ? { ...options, preserveWhitespace: 'full' } : options;
}

class EditorDOMParser extends DOMParser {
  override parse(dom: Node, options: ParseOptions = {}) {
    return super.parse(dom, preserveEditorLineBreaks(options));
  }

  override parseSlice(dom: Node, options: ParseOptions = {}) {
    return super.parseSlice(dom, preserveEditorLineBreaks(options));
  }
}

const editorDOMParser = new EditorDOMParser(supportedSchema, DOMParser.fromSchema(supportedSchema).rules);

export function createEditor(
  host: HTMLElement,
  document: DocumentState,
  onChange: (change: EditorProjectedChange) => void,
  options: CreateEditorOptions = { editable: true }
): EditorView {
  const state = EditorState.create({
    doc: supportedSchema.nodeFromJSON(documentToEditorDoc(document)),
    plugins: [orderedListMarkerPlugin]
  });

  const spellDecorations: SpellDecorationHolder = { value: DecorationSet.empty };
  let typingRevision: { mark: Mark; end: number; time: number } | undefined;
  let dragSource: RevisionDragSource | null = null;
  function reportDocumentChange(editorView: EditorView) {
    onChange({
      text: editorDocPlainText(editorView.state.doc),
      blocks: editorDocToWordCoreBlocks(editorView.state.doc.toJSON() as EditorDoc, document.styles)
    });
  }

  const view = new EditorView(host, {
    state,
    domParser: editorDOMParser,
    attributes: {
      spellcheck: 'true',
      autocapitalize: 'sentences'
    },
    editable: () => options.editable,
    decorations() {
      return spellDecorations.value;
    },
    handleTextInput(editorView, from, to, text, defaultTransaction) {
      if (pendingTrackedComposition.has(editorView)) {
        return false;
      }
      const safeText = sanitizeModelText(text);
      if (text !== safeText && safeText.length === 0) {
        return true;
      }
      if (!options.trackChanges?.recording) {
        if (editorView.composing) {
          return false;
        }
        const smartTypingTransaction = smartTypingInputTransaction(
          editorView.state,
          from,
          to,
          safeText,
          options.smartTyping?.()
        );
        if (smartTypingTransaction) {
          editorView.dispatch(smartTypingTransaction.scrollIntoView());
          return true;
        }
        if (safeText === text && !textInputInheritsRevision(editorView.state, from, to)) {
          return false;
        }
        const transaction = safeText === text
          ? defaultTransaction()
          : editorView.state.tr.insertText(safeText, from, to);
        if (transaction.getMeta('composition')) {
          return false;
        }
        editorView.dispatch(removeInheritedRevisionFromInput(transaction, from, safeText).scrollIntoView());
        return true;
      }
      const recentRevision = from === to && typingRevision?.end === from &&
        Date.now() - typingRevision.time < TRACKED_TYPING_PAUSE_MS ? typingRevision.mark : undefined;
      const transaction = recordTextInsertionTransaction(
        editorView.state,
        safeText,
        { from, to, empty: from === to },
        options.trackChanges.author,
        recentRevision
      );
      if (!transaction) {
        editorView.updateState(editorView.state);
        return true;
      }
      editorView.dispatch(transaction.scrollIntoView());
      const end = editorView.state.selection.$from;
      const mark = end.nodeBefore?.marks.find((candidate) =>
        candidate.type.name === 'trackedChange' && candidate.attrs.kind === 'insertion'
      );
      typingRevision = mark ? { mark, end: end.pos, time: Date.now() } : undefined;
      return true;
    },
    handleKeyDown(editorView, event) {
      if (isCompositionKeydown(event) || editorView.composing || pendingTrackedComposition.has(editorView)) {
        return false;
      }
      if (event.key.startsWith('Arrow') || ['Home', 'End', 'PageUp', 'PageDown'].includes(event.key)) {
        typingRevision = undefined;
      }
      const { state } = editorView;
      const unmodified = !event.metaKey && !event.ctrlKey && !event.altKey;
      let transaction: Transaction | undefined;
      if (event.key === 'Backspace' || event.key === 'Delete') {
        const direction = event.key === 'Backspace' ? -1 : 1;
        const plainDeletion = unmodified && !event.shiftKey;
        transaction = plainDeletion ? removePageBreakTransaction(state, direction) : undefined;
        if (!transaction && options.trackChanges?.recording && !state.selection.empty) {
          transaction = recordSelectedDeletionTransaction(state, undefined, options.trackChanges.author);
        }
        if (!transaction && options.trackChanges?.recording && state.selection.empty) {
          if (!plainDeletion) {
            options.onReviewLimit?.('delete');
            return true;
          }
          transaction = recordAdjacentDeletionTransaction(state, direction, options.trackChanges.author);
        }
        if (!transaction && plainDeletion) {
          transaction = joinAdjacentEditorTextblocksTransaction(state, direction);
        }
      } else if (unmodified && isDialogTab(event)) {
        transaction = moveToAdjacentTableCellTransaction(state, event.shiftKey ? -1 : 1);
      } else if (unmodified && event.key === 'Enter') {
        if (!event.shiftKey && hasInsertedParagraphBreak(state.selection.$from.parent)) {
          options.onReviewLimit?.('boundary');
          return true;
        }
        if (!options.trackChanges?.recording || state.selection.empty) {
          transaction = event.shiftKey
            ? insertEditorLineBreakTransaction(state, options.trackChanges)
            : continueListOnEnterTransaction(state) ?? splitEditorTextblockTransaction(state);
        }
      }
      if (!transaction) {
        return false;
      }
      editorView.dispatch(transaction.scrollIntoView());
      return true;
    },
    transformPastedText: sanitizeModelText,
    clipboardTextParser: plainClipboardTextSlice,
    handlePaste(editorView, event, pasted) {
      typingRevision = undefined;
      if (options.trackChanges?.recording) {
        if (pendingTrackedComposition.has(editorView)) {
          return true;
        }
        const transaction = recordPastedTextTransaction(editorView.state, pasted, options.trackChanges.author);
        if (transaction) {
          editorView.dispatch(transaction.scrollIntoView().setMeta('paste', true).setMeta('uiEvent', 'paste'));
          return true;
        }
        if (pasted.content.size > 0) {
          options.onReviewLimit?.('paste');
        }
        return true;
      }
      const slice = stripPastedTrackedChanges(pasted);
      if (slice !== pasted) {
        const transaction = editorView.state.tr.replaceSelection(slice);
        editorView.dispatch(transaction.scrollIntoView().setMeta('paste', true).setMeta('uiEvent', 'paste'));
        return true;
      }
      if (slice.content.content.some((node) => node.type === supportedSchema.nodes.page_break)) {
        return false;
      }
      const text = event.clipboardData?.getData('text/plain') ?? '';
      if (slice.size === 0 && text && !sanitizeModelText(text)) {
        event.preventDefault();
        return true;
      }
      const transaction = pastePlainTextAsBlocksTransaction(editorView.state, text);
      if (!transaction) {
        return false;
      }
      event.preventDefault();
      editorView.dispatch(transaction.scrollIntoView());
      return true;
    },
    handleDrop(editorView, event, slice, moved) {
      const source = dragSource;
      dragSource = null;
      typingRevision = undefined;
      return applyRevisionDrop(editorView, event, slice, moved, source, {
        recording: Boolean(options.trackChanges?.recording),
        author: options.trackChanges?.author,
        paused: pendingTrackedComposition.has(editorView),
        recordInsertion: recordPastedTextTransaction,
        recordDeletion: (state, author) => recordSelectedDeletionTransaction(state, undefined, author),
        stripRevisions: stripPastedTrackedChanges,
        onBlocked: () => options.onReviewLimit?.('drop')
      });
    },
    handleDOMEvents: {
      blur() {
        typingRevision = undefined;
        return false;
      },
      dragstart(editorView, event) {
        typingRevision = undefined;
        dragSource = captureRevisionDrag(editorView, event);
        return false;
      },
      dragend() {
        dragSource = null;
        return false;
      },
      cut(editorView, event) {
        const { state } = editorView;
        if (!options.trackChanges?.recording || state.selection.empty) {
          return false;
        }
        event.preventDefault();
        if (event.clipboardData && !editorView.composing && !pendingTrackedComposition.has(editorView)) {
          const { dom, text } = editorView.serializeForClipboard(state.selection.content());
          event.clipboardData.clearData();
          event.clipboardData.setData('text/html', dom.innerHTML);
          event.clipboardData.setData('text/plain', text);
          const transaction = recordSelectedDeletionTransaction(state, undefined, options.trackChanges.author);
          if (transaction) {
            editorView.dispatch(transaction.scrollIntoView().setMeta('uiEvent', 'cut'));
          }
        }
        return true;
      },
      compositionstart(editorView) {
        const recording = options.trackChanges?.recording;
        const { from, to } = editorView.state.selection;
        if (editorView.composing || (!recording && !textInputInheritsRevision(editorView.state, from, to))) {
          return false;
        }
        typingRevision = undefined;
        flushPendingEditorChanges(editorView);
        const before = editorView.state;
        // Keep provisional candidates in the editor until the input method commits.
        pendingTrackedComposition.set(editorView, () => {
          const current = editorView.state;
          if (before.doc.eq(current.doc)) {
            return;
          }
          if (!recording) {
            const edit = composedTextEdit(before, current.doc);
            const transaction = edit && removeInheritedRevisionFromInput(current.tr, edit.from, edit.text);
            if (transaction?.docChanged) {
              editorView.dispatch(transaction);
            } else {
              reportDocumentChange(editorView);
            }
            return;
          }
          const tracked = recordComposedTextTransaction(before, current.doc, options.trackChanges?.author);
          if (!tracked) {
            reportDocumentChange(editorView);
            return;
          }
          const transaction = current.tr.replaceWith(0, current.doc.content.size, tracked.doc.content);
          transaction.setSelection(TextSelection.create(transaction.doc, tracked.selection.head));
          editorView.dispatch(transaction);
        });
        return false;
      },
      compositionend(editorView) {
        if (pendingTrackedComposition.has(editorView)) {
          // Let ProseMirror handle the native event before draining its final DOM change.
          queueMicrotask(() => {
            if (!editorView.isDestroyed && !editorView.composing) {
              flushPendingEditorChanges(editorView);
            }
          });
        }
        return false;
      },
      pointerdown(editorView, event) {
        typingRevision = undefined;
        return options.editable ? handleImageResizePointerDown(editorView, event) : false;
      }
    },
    dispatchTransaction(transaction) {
      if (transaction.docChanged || (transaction.selectionSet && !transaction.selection.eq(view.state.selection))) {
        typingRevision = undefined;
      }
      const previousDocument = view.state.doc;
      if (transaction.docChanged && !preservesInsertedParagraphBreaks(previousDocument, transaction.doc)) {
        const action = transaction.getMeta('uiEvent');
        options.onReviewLimit?.(action === 'paste' || action === 'drop' ? action : 'boundary');
        view.updateState(view.state);
        return;
      }
      if (transaction.docChanged) {
        sanitizeEditorTextTransaction(transaction);
      }
      const nextState = view.state.apply(transaction);
      const documentChanged = !previousDocument.eq(nextState.doc);
      if (documentChanged) {
        spellDecorations.value = DecorationSet.empty;
      }
      view.updateState(nextState);
      if (transaction.selectionSet || transaction.getMeta(REFRESH_SELECTION_FORMATTING_META) === true) {
        options.onSelectionChange?.(snapshotEditorSelection(view));
      }
      if (!documentChanged || pendingTrackedComposition.has(view)) {
        return;
      }
      reportDocumentChange(view);
    }
  });

  spellDecorationStore.set(view, spellDecorations);
  options.onSelectionChange?.(snapshotEditorSelection(view));
  return view;
}

export function flushPendingEditorChanges(view: EditorView | undefined): void {
  if (!view?.editable || view.isDestroyed) {
    return;
  }
  const finishComposition = pendingTrackedComposition.get(view);
  if (finishComposition && view.composing) {
    throw new Error('Finish composing text before continuing.');
  }

  // ProseMirror can queue a DOM change on blur before it dispatches the editor transaction.
  // Its public API has no synchronous drain. Isolate the observer here and fail before saving
  // or replacing a draft if a future version removes these methods.
  const { domObserver } = view as EditorView & {
    domObserver?: { forceFlush?: () => void; flush?: () => void };
  };
  if (typeof domObserver?.forceFlush !== 'function' || typeof domObserver.flush !== 'function') {
    throw new Error('Pending editor changes could not be synchronized.');
  }
  domObserver.forceFlush();
  domObserver.flush();
  if (finishComposition) {
    pendingTrackedComposition.delete(view);
    finishComposition();
  }
}

export function sanitizeEditorTextTransaction(transaction: Transaction): void {
  const invalidPositions: number[] = [];
  transaction.doc.descendants((node, pos) => {
    if (node.isText) {
      for (const match of disallowedModelTextMatches(node.text ?? '')) {
        if (match.index !== undefined) {
          invalidPositions.push(pos + match.index);
        }
      }
    }
  });
  for (const position of invalidPositions.reverse()) {
    transaction.delete(position, position + 1);
  }
}

export function snapshotEditorSelection(view: EditorView): EditorSelectionSnapshot {
  return {
    from: view.state.selection.from,
    to: view.state.selection.to,
    empty: view.state.selection.empty
  };
}

export function snapshotEditorFormatting(
  view: EditorView | undefined,
  fallbackSelection?: EditorSelectionSnapshot
): EditorFormattingSnapshot {
  if (!view) {
    return emptyEditorFormattingSnapshot();
  }
  return editorStateSelectionFormatting(view.state, fallbackSelection);
}

export function editorStateSelectionFormatting(
  state: EditorState,
  fallbackSelection?: EditorSelectionSnapshot
): EditorFormattingSnapshot {
  const transaction = transactionWithFallbackSelection(state, fallbackSelection);
  const selection = transaction.selection;
  const textblock = selectedTextblock(transaction);
  const image = selectedImageAttrs(transaction, fallbackSelection);
  const list = selectedListContext(selection.$from);
  const table = selectedTableSnapshot(transaction);
  const textStyle = compactTextStyleAttrs(
    textStyleAttrsNearSelection(transaction, supportedSchema.marks.textStyle)
  ) as SupportedTextStyleAttrs;

  let blockType: SupportedBlockName | null = null;
  let styleId = 'body';
  const paragraphFormat: SupportedParagraphAttrs = {};

  if (textblock?.node.type.name === 'heading') {
    blockType = 'heading';
    styleId = `heading-${textblock.node.attrs.level ?? 1}`;
  } else if (textblock?.node.type.name === 'paragraph') {
    blockType = 'paragraph';
    styleId = textblock.node.attrs.style || 'body';
    assignDefinedParagraphAttrs(paragraphFormat, textblock.node.attrs as SupportedParagraphAttrs);
  }

  return {
    blockType,
    styleId,
    paragraphFormat,
    textStyle,
    marks: {
      bold: markActive(transaction, 'bold'),
      italic: markActive(transaction, 'italic'),
      underline: markActive(transaction, 'underline'),
      strikethrough: markActive(transaction, 'strikethrough'),
      superscript: markActive(transaction, 'superscript'),
      subscript: markActive(transaction, 'subscript')
    },
    linkHref: linkHrefNearSelection(transaction),
    blockBookmarkId: selectedBlockBookmarkId(transaction),
    list,
    table,
    image,
    selectionWordCount: countSelectionWords(transaction)
  };
}

export function snapshotEditorDomSelection(view: EditorView | undefined): EditorSelectionSnapshot | undefined {
  if (!view) {
    return undefined;
  }

  const selection = view.dom.ownerDocument.getSelection();
  if (!selection?.anchorNode || !selection.focusNode) {
    return undefined;
  }

  if (!view.dom.contains(selection.anchorNode) || !view.dom.contains(selection.focusNode)) {
    return undefined;
  }

  try {
    const anchor = view.posAtDOM(selection.anchorNode, selection.anchorOffset);
    const focus = view.posAtDOM(selection.focusNode, selection.focusOffset);
    const from = Math.min(anchor, focus);
    const to = Math.max(anchor, focus);
    if (!isValidDocumentRange(view.state.doc, from, to)) {
      return undefined;
    }
    return {
      from,
      to,
      empty: from === to
    };
  } catch {
    return undefined;
  }
}

export function restoreEditorSelection(
  view: EditorView | undefined,
  selection: EditorSelectionSnapshot | undefined
): boolean {
  if (!view || !selection || !isValidDocumentRange(view.state.doc, selection.from, selection.to)) {
    return false;
  }

  if (view.state.selection.from === selection.from && view.state.selection.to === selection.to) {
    return true;
  }

  try {
    view.dispatch(
      view.state.tr.setSelection(TextSelection.create(view.state.doc, selection.from, selection.to))
    );
    return true;
  } catch {
    return false;
  }
}

export function toggleEditorMark(
  view: EditorView | undefined,
  markName: SupportedMarkName,
  fallbackSelection?: EditorSelectionSnapshot
): boolean {
  if (!view) {
    return false;
  }

  restoreEditorSelection(view, fallbackSelection);
  const markType = supportedSchema.marks[markName];
  if (!markType) {
    return false;
  }

  const transaction = toggleEditorMarkTransaction(view.state, markName, fallbackSelection);
  if (!transaction) {
    return false;
  }

  view.dispatch(transaction.scrollIntoView());
  view.focus();
  return true;
}

export function toggleEditorMarkTransaction(
  state: EditorState,
  markName: SupportedMarkName,
  fallbackSelection?: EditorSelectionSnapshot
): Transaction | undefined {
  const markType = supportedSchema.marks[markName];
  if (!markType) {
    return undefined;
  }

  let transaction = transactionWithFallbackSelection(state, fallbackSelection);
  const { empty, from, to } = transaction.selection;

  if (empty) {
    const active = markType.isInSet(transaction.storedMarks ?? transaction.selection.$from.marks());
    transaction = active
      ? transaction.removeStoredMark(markType)
      : transaction.addStoredMark(markType.create());
  } else if (state.doc.rangeHasMark(from, to, markType)) {
    transaction = transaction.removeMark(from, to, markType);
  } else {
    transaction = transaction.addMark(from, to, markType.create());
  }

  return transaction;
}

export function setEditorLink(
  view: EditorView | undefined,
  href: string,
  fallbackSelection?: EditorSelectionSnapshot
): boolean {
  if (!view) {
    return false;
  }

  restoreEditorSelection(view, fallbackSelection);
  const transaction = setEditorLinkTransaction(view.state, href, fallbackSelection);
  if (!transaction) {
    return false;
  }
  view.dispatch(transaction.scrollIntoView());
  view.focus();
  return true;
}

export function setEditorLinkTransaction(
  state: EditorState,
  href: string,
  fallbackSelection?: EditorSelectionSnapshot
): Transaction | undefined {
  const markType = supportedSchema.marks.link;
  const safeHref = sanitizeEditorHref(href);
  if (!markType || !safeHref) {
    return undefined;
  }

  let transaction = transactionWithFallbackSelection(state, fallbackSelection);
  const { empty, from, to } = transaction.selection;
  const linkMark = markType.create({ href: safeHref });
  if (empty) {
    const activeRange = markRangeAroundPosition(transaction.doc, from, markType);
    if (activeRange) {
      return transaction
        .removeMark(activeRange.from, activeRange.to, markType)
        .addMark(activeRange.from, activeRange.to, linkMark);
    }

    const current = markType.isInSet(transaction.storedMarks ?? transaction.selection.$from.marks());
    if (current) {
      transaction = transaction.removeStoredMark(markType);
    }
    return transaction.addStoredMark(linkMark);
  }

  return transaction.removeMark(from, to, markType).addMark(from, to, linkMark);
}

export function removeEditorLink(
  view: EditorView | undefined,
  fallbackSelection?: EditorSelectionSnapshot
): boolean {
  if (!view) {
    return false;
  }

  restoreEditorSelection(view, fallbackSelection);
  const transaction = removeEditorLinkTransaction(view.state, fallbackSelection);
  if (!transaction) {
    return false;
  }
  view.dispatch(transaction.scrollIntoView());
  view.focus();
  return true;
}

export function removeEditorLinkTransaction(
  state: EditorState,
  fallbackSelection?: EditorSelectionSnapshot
): Transaction | undefined {
  const markType = supportedSchema.marks.link;
  if (!markType) {
    return undefined;
  }

  let transaction = transactionWithFallbackSelection(state, fallbackSelection);
  const { empty, from, to } = transaction.selection;
  if (!empty) {
    return transaction.doc.rangeHasMark(from, to, markType)
      ? transaction.removeMark(from, to, markType)
      : undefined;
  }

  const activeRange = markRangeAroundPosition(transaction.doc, from, markType);
  if (activeRange) {
    return transaction.removeMark(activeRange.from, activeRange.to, markType);
  }

  const stored = markType.isInSet(transaction.storedMarks ?? transaction.selection.$from.marks());
  return stored ? transaction.removeStoredMark(markType) : undefined;
}

export function createEditorBookmarkId(): string {
  const bytes = new Uint8Array(8);
  if (globalThis.crypto?.getRandomValues) {
    globalThis.crypto.getRandomValues(bytes);
  } else {
    for (let index = 0; index < bytes.length; index += 1) {
      bytes[index] = Math.floor(Math.random() * 256);
    }
  }
  const suffix = Array.from(bytes, (byte) => byte.toString(16).padStart(2, '0')).join('');
  return `bm-${suffix}`;
}

export function createEditorCommentId(): string {
  const bytes = new Uint8Array(8);
  if (globalThis.crypto?.getRandomValues) {
    globalThis.crypto.getRandomValues(bytes);
  } else {
    for (let index = 0; index < bytes.length; index += 1) {
      bytes[index] = Math.floor(Math.random() * 256);
    }
  }
  const suffix = Array.from(bytes, (byte) => byte.toString(16).padStart(2, '0')).join('');
  return `cmt-${suffix}`;
}

export function createEditorNoteId(): string {
  const bytes = new Uint8Array(8);
  if (globalThis.crypto?.getRandomValues) {
    globalThis.crypto.getRandomValues(bytes);
  } else {
    for (let index = 0; index < bytes.length; index += 1) {
      bytes[index] = Math.floor(Math.random() * 256);
    }
  }
  const suffix = Array.from(bytes, (byte) => byte.toString(16).padStart(2, '0')).join('');
  return `note-${suffix}`;
}

export function createEditorTrackedChangeId(): string {
  const bytes = new Uint8Array(8);
  if (globalThis.crypto?.getRandomValues) {
    globalThis.crypto.getRandomValues(bytes);
  } else {
    for (let index = 0; index < bytes.length; index += 1) {
      bytes[index] = Math.floor(Math.random() * 256);
    }
  }
  const suffix = Array.from(bytes, (byte) => byte.toString(16).padStart(2, '0')).join('');
  return `chg-${suffix}`;
}

export function recordTextInsertionTransaction(
  state: EditorState,
  text: string,
  fallbackSelection?: EditorSelectionSnapshot,
  author = LOCAL_TRACKED_CHANGE_AUTHOR,
  recentInsertion?: Mark
): Transaction | undefined {
  if (text.length === 0) {
    return undefined;
  }
  const transaction = transactionWithFallbackSelection(state, fallbackSelection);
  const { selection } = transaction;
  if (!(selection instanceof TextSelection) || !bookmarkableTextblock(selection.$to.parent) ||
      !isGraphemeBoundary(selection.$to)) {
    return undefined;
  }
  const { empty } = selection;
  const useRecentInsertion = empty && recentInsertion?.type.name === 'trackedChange' &&
    recentInsertion.attrs.kind === 'insertion' && recentInsertion.attrs.author === normalizeLocalTrackedChangeAuthor(author) &&
    selection.$to.nodeBefore?.marks.some((mark) => mark.eq(recentInsertion));
  const insertionMark = useRecentInsertion ? recentInsertion : trackedChangeMark('insertion', author);
  if (!insertionMark) {
    return undefined;
  }
  const textNode = supportedSchema.text(text, insertionMarks(transaction, insertionMark));
  return insertTrackedContent(transaction, Fragment.from(textNode), author);
}

export function recordPastedTextTransaction(
  state: EditorState,
  pasted: Slice,
  author = LOCAL_TRACKED_CHANGE_AUTHOR
): Transaction | undefined {
  const { selection } = state;
  if (!(selection instanceof TextSelection) || !canReplaceWithRecordedPaste(selection)) {
    return undefined;
  }
  const slice = stripPastedTrackedChanges(pasted);
  const paragraphs = slice.content.content;
  const isParagraphSlice = slice.openStart <= 1 && slice.openEnd <= 1 &&
    paragraphs.every((node) => node.hasMarkup(supportedSchema.nodes.paragraph));
  const lines = isParagraphSlice ? paragraphs.map((node) => node.content) : [slice.content];
  const insertion = trackedChangeMark('insertion', author);
  if (!insertion || lines.length === 0 || (lines.length === 1 && lines[0].size === 0) ||
      lines.some((line) => line.content.some((node) => !node.isText))) {
    return undefined;
  }
  const content = lines.map((line) => Fragment.fromArray(
    line.content.map((node) => node.mark(insertion.addToSet(node.marks)))
  ));
  return content.length === 1
    ? insertTrackedContent(state.tr, content[0], author)
    : insertTrackedParagraphs(state, selection, content, insertion, author);
}

// A replacement must record the entire selection. Deletion normally skips atoms,
// existing changes and partial graphemes, which would leave part of the old text behind.
function canReplaceWithRecordedPaste(selection: TextSelection): boolean {
  const { $from, $to, empty } = selection;
  if (!$from.sameParent($to) || !bookmarkableTextblock($to.parent) || !isGraphemeBoundary($to)) return false;
  const revision = supportedSchema.marks.trackedChange;
  if (empty) {
    const left = revision.isInSet($to.nodeBefore?.marks ?? []);
    const right = revision.isInSet($to.nodeAfter?.marks ?? []);
    return !(left?.attrs.kind === 'deletion' && right?.attrs.kind === 'deletion');
  }
  if (!graphemeSegmenter || !isGraphemeBoundary($from)) return false;
  let supported = true;
  $from.parent.nodesBetween($from.parentOffset, $to.parentOffset, node => {
    if (!node.isText || revision.isInSet(node.marks)) supported = false;
    return false;
  });
  return supported;
}

function plainClipboardTextSlice(text: string, context: ResolvedPos): Slice {
  if (text.length === 0) {
    return Slice.empty;
  }
  const paragraph = supportedSchema.nodes.paragraph;
  const marks = supportedSchema.marks.trackedChange.removeFromSet(context.marks());
  const paragraphs = text.split(/\r\n?|\n/).map((line) => paragraph.create(
    null, line ? supportedSchema.text(line, marks) : undefined
  ));
  return new Slice(Fragment.fromArray(paragraphs), 1, 1);
}

function insertTrackedParagraphs(
  state: EditorState,
  selection: TextSelection,
  lines: readonly Fragment[],
  insertion: Mark,
  author: string
): Transaction | undefined {
  const { $from, $to, from, to, empty } = selection;
  const paragraph = $to.parent;
  if ($to.depth !== 1 || !$from.sameParent($to) || paragraph.type !== supportedSchema.nodes.paragraph ||
      paragraph.attrs.style !== 'body' || hasInsertedParagraphBreak(paragraph) ||
      lines.length - 2 > MAX_TRACKED_PARAGRAPH_ORDINAL) {
    return undefined;
  }

  const transaction = state.tr;
  if (!empty) {
    markTrackedDeletion(transaction, from, to, author);
  }
  const original = transaction.doc.resolve(to).parent;
  const left = original.content.cut(0, $to.parentOffset);
  const right = original.content.cut($to.parentOffset);
  const { id, author: changeAuthor, createdAt } = insertion.attrs;
  const boundary = (ordinal: number): InsertedParagraphBreak => ({ id, author: changeAuthor, createdAt, ordinal });
  const blocks = lines.map((line, index) => {
    const first = index === 0;
    const last = index === lines.length - 1;
    const attrs = {
      ...paragraph.attrs,
      bookmarkId: first ? paragraph.attrs.bookmarkId : null,
      insertedBreakBefore: first ? null : boundary(index - 1),
      insertedBreakAfter: last ? null : boundary(index)
    };
    const content = first ? left.append(line) : last ? line.append(right) : line;
    return paragraph.type.create(attrs, content, paragraph.marks);
  });
  const replacement = Fragment.fromArray(blocks);
  const start = $to.before();
  transaction.replaceWith(start, $to.after(), replacement);
  const caret = start + replacement.size - right.size - 1;
  return transaction.setSelection(TextSelection.create(transaction.doc, caret));
}

export function stripPastedTrackedChanges(slice: Slice): Slice {
  const content = stripTrackedChangesFromFragment(slice.content);
  return content === slice.content ? slice : new Slice(content, slice.openStart, slice.openEnd);
}

function stripTrackedChangesFromFragment(fragment: Fragment): Fragment {
  const trackedChange = supportedSchema.marks.trackedChange;
  let changed = false;
  const nodes = fragment.content.map((node) => {
    const content = stripTrackedChangesFromFragment(node.content);
    const marks = trackedChange.removeFromSet(node.marks);
    const clean = hasInsertedParagraphBreak(node)
      ? node.type.create({ ...node.attrs, insertedBreakBefore: null, insertedBreakAfter: null }, content, marks)
      : node.copy(content).mark(marks);
    changed ||= clean !== node;
    return clean;
  });
  return changed ? Fragment.fromArray(nodes) : fragment;
}

function hasInsertedParagraphBreak(node: ProseMirrorNode): boolean {
  return node.type === supportedSchema.nodes.paragraph && Boolean(node.attrs.insertedBreakBefore || node.attrs.insertedBreakAfter);
}

export function preservesInsertedParagraphBreaks(previous: ProseMirrorNode, next: ProseMirrorNode): boolean {
  const original = pairedInsertedParagraphBreaks(previous);
  const current = pairedInsertedParagraphBreaks(next);
  if (!original || !current) {
    return false;
  }
  return [...original].every(([key, boundary]) => sameInsertedParagraphBreak(boundary, current.get(key)));
}

function pairedInsertedParagraphBreaks(doc: ProseMirrorNode): Map<string, InsertedParagraphBreak> | undefined {
  const pairs = new Map<string, InsertedParagraphBreak>();
  let left: ProseMirrorNode | undefined;
  for (const right of doc.content.content) {
    const after = left?.attrs.insertedBreakAfter as InsertedParagraphBreak | undefined;
    const before = right.attrs.insertedBreakBefore as InsertedParagraphBreak | undefined;
    if (after || before) {
      if (!left || !before || !sameInsertedParagraphBreak(before, after) ||
          left.type !== supportedSchema.nodes.paragraph || right.type !== left.type ||
          right.attrs.bookmarkId || !sameParagraphFormatting(left, right)) {
        return undefined;
      }
      const key = `${before.id}:${before.ordinal}`;
      if (pairs.has(key)) {
        return undefined;
      }
      pairs.set(key, before);
    }
    left = right;
  }
  return left?.attrs.insertedBreakAfter ? undefined : pairs;
}

function sameInsertedParagraphBreak(left: InsertedParagraphBreak, right?: InsertedParagraphBreak): boolean {
  return Boolean(right && left.id === right.id && left.ordinal === right.ordinal &&
    left.author === right.author && left.createdAt === right.createdAt);
}

function sameParagraphFormatting(left: ProseMirrorNode, right: ProseMirrorNode): boolean {
  const { bookmarkId: _bookmark, insertedBreakBefore: _before, insertedBreakAfter: _after, ...attrs } = left.attrs;
  return Object.keys(attrs).every((key) => attrs[key] === right.attrs[key]);
}

function hasInsertedParagraphBreakInRange(doc: ProseMirrorNode, from: number, to: number): boolean {
  let found = false;
  doc.nodesBetween(from, to, (node) => {
    found ||= hasInsertedParagraphBreak(node);
    return !found;
  });
  return found;
}

function insertTrackedContent(transaction: Transaction, content: Fragment, author: string): Transaction {
  const { from, to, empty } = transaction.selection;
  if (!empty) {
    markTrackedDeletion(transaction, from, to, author);
  }
  transaction.insert(to, content);
  return transaction.setSelection(TextSelection.create(transaction.doc, to + content.size));
}

function textInputInheritsRevision(state: EditorState, from: number, to: number): boolean {
  if (!isValidDocumentRange(state.doc, from, to)) {
    return false;
  }
  const start = state.doc.resolve(from);
  const marks = state.storedMarks ?? (from === to ? start.marks() : start.marksAcross(state.doc.resolve(to)));
  return Boolean(marks && supportedSchema.marks.trackedChange.isInSet(marks));
}

export function removeInheritedRevisionFromInput(transaction: Transaction, from: number, text: string): Transaction {
  if (textRangeMatches(transaction.doc, from, from + text.length, text)) {
    transaction.removeMark(from, from + text.length, supportedSchema.marks.trackedChange);
  }
  return transaction;
}

export function recordComposedTextTransaction(
  before: EditorState,
  composedDocument: ProseMirrorNode,
  author = LOCAL_TRACKED_CHANGE_AUTHOR
): Transaction | undefined {
  const edit = composedTextEdit(before, composedDocument);
  if (!edit) {
    return undefined;
  }
  const selection = { from: edit.from, to: edit.to, empty: edit.from === edit.to };
  return edit.text ? recordTextInsertionTransaction(before, edit.text, selection, author) :
    recordSelectedDeletionTransaction(before, selection, author);
}

function composedTextEdit(
  before: EditorState,
  composedDocument: ProseMirrorNode
): { from: number; to: number; text: string } | undefined {
  const start = before.doc.content.findDiffStart(composedDocument.content);
  const end = before.doc.content.findDiffEnd(composedDocument.content);
  if (start === null || !end) {
    return undefined;
  }

  // Prefer the starting selection to disambiguate repeated characters. Some input methods
  // also edit surrounding text, so fall back to the document diff when the selection differs.
  const delta = composedDocument.content.size - before.doc.content.size;
  const diffFrom = Math.min(start, end.a, end.b);
  const extendStart = splitsSurrogatePair(before.doc, diffFrom) || splitsSurrogatePair(composedDocument, diffFrom);
  const extendEnd = splitsSurrogatePair(before.doc, end.a) || splitsSurrogatePair(composedDocument, end.b);
  const candidates = [
    { from: before.selection.from, to: before.selection.to, composedEnd: before.selection.to + delta },
    { from: diffFrom - Number(extendStart), to: end.a + Number(extendEnd), composedEnd: end.b + Number(extendEnd) }
  ];
  for (const { from, to, composedEnd } of candidates) {
    if (!isValidDocumentRange(composedDocument, from, composedEnd) ||
        splitsSurrogatePair(before.doc, from) || splitsSurrogatePair(before.doc, to)) {
      continue;
    }
    const text = composedDocument.textBetween(from, composedEnd, '', () => '');
    if (text !== sanitizeModelText(text) ||
        (composedEnd > from && !textRangeMatches(composedDocument, from, composedEnd, text)) ||
        !before.tr.insertText(text, from, to).doc.eq(composedDocument)) {
      continue;
    }
    return { from, to, text };
  }
  return undefined;
}

function splitsSurrogatePair(doc: ProseMirrorNode, pos: number): boolean {
  return pos > 0 && pos < doc.content.size &&
    /^[\uD800-\uDBFF][\uDC00-\uDFFF]$/.test(doc.textBetween(pos - 1, pos + 1, '', () => ''));
}

export function recordSelectedDeletionTransaction(
  state: EditorState,
  fallbackSelection?: EditorSelectionSnapshot,
  author = LOCAL_TRACKED_CHANGE_AUTHOR
): Transaction | undefined {
  const transaction = transactionWithFallbackSelection(state, fallbackSelection);
  if (transaction.selection.empty) {
    return undefined;
  }
  const { from, to } = transaction.selection;
  markTrackedDeletion(transaction, from, to, author);
  return transaction.setSelection(Selection.near(transaction.doc.resolve(from), -1));
}

export function recordAdjacentDeletionTransaction(
  state: EditorState,
  direction: -1 | 1,
  author = LOCAL_TRACKED_CHANGE_AUTHOR
): Transaction | undefined {
  const cursor = state.selection instanceof TextSelection ? state.selection.$cursor : null;
  if (!cursor || !bookmarkableTextblock(cursor.parent)) {
    return undefined;
  }
  const offset = cursor.parentOffset + (direction < 0 ? -1 : 0);
  if (offset < 0 || offset >= cursor.parent.content.size) {
    return undefined;
  }
  const transaction = state.tr;
  const adjacent = cursor.parent.childAfter(offset);
  if (adjacent.node?.isAtom && !adjacent.node.isText) {
    const position = cursor.start() + adjacent.offset + (direction < 0 ? 0 : adjacent.node.nodeSize);
    return transaction.setSelection(TextSelection.create(transaction.doc, position));
  }
  const grapheme = graphemeAtOffset(cursor.parent, offset);
  if (!grapheme) {
    return transaction;
  }
  const from = cursor.start() + grapheme.index;
  const to = from + grapheme.segment.length;
  markTrackedDeletion(transaction, from, to, author);
  return transaction.setSelection(TextSelection.create(transaction.doc, direction < 0 ? from : to));
}

function graphemesInTextblock(block: ProseMirrorNode): Intl.Segments | undefined {
  return graphemeSegmenter?.segment(block.textBetween(0, block.content.size, '', '\uFFFC'));
}

function graphemeAtOffset(block: ProseMirrorNode, offset: number): Intl.SegmentData | undefined {
  // WebKit can return the preceding cluster from Segments.containing at a surrogate boundary.
  for (const grapheme of graphemesInTextblock(block) ?? []) {
    if (offset < grapheme.index + grapheme.segment.length) {
      return grapheme;
    }
  }
  return undefined;
}

function isGraphemeBoundary(position: ResolvedPos): boolean {
  if (position.parentOffset === 0 || position.parentOffset === position.parent.content.size) {
    return true;
  }
  const grapheme = graphemeAtOffset(position.parent, position.parentOffset);
  return grapheme ? grapheme.index === position.parentOffset : !splitsSurrogatePair(position.doc, position.pos);
}

function markTrackedDeletion(transaction: Transaction, from: number, to: number, author: string): void {
  const deletionMark = trackedChangeMark('deletion', author);
  if (!deletionMark) {
    return;
  }
  transaction.doc.nodesBetween(from, to, (block, pos) => {
    if (!bookmarkableTextblock(block)) {
      return true;
    }
    const segments = graphemesInTextblock(block);
    if (!segments) {
      return false;
    }
    const start = pos + 1;
    const runs: Array<{ from: number; to: number }> = [];
    block.forEach((node, offset) => {
      if (!node.isText || node.marks.some((mark) => mark.type.name === 'trackedChange')) {
        return;
      }
      const left = Math.max(from - start, offset);
      const right = Math.min(to - start, offset + node.nodeSize);
      if (left >= right) {
        return;
      }
      const previous = runs.at(-1);
      if (previous?.to === left) {
        previous.to = right;
      } else {
        runs.push({ from: left, to: right });
      }
    });
    const graphemes = segments[Symbol.iterator]();
    let next = graphemes.next();
    for (const run of runs) {
      // Only mark complete graphemes without an existing revision.
      while (!next.done && next.value.index < run.from) {
        next = graphemes.next();
      }
      if (next.done) {
        break;
      }
      const left = next.value.index;
      let right = left;
      while (!next.done && next.value.index + next.value.segment.length <= run.to) {
        right = next.value.index + next.value.segment.length;
        next = graphemes.next();
      }
      if (left < right) {
        transaction.addMark(start + left, start + right, deletionMark);
      }
    }
    return false;
  });
}

function trackedChangeMark(kind: 'insertion' | 'deletion', author: string): Mark | undefined {
  const markType = supportedSchema.marks.trackedChange;
  if (!markType) {
    return undefined;
  }
  return markType.create({
    id: createEditorTrackedChangeId(),
    kind,
    author: normalizeLocalTrackedChangeAuthor(author),
    createdAt: new Date().toISOString()
  });
}

function insertionMarks(transaction: Transaction, trackedMark: Mark): Mark[] {
  const activeMarks = transaction.storedMarks ?? transaction.selection.$from.marks();
  return [
    ...activeMarks.filter((mark) => mark.type.name !== 'trackedChange'),
    trackedMark
  ];
}

function normalizeLocalTrackedChangeAuthor(author: string): string {
  const normalized = author.replace(/[\u0000-\u001f\u007f]/g, '').trim();
  return normalized.length > 0 && Array.from(normalized).length <= 80
    ? normalized
    : LOCAL_TRACKED_CHANGE_AUTHOR;
}

export function selectedEditorText(
  view: EditorView | undefined,
  fallbackSelection?: EditorSelectionSnapshot
): string {
  if (!view) {
    return '';
  }
  const transaction = transactionWithFallbackSelection(view.state, fallbackSelection);
  if (transaction.selection.empty) {
    return '';
  }
  return transaction.doc.textBetween(transaction.selection.from, transaction.selection.to, '\n', ' ');
}

export function addEditorCommentToSelection(
  view: EditorView | undefined,
  commentId: string,
  fallbackSelection?: EditorSelectionSnapshot
): boolean {
  if (!view) {
    return false;
  }

  restoreEditorSelection(view, fallbackSelection);
  const transaction = addEditorCommentTransaction(view.state, commentId, fallbackSelection);
  if (!transaction) {
    return false;
  }
  view.dispatch(transaction.scrollIntoView());
  view.focus();
  return true;
}

export function addEditorCommentTransaction(
  state: EditorState,
  commentId: string,
  fallbackSelection?: EditorSelectionSnapshot
): Transaction | undefined {
  const markType = supportedSchema.marks.comment;
  const safeId = sanitizeCommentId(commentId);
  if (!markType || !safeId) {
    return undefined;
  }

  const transaction = transactionWithFallbackSelection(state, fallbackSelection);
  const { empty, from, to } = transaction.selection;
  if (empty || transaction.doc.textBetween(from, to, '\n', ' ').trim().length === 0) {
    return undefined;
  }
  return transaction.addMark(from, to, markType.create({ id: safeId }));
}

export function removeEditorCommentFromDocument(
  view: EditorView | undefined,
  commentId: string
): boolean {
  if (!view) {
    return false;
  }
  const transaction = removeEditorCommentTransaction(view.state, commentId);
  if (!transaction) {
    return false;
  }
  view.dispatch(transaction.scrollIntoView());
  view.focus();
  return true;
}

export function removeEditorCommentTransaction(
  state: EditorState,
  commentId: string
): Transaction | undefined {
  const markType = supportedSchema.marks.comment;
  const safeId = sanitizeCommentId(commentId);
  if (!markType || !safeId) {
    return undefined;
  }

  let transaction = state.tr;
  let changed = false;
  state.doc.descendants((node, pos) => {
    if (!node.isText) {
      return true;
    }
    const targetMark = node.marks.find((mark) => mark.type === markType && mark.attrs.id === safeId);
    if (targetMark) {
      transaction = transaction.removeMark(pos, pos + node.nodeSize, targetMark);
      changed = true;
    }
    return true;
  });
  return changed ? transaction : undefined;
}

export function insertEditorNoteReference(
  view: EditorView | undefined,
  noteId: string,
  kind: NoteKind,
  label: string,
  fallbackSelection?: EditorSelectionSnapshot
): boolean {
  if (!view) {
    return false;
  }

  restoreEditorSelection(view, fallbackSelection);
  const transaction = insertEditorNoteReferenceTransaction(view.state, noteId, kind, label, fallbackSelection);
  if (!transaction) {
    return false;
  }
  view.dispatch(transaction.scrollIntoView());
  view.focus();
  return true;
}

export function insertEditorNoteReferenceTransaction(
  state: EditorState,
  noteId: string,
  kind: NoteKind,
  label: string,
  fallbackSelection?: EditorSelectionSnapshot
): Transaction | undefined {
  const nodeType = supportedSchema.nodes.note_reference;
  const safeId = sanitizeNoteId(noteId);
  const safeLabel = sanitizeNoteLabel(label);
  if (!nodeType || !safeId || !safeLabel || (kind !== 'footnote' && kind !== 'endnote')) {
    return undefined;
  }

  let transaction = transactionWithFallbackSelection(state, fallbackSelection);
  const position = transaction.selection.empty ? transaction.selection.from : transaction.selection.to;
  if (!transaction.doc.resolve(position).parent.inlineContent) {
    return undefined;
  }
  const node = nodeType.create({ id: safeId, kind, label: safeLabel });
  transaction = transaction.insert(position, node);
  return transaction.setSelection(TextSelection.create(transaction.doc, position + node.nodeSize));
}

export function removeEditorNoteReferenceFromDocument(
  view: EditorView | undefined,
  noteId: string
): boolean {
  if (!view) {
    return false;
  }
  const transaction = removeEditorNoteReferenceTransaction(view.state, noteId);
  if (!transaction) {
    return false;
  }
  view.dispatch(transaction.scrollIntoView());
  view.focus();
  return true;
}

export function removeEditorNoteReferenceTransaction(
  state: EditorState,
  noteId: string
): Transaction | undefined {
  const nodeType = supportedSchema.nodes.note_reference;
  const safeId = sanitizeNoteId(noteId);
  if (!nodeType || !safeId) {
    return undefined;
  }

  let transaction = state.tr;
  const ranges: Array<{ from: number; to: number }> = [];
  state.doc.descendants((node, pos) => {
    if (node.type === nodeType && node.attrs.id === safeId) {
      ranges.push({ from: pos, to: pos + node.nodeSize });
      return false;
    }
    return true;
  });
  if (ranges.length === 0) {
    return undefined;
  }
  for (const range of ranges.reverse()) {
    transaction = transaction.delete(range.from, range.to);
  }
  return transaction;
}

export function selectEditorCommentRange(view: EditorView | undefined, commentId: string): boolean {
  if (!view) {
    return false;
  }
  const markType = supportedSchema.marks.comment;
  const safeId = sanitizeCommentId(commentId);
  if (!markType || !safeId) {
    return false;
  }
  let range: { from: number; to: number } | undefined;
  view.state.doc.descendants((node, pos) => {
    if (range || !node.isText) {
      return !range;
    }
    if (node.marks.some((mark) => mark.type === markType && mark.attrs.id === safeId)) {
      range = { from: pos, to: pos + node.nodeSize };
      return false;
    }
    return true;
  });
  if (!range) {
    return false;
  }
  view.dispatch(view.state.tr.setSelection(TextSelection.create(view.state.doc, range.from, range.to)).scrollIntoView());
  view.focus();
  return true;
}

export function selectEditorTrackedChangeRange(view: EditorView | undefined, changeId: string): boolean {
  if (!view) {
    return false;
  }
  const markType = supportedSchema.marks.trackedChange;
  if (!markType || !/^chg-[A-Za-z0-9_-]+$/.test(changeId)) {
    return false;
  }
  let range: { from: number; to: number } | undefined;
  let boundary: number | undefined;
  view.state.doc.descendants((node, pos) => {
    if (boundary === undefined && node.attrs.insertedBreakBefore?.id === changeId) {
      boundary = pos + 1;
    }
    if (range || !node.isText) {
      return !range;
    }
    if (node.marks.some((mark) => mark.type === markType && mark.attrs.id === changeId)) {
      range = { from: pos, to: pos + node.nodeSize };
      return false;
    }
    return true;
  });
  if (!range && boundary !== undefined) {
    range = { from: boundary, to: boundary };
  }
  if (!range) {
    return false;
  }
  view.dispatch(view.state.tr.setSelection(TextSelection.create(view.state.doc, range.from, range.to)).scrollIntoView());
  view.focus();
  return true;
}

export function setEditorBlockBookmark(
  view: EditorView | undefined,
  bookmarkId: string,
  fallbackSelection?: EditorSelectionSnapshot
): boolean {
  if (!view) {
    return false;
  }

  restoreEditorSelection(view, fallbackSelection);
  const transaction = setEditorBlockBookmarkTransaction(view.state, bookmarkId, fallbackSelection);
  if (!transaction) {
    return false;
  }
  view.dispatch(transaction.scrollIntoView());
  view.focus();
  return true;
}

export function setEditorBlockBookmarkTransaction(
  state: EditorState,
  bookmarkId: string,
  fallbackSelection?: EditorSelectionSnapshot
): Transaction | undefined {
  const safeBookmarkId = sanitizeBookmarkId(bookmarkId);
  if (!safeBookmarkId) {
    return undefined;
  }

  let transaction = transactionWithFallbackSelection(state, fallbackSelection);
  const selected = selectedTextblock(transaction);
  if (!selected || !bookmarkableTextblock(selected.node) || selected.node.attrs.insertedBreakBefore) {
    return undefined;
  }
  if (selected.node.attrs.bookmarkId === safeBookmarkId) {
    return undefined;
  }
  return transaction.setNodeMarkup(
    selected.pos,
    selected.node.type,
    { ...selected.node.attrs, bookmarkId: safeBookmarkId },
    selected.node.marks
  );
}

export function removeEditorBlockBookmark(
  view: EditorView | undefined,
  fallbackSelection?: EditorSelectionSnapshot
): boolean {
  if (!view) {
    return false;
  }

  restoreEditorSelection(view, fallbackSelection);
  const transaction = removeEditorBlockBookmarkTransaction(view.state, fallbackSelection);
  if (!transaction) {
    return false;
  }
  view.dispatch(transaction.scrollIntoView());
  view.focus();
  return true;
}

export function removeEditorBlockBookmarkTransaction(
  state: EditorState,
  fallbackSelection?: EditorSelectionSnapshot
): Transaction | undefined {
  let transaction = transactionWithFallbackSelection(state, fallbackSelection);
  const selected = selectedTextblock(transaction);
  if (!selected || !bookmarkableTextblock(selected.node) || !selected.node.attrs.bookmarkId) {
    return undefined;
  }
  return transaction.setNodeMarkup(
    selected.pos,
    selected.node.type,
    { ...selected.node.attrs, bookmarkId: null },
    selected.node.marks
  );
}

export function setEditorBlockType(
  view: EditorView | undefined,
  blockName: SupportedBlockName,
  attrs: Record<string, string | number> = {},
  fallbackSelection?: EditorSelectionSnapshot
): boolean {
  if (!view) {
    return false;
  }

  restoreEditorSelection(view, fallbackSelection);
  const nodeType = supportedSchema.nodes[blockName];
  if (!nodeType) {
    return false;
  }

  const transaction = setEditorBlockTypeTransaction(view.state, blockName, attrs, fallbackSelection);
  if (!transaction) {
    return false;
  }

  view.dispatch(transaction.scrollIntoView());
  view.focus();
  return true;
}

export function setEditorBlockTypeTransaction(
  state: EditorState,
  blockName: SupportedBlockName,
  attrs: Record<string, string | number> = {},
  fallbackSelection?: EditorSelectionSnapshot
): Transaction | undefined {
  const nodeType = supportedSchema.nodes[blockName];
  if (!nodeType) {
    return undefined;
  }

  let transaction = transactionWithFallbackSelection(state, fallbackSelection);
  const { from, to } = selectedTextblockRange(transaction);
  if (hasInsertedParagraphBreakInRange(transaction.doc, from, to)) {
    return undefined;
  }
  let changed = false;

  transaction.doc.nodesBetween(from, to, (node, pos) => {
    if (!node.isTextblock) {
      return true;
    }
    const nextAttrs = attrsWithPreservedBookmark(node.attrs, attrs);
    if (node.type !== nodeType || JSON.stringify(node.attrs) !== JSON.stringify(nextAttrs)) {
      transaction = transaction.setNodeMarkup(pos, nodeType, nextAttrs);
      changed = true;
    }
    return false;
  });

  if (!changed) {
    return undefined;
  }

  return transaction;
}

export function setEditorTextStyle(
  view: EditorView | undefined,
  attrs: SupportedTextStyleAttrs,
  fallbackSelection?: EditorSelectionSnapshot
): boolean {
  if (!view) {
    return false;
  }

  restoreEditorSelection(view, fallbackSelection);
  const transaction = setEditorTextStyleTransaction(view.state, attrs, fallbackSelection);
  if (!transaction) {
    return false;
  }
  view.dispatch(transaction.scrollIntoView());
  view.focus();
  return true;
}

export function setEditorTextStyleTransaction(
  state: EditorState,
  attrs: SupportedTextStyleAttrs,
  fallbackSelection?: EditorSelectionSnapshot
): Transaction | undefined {
  const markType = supportedSchema.marks.textStyle;
  if (!markType) {
    return undefined;
  }

  let transaction = transactionWithFallbackSelection(state, fallbackSelection);
  const { empty, from, to } = transaction.selection;
  const normalized = compactTextStyleAttrs(attrs);
  if (Object.keys(normalized).length === 0) {
    return undefined;
  }
  const currentAttrs = textStyleAttrsNearSelection(transaction, markType);
  const nextAttrs = { ...currentAttrs, ...normalized };

  if (empty) {
    const current = markType.isInSet(transaction.storedMarks ?? transaction.selection.$from.marks());
    transaction = current ? transaction.removeStoredMark(markType) : transaction;
    transaction = transaction.addStoredMark(markType.create(nextAttrs));
  } else {
    transaction = transaction.removeMark(from, to, markType).addMark(from, to, markType.create(nextAttrs));
  }

  return transaction;
}

export function setEditorParagraphFormat(
  view: EditorView | undefined,
  attrs: SupportedParagraphAttrs,
  fallbackSelection?: EditorSelectionSnapshot
): boolean {
  if (!view) {
    return false;
  }

  restoreEditorSelection(view, fallbackSelection);
  const transaction = setEditorParagraphFormatTransaction(view.state, attrs, fallbackSelection);
  if (!transaction) {
    return false;
  }
  view.dispatch(transaction.scrollIntoView());
  view.focus();
  return true;
}

export function setEditorParagraphFormatTransaction(
  state: EditorState,
  attrs: SupportedParagraphAttrs,
  fallbackSelection?: EditorSelectionSnapshot
): Transaction | undefined {
  let transaction = transactionWithFallbackSelection(state, fallbackSelection);
  const { from, to } = selectedTextblockRange(transaction);
  if (hasInsertedParagraphBreakInRange(transaction.doc, from, to)) {
    return undefined;
  }
  let changed = false;

  transaction.doc.nodesBetween(from, to, (node, pos) => {
    if (node.type.name !== 'paragraph') {
      return true;
    }
    const nextAttrs = { ...node.attrs, ...compactParagraphAttrs(attrs) };
    if (JSON.stringify(node.attrs) !== JSON.stringify(nextAttrs)) {
      transaction = transaction.setNodeMarkup(pos, node.type, nextAttrs, node.marks);
      changed = true;
    }
    return false;
  });

  return changed ? transaction : undefined;
}

export function setSelectedImageAttrs(
  view: EditorView | undefined,
  attrs: SupportedImageAttrs,
  fallbackSelection?: EditorSelectionSnapshot
): boolean {
  if (!view) {
    return false;
  }

  const transaction = setSelectedImageAttrsTransaction(view.state, attrs, fallbackSelection);
  if (!transaction) {
    return false;
  }
  view.dispatch(transaction.scrollIntoView());
  view.focus();
  return true;
}

export function setSelectedImageAttrsTransaction(
  state: EditorState,
  attrs: SupportedImageAttrs,
  fallbackSelection?: EditorSelectionSnapshot
): Transaction | undefined {
  let transaction = state.tr;
  const selected = selectedImageNode(transaction, fallbackSelection);
  if (!selected) {
    return undefined;
  }

  const nextAttrs = {
    ...selected.node.attrs,
    ...compactImageAttrs(attrs)
  };
  if (JSON.stringify(selected.node.attrs) === JSON.stringify(nextAttrs)) {
    return undefined;
  }
  return transaction.setNodeMarkup(selected.pos, selected.node.type, nextAttrs, selected.node.marks);
}

export function setSelectedTableCellAttrs(
  view: EditorView | undefined,
  attrs: SupportedTableCellAttrs,
  fallbackSelection?: EditorSelectionSnapshot
): boolean {
  if (!view) {
    return false;
  }

  const transaction = setSelectedTableCellAttrsTransaction(view.state, attrs, fallbackSelection);
  if (!transaction) {
    return false;
  }
  view.dispatch(transaction.scrollIntoView());
  view.focus();
  return true;
}

export function setSelectedTableCellAttrsTransaction(
  state: EditorState,
  attrs: SupportedTableCellAttrs,
  fallbackSelection?: EditorSelectionSnapshot
): Transaction | undefined {
  let transaction = transactionWithFallbackSelection(state, fallbackSelection);
  const context = selectedEditableTableContext(transaction);
  if (!context) {
    return undefined;
  }

  const nextAttrs = {
    ...context.cell.node.attrs,
    ...compactTableCellAttrs(attrs)
  };
  if (JSON.stringify(context.cell.node.attrs) === JSON.stringify(nextAttrs)) {
    return undefined;
  }
  return transaction.setNodeMarkup(context.cell.pos, context.cell.node.type, nextAttrs, context.cell.node.marks);
}

export function setSelectedTableColumnWidth(
  view: EditorView | undefined,
  widthPercent: number,
  fallbackSelection?: EditorSelectionSnapshot
): boolean {
  if (!view) {
    return false;
  }

  restoreEditorSelection(view, fallbackSelection);
  const transaction = setSelectedTableColumnWidthTransaction(view.state, widthPercent, fallbackSelection);
  if (!transaction) {
    return false;
  }
  view.dispatch(transaction.scrollIntoView());
  view.focus();
  return true;
}

export function setSelectedTableColumnWidthTransaction(
  state: EditorState,
  widthPercent: number,
  fallbackSelection?: EditorSelectionSnapshot
): Transaction | undefined {
  let transaction = transactionWithFallbackSelection(state, fallbackSelection);
  const context = selectedEditableTableContext(transaction);
  if (!context) {
    return undefined;
  }

  const currentWidths = effectiveTableColumnWidths(context.table.node.attrs.columnWidths, context.columns);
  const requestedWidth = clampTableColumnWidthPerMille(Math.round(Number(widthPercent) * 10), context.columns);
  const nextWidths = withSelectedTableColumnWidth(currentWidths, context.cellIndex, requestedWidth);
  if (tableColumnWidthsEqual(currentWidths, nextWidths)) {
    return undefined;
  }
  return transaction.setNodeMarkup(
    context.table.pos,
    context.table.node.type,
    tableAttrsWithColumnWidths(context.table.node.attrs, nextWidths),
    context.table.node.marks
  );
}

export function imageScalePercentFromResizeDrag(snapshot: ImageResizeDragSnapshot): number {
  const initialWidth = Math.max(1, snapshot.initialWidthPx);
  const nextWidth = initialWidth + snapshot.deltaXPx;
  const ratio = nextWidth / initialWidth;
  return normalizeImageScale(snapshot.initialScalePercent * ratio);
}

export function clearEditorDirectFormatting(
  view: EditorView | undefined,
  fallbackSelection?: EditorSelectionSnapshot
): boolean {
  if (!view) {
    return false;
  }

  restoreEditorSelection(view, fallbackSelection);
  const transaction = clearEditorDirectFormattingTransaction(view.state, fallbackSelection);
  if (!transaction) {
    return false;
  }
  view.dispatch(transaction.scrollIntoView());
  view.focus();
  return true;
}

export function clearEditorDirectFormattingTransaction(
  state: EditorState,
  fallbackSelection?: EditorSelectionSnapshot
): Transaction | undefined {
  let transaction = transactionWithFallbackSelection(state, fallbackSelection);
  const { from, to } = transaction.selection;
  let changed = false;

  if (transaction.selection.empty) {
    for (const markType of Object.values(supportedSchema.marks)) {
      if (markType.name === 'link' || markType.name === 'comment' || markType.name === 'trackedChange') {
        continue;
      }
      transaction = transaction.removeStoredMark(markType);
    }
  } else {
    for (const markType of Object.values(supportedSchema.marks)) {
      if (markType.name === 'link' || markType.name === 'comment' || markType.name === 'trackedChange') {
        continue;
      }
      transaction = transaction.removeMark(from, to, markType);
    }
    changed = true;
  }

  const blockRange = selectedTextblockRange(transaction);
  transaction.doc.nodesBetween(blockRange.from, blockRange.to, (node, pos) => {
    if (node.type.name !== 'paragraph') {
      return true;
    }
    if (hasInsertedParagraphBreak(node)) {
      return false;
    }
    const nextAttrs = {
      style: node.attrs.style || 'body',
      bookmarkId: node.attrs.bookmarkId ?? null,
      align: null,
      lineSpacing: null,
      spacingBefore: null,
      spacingAfter: null,
      indentStart: null,
      indentEnd: null,
      firstLineIndent: null
    };
    if (JSON.stringify(node.attrs) !== JSON.stringify(nextAttrs)) {
      transaction = transaction.setNodeMarkup(pos, node.type, nextAttrs, node.marks);
      changed = true;
    }
    return false;
  });

  return changed ? transaction : undefined;
}

export function toggleEditorList(
  view: EditorView | undefined,
  listName: SupportedListName,
  fallbackSelection?: EditorSelectionSnapshot
): boolean {
  if (!view) {
    return false;
  }

  restoreEditorSelection(view, fallbackSelection);
  const transaction = toggleEditorListTransaction(view.state, listName, fallbackSelection);
  if (!transaction) {
    return false;
  }
  view.dispatch(transaction.scrollIntoView());
  view.focus();
  return true;
}

export function toggleEditorListTransaction(
  state: EditorState,
  listName: SupportedListName,
  fallbackSelection?: EditorSelectionSnapshot
): Transaction | undefined {
  let transaction = transactionWithFallbackSelection(state, fallbackSelection);
  const listType = supportedSchema.nodes[listName];
  const itemType = supportedSchema.nodes.list_item;
  const paragraphType = supportedSchema.nodes.paragraph;
  if (!listType || !itemType || !paragraphType) {
    return undefined;
  }

  const { from, to } = selectedTopLevelRange(transaction);
  const topLevelNodes: Array<{ node: ProseMirrorNode; pos: number }> = [];
  transaction.doc.nodesBetween(from, to, (node, pos, parent) => {
    if (parent === transaction.doc) {
      topLevelNodes.push({ node, pos });
      return false;
    }
    return true;
  });

  if (topLevelNodes.length === 0 || topLevelNodes.some(({ node }) => hasInsertedParagraphBreak(node))) {
    return undefined;
  }

  if (topLevelNodes.length === 1 && topLevelNodes[0].node.type === listType) {
    const blocks: ProseMirrorNode[] = [];
    topLevelNodes[0].node.forEach((item) => {
      item.forEach((child) => {
        blocks.push(child.isTextblock ? child : paragraphType.create({ style: 'body' }, child.content));
      });
    });
    if (blocks.length === 0) {
      return undefined;
    }
    return transaction.replaceWith(from, to, blocks);
  }

  const items = topLevelNodes
    .filter(({ node }) => node.isTextblock)
    .map(({ node }) =>
      itemType.create(
        { level: 1 },
        paragraphType.create(
          {
            style: node.type.name === 'paragraph' ? node.attrs.style || 'body' : 'body',
            bookmarkId: node.attrs.bookmarkId ?? null
          },
          node.content
        )
      )
    );
  if (items.length === 0) {
    return undefined;
  }

  const definitionId = listName === 'ordered_list' ? '900w-ordered' : '900w-unordered';
  return transaction.replaceWith(from, to, listType.create({ definitionId }, items));
}

export function adjustSelectedListLevel(
  view: EditorView | undefined,
  delta: number,
  fallbackSelection?: EditorSelectionSnapshot
): boolean {
  if (!view) {
    return false;
  }

  restoreEditorSelection(view, fallbackSelection);
  const transaction = adjustSelectedListLevelTransaction(view.state, delta, fallbackSelection);
  if (!transaction) {
    return false;
  }
  view.dispatch(transaction.scrollIntoView());
  view.focus();
  return true;
}

export function adjustSelectedListLevelTransaction(
  state: EditorState,
  delta: number,
  fallbackSelection?: EditorSelectionSnapshot
): Transaction | undefined {
  let transaction = transactionWithFallbackSelection(state, fallbackSelection);
  const { from, to } = transaction.selection;
  let changed = false;
  transaction.doc.nodesBetween(from, to, (node, pos) => {
    if (node.type.name !== 'list_item') {
      return true;
    }
    const nextLevel = Math.min(8, Math.max(1, Number(node.attrs.level || 1) + delta));
    if (nextLevel !== node.attrs.level) {
      transaction = transaction.setNodeMarkup(pos, node.type, { ...node.attrs, level: nextLevel }, node.marks);
      changed = true;
    }
    return false;
  });

  return changed ? transaction : undefined;
}

export function canInsertPageBreak(
  view: EditorView | undefined,
  fallbackSelection?: EditorSelectionSnapshot
): boolean {
  return Boolean(view?.editable && !view.composing && pageBreakCursor(view.state, fallbackSelection));
}

export function insertPageBreak(
  view: EditorView | undefined,
  fallbackSelection?: EditorSelectionSnapshot
): boolean {
  if (!view?.editable || view.composing) {
    return false;
  }
  const transaction = insertPageBreakTransaction(view.state, fallbackSelection);
  if (!transaction) {
    return false;
  }
  view.dispatch(transaction.scrollIntoView());
  view.focus();
  return true;
}

export function insertPageBreakTransaction(
  state: EditorState,
  fallbackSelection?: EditorSelectionSnapshot
): Transaction | undefined {
  const cursor = pageBreakCursor(state, fallbackSelection);
  if (!cursor) {
    return undefined;
  }

  const transaction = state.tr;
  const pageBreak = supportedSchema.nodes.page_break.create();
  let position = cursor.before();
  if (cursor.parentOffset === cursor.parent.content.size && cursor.parentOffset > 0) {
    position = cursor.after();
  } else if (cursor.parentOffset > 0) {
    // Keep an existing bookmark on the original (left) half only.
    transaction.split(cursor.pos, 1, [{ type: cursor.parent.type, attrs: { ...cursor.parent.attrs, bookmarkId: null } }]);
    position = cursor.pos + 1;
  }
  transaction.insert(position, pageBreak);

  const afterBreak = position + pageBreak.nodeSize;
  if (!transaction.doc.resolve(afterBreak).nodeAfter?.isTextblock) {
    transaction.insert(afterBreak, supportedSchema.nodes.paragraph.create());
  }
  return transaction.setSelection(TextSelection.create(transaction.doc, afterBreak + 1));
}

export function removePageBreakTransaction(state: EditorState, direction: -1 | 1): Transaction | undefined {
  const { doc, selection } = state;
  const pageBreak = supportedSchema.nodes.page_break;
  const cursor = selection instanceof TextSelection ? selection.$cursor : null;
  let position: number;
  let marker: ProseMirrorNode | null;
  if (selection instanceof NodeSelection && selection.$from.depth === 0) {
    position = selection.from;
    marker = selection.node;
  } else if (
    cursor?.depth === 1 && bookmarkableTextblock(cursor.parent) &&
    cursor.parentOffset === (direction < 0 ? 0 : cursor.parent.content.size)
  ) {
    marker = doc.maybeChild(cursor.index(0) + direction);
    position = direction < 0 ? cursor.before() - (marker?.nodeSize ?? 0) : cursor.after();
  } else {
    return undefined;
  }
  if (marker?.type !== pageBreak) {
    return undefined;
  }

  const end = position + marker.nodeSize;
  const transaction = doc.childCount === 1
    ? state.tr.replaceWith(position, end, supportedSchema.nodes.paragraph.create())
    : state.tr.delete(position, end);
  if (selection instanceof NodeSelection) {
    transaction.setSelection(Selection.near(transaction.doc.resolve(position), direction));
  }
  return transaction;
}

function pageBreakCursor(state: EditorState, fallbackSelection?: EditorSelectionSnapshot): ResolvedPos | null {
  let cursor: ResolvedPos | null = null;
  if (fallbackSelection) {
    const { from, to } = fallbackSelection;
    if (fallbackSelection.empty && from === to && isValidDocumentRange(state.doc, from, to)) {
      cursor = state.doc.resolve(from);
    }
  } else if (state.selection instanceof TextSelection) {
    cursor = state.selection.$cursor;
  }
  if (!cursor || cursor.depth !== 1 || !cursor.parent.isTextblock || hasInsertedParagraphBreak(cursor.parent)) {
    return null;
  }

  // A programmatic selection can fall between the UTF-16 halves of one character.
  const adjacent = (cursor.nodeBefore?.text?.at(-1) ?? '') + (cursor.nodeAfter?.text?.[0] ?? '');
  return /[\uD800-\uDBFF][\uDC00-\uDFFF]/.test(adjacent) ? null : cursor;
}

export function insertDefaultTable(
  view: EditorView | undefined,
  fallbackSelection?: EditorSelectionSnapshot
): boolean {
  return insertTable(view, 2, 2, fallbackSelection);
}

export function insertTable(
  view: EditorView | undefined,
  rows: number,
  columns: number,
  fallbackSelection?: EditorSelectionSnapshot
): boolean {
  if (!view) {
    return false;
  }

  restoreEditorSelection(view, fallbackSelection);
  const transaction = insertTableTransaction(view.state, rows, columns, fallbackSelection);
  if (!transaction) {
    return false;
  }
  view.dispatch(transaction.scrollIntoView());
  view.focus();
  return true;
}

export function insertDefaultTableTransaction(
  state: EditorState,
  fallbackSelection?: EditorSelectionSnapshot
): Transaction | undefined {
  return insertTableTransaction(state, 2, 2, fallbackSelection);
}

export function insertTableTransaction(
  state: EditorState,
  rows: number,
  columns: number,
  fallbackSelection?: EditorSelectionSnapshot
): Transaction | undefined {
  const table = createTableNode(rows, columns);
  if (!table) {
    return undefined;
  }

  let transaction = transactionWithFallbackSelection(state, fallbackSelection);
  const range = selectedTopLevelRange(transaction);
  const selected = topLevelNodesInRange(transaction, range.from, range.to);
  if (selected.some(({ node }) => hasInsertedParagraphBreak(node))) {
    return undefined;
  }
  let from = range.from;
  let to = range.to;

  if (transaction.selection.empty) {
    const selectedNode = selected.length === 1 ? selected[0].node : undefined;
    if (!selectedNode || !isEmptyParagraphNode(selectedNode)) {
      from = range.to;
      to = range.to;
    }
  } else if (!selectionCoversTopLevelContent(transaction, range.from, range.to)) {
    from = range.to;
    to = range.to;
  }

  transaction = transaction.replaceWith(from, to, table);
  const cursor = firstTextblockStartBetween(transaction.doc, from, from + table.nodeSize);
  if (cursor !== undefined) {
    transaction = transaction.setSelection(TextSelection.create(transaction.doc, cursor));
  }
  return transaction;
}

export function editTableStructure(
  view: EditorView | undefined,
  action: SupportedTableEditAction,
  fallbackSelection?: EditorSelectionSnapshot
): boolean {
  if (!view) {
    return false;
  }

  restoreEditorSelection(view, fallbackSelection);
  const transaction = editTableStructureTransaction(view.state, action, fallbackSelection);
  if (!transaction) {
    return false;
  }
  view.dispatch(transaction.scrollIntoView());
  view.focus();
  return true;
}

export function editTableStructureTransaction(
  state: EditorState,
  action: SupportedTableEditAction,
  fallbackSelection?: EditorSelectionSnapshot
): Transaction | undefined {
  let transaction = transactionWithFallbackSelection(state, fallbackSelection);
  const context = selectedEditableTableContext(transaction);
  if (!context) {
    return undefined;
  }

  if (action === 'delete_table') {
    return deleteSelectedTable(transaction, context);
  }

  const { table, rowIndex, cellIndex } = context;
  const rows = nodeChildren(table.node);
  const rowCount = rows.length;
  const columnCount = context.columns;

  if (action === 'add_row_above' || action === 'add_row_below') {
    if (rowCount >= MAX_TABLE_ROWS) {
      return undefined;
    }
    const insertionIndex = action === 'add_row_above' ? rowIndex : rowIndex + 1;
    const nextRows = [
      ...rows.slice(0, insertionIndex),
      createEmptyTableRow(columnCount),
      ...rows.slice(insertionIndex)
    ];
    return replaceSelectedTable(transaction, context, nextRows, insertionIndex, cellIndex);
  }

  if (action === 'delete_row') {
    if (rowCount <= MIN_TABLE_ROWS) {
      return undefined;
    }
    const nextRows = rows.filter((_, index) => index !== rowIndex);
    return replaceSelectedTable(
      transaction,
      context,
      nextRows,
      Math.min(rowIndex, nextRows.length - 1),
      Math.min(cellIndex, columnCount - 1)
    );
  }

  if (action === 'add_column_left' || action === 'add_column_right') {
    if (columnCount >= MAX_TABLE_COLUMNS) {
      return undefined;
    }
    const insertionIndex = action === 'add_column_left' ? cellIndex : cellIndex + 1;
    const nextRows = rows.map((row) => {
      const cells = nodeChildren(row);
      return row.type.create(row.attrs, [
        ...cells.slice(0, insertionIndex),
        createEmptyTableCell(),
        ...cells.slice(insertionIndex)
      ], row.marks);
    });
    return replaceSelectedTable(
      transaction,
      context,
      nextRows,
      rowIndex,
      insertionIndex,
      tableAttrsWithColumnWidths(
        context.table.node.attrs,
        tableColumnWidthsAfterInsert(context.table.node.attrs.columnWidths, columnCount, insertionIndex)
      )
    );
  }

  if (action === 'delete_column') {
    if (columnCount <= MIN_TABLE_COLUMNS) {
      return undefined;
    }
    const nextRows = rows.map((row) => {
      const cells = nodeChildren(row).filter((_, index) => index !== cellIndex);
      return row.type.create(row.attrs, cells, row.marks);
    });
    return replaceSelectedTable(
      transaction,
      context,
      nextRows,
      rowIndex,
      Math.min(cellIndex, columnCount - 2),
      tableAttrsWithColumnWidths(
        context.table.node.attrs,
        tableColumnWidthsAfterDelete(context.table.node.attrs.columnWidths, columnCount, cellIndex)
      )
    );
  }

  return undefined;
}

export function continueListOnEnterTransaction(
  state: EditorState,
  fallbackSelection?: EditorSelectionSnapshot
): Transaction | undefined {
  let transaction = transactionWithFallbackSelection(state, fallbackSelection);
  const selection = keyboardTextblockSelection(transaction);
  if (!selection) {
    return undefined;
  }

  const context = selectedListPositionContext(selection.$from);
  if (!context || context.textblock.node.type.name !== 'paragraph') {
    return undefined;
  }

  const paragraph = context.textblock.node;
  const itemBlocks = nodeChildren(context.item.node);
  const paragraphIndex = itemBlocks.findIndex((node) => node === paragraph);
  if (paragraphIndex < 0) {
    return undefined;
  }

  if (paragraph.content.size === 0 && itemBlocks.length === 1) {
    return exitEmptyListItem(transaction, context);
  }

  const [beforeParagraph, afterParagraph] = splitTextblock(
    paragraph,
    selection.$from.parentOffset,
    selection.$to.parentOffset
  );
  const beforeBlocks = [...itemBlocks.slice(0, paragraphIndex), beforeParagraph];
  const afterBlocks = [afterParagraph, ...itemBlocks.slice(paragraphIndex + 1)];
  const items = nodeChildren(context.list.node);
  const nextItems = [
    ...items.slice(0, context.itemIndex),
    context.item.node.type.create(context.item.node.attrs, beforeBlocks, context.item.node.marks),
    context.item.node.type.create(context.item.node.attrs, afterBlocks, context.item.node.marks),
    ...items.slice(context.itemIndex + 1)
  ];
  const nextList = context.list.node.type.create(context.list.node.attrs, nextItems, context.list.node.marks);
  transaction = transaction.replaceWith(context.list.pos, context.list.pos + context.list.node.nodeSize, nextList);

  const cursor = listItemParagraphStart(transaction.doc, context.list.pos, context.itemIndex + 1);
  if (cursor !== undefined) {
    transaction = transaction.setSelection(TextSelection.create(transaction.doc, cursor));
  }
  return transaction;
}

export function splitEditorTextblockTransaction(state: EditorState): Transaction | undefined {
  const transaction = state.tr;
  const selection = keyboardTextblockSelection(transaction);
  if (!selection || hasInsertedParagraphBreak(selection.$from.parent)) {
    return undefined;
  }
  const { $from, $to } = selection;
  const parentDepth = $from.depth - 1;
  const index = $from.index(parentDepth);
  const [left, right] = splitTextblock($from.parent, $from.parentOffset, $to.parentOffset);
  const replacement = Fragment.fromArray([left, right]);
  if (!$from.node(parentDepth).canReplace(index, index + 1, replacement)) {
    return undefined;
  }

  const start = $from.before();
  transaction.replaceWith(start, $from.after(), replacement);
  return transaction.setSelection(TextSelection.create(transaction.doc, start + left.nodeSize + 1));
}

export function insertEditorLineBreakTransaction(
  state: EditorState,
  tracking?: CreateEditorOptions['trackChanges']
): Transaction | undefined {
  const transaction = state.tr;
  const selection = keyboardTextblockSelection(transaction);
  if (!selection) {
    return undefined;
  }
  if (tracking?.recording) {
    return selection.empty ? recordTextInsertionTransaction(state, '\n', undefined, tracking.author) : undefined;
  }
  return removeInheritedRevisionFromInput(transaction.insertText('\n', selection.from, selection.to), selection.from, '\n');
}

export function joinAdjacentEditorTextblocksTransaction(
  state: EditorState,
  direction: -1 | 1
): Transaction | undefined {
  const transaction = state.tr;
  const selection = keyboardTextblockSelection(transaction);
  if (!selection?.empty) {
    return undefined;
  }
  const { $from } = selection;
  const current = $from.parent;
  if ($from.parentOffset !== (direction < 0 ? 0 : current.content.size)) {
    return undefined;
  }

  const parent = $from.node($from.depth - 1);
  const currentIndex = $from.index($from.depth - 1);
  const neighborIndex = currentIndex + direction;
  const neighbor = parent.maybeChild(neighborIndex);
  if (!neighbor || !bookmarkableTextblock(neighbor)) {
    return undefined;
  }
  const [left, right] = direction < 0 ? [neighbor, current] : [current, neighbor];
  if (hasInsertedParagraphBreak(left) || hasInsertedParagraphBreak(right) ||
      (left.attrs.bookmarkId && right.attrs.bookmarkId && left.attrs.bookmarkId !== right.attrs.bookmarkId)) {
    return undefined;
  }
  const styleSource = left.content.size === 0 ? right : left;
  const bookmarkId = left.attrs.bookmarkId ?? right.attrs.bookmarkId;
  const joined = styleSource.type.create(
    { ...styleSource.attrs, bookmarkId },
    left.content.append(right.content),
    styleSource.marks
  );
  const leftIndex = Math.min(currentIndex, neighborIndex);
  if (!parent.canReplaceWith(leftIndex, leftIndex + 2, joined.type)) {
    return undefined;
  }

  const start = direction < 0 ? $from.before() - left.nodeSize : $from.before();
  transaction.replaceWith(start, start + left.nodeSize + right.nodeSize, joined);
  return transaction.setSelection(TextSelection.create(transaction.doc, start + 1 + left.content.size));
}

export function moveToAdjacentTableCellTransaction(
  state: EditorState,
  direction: -1 | 1
): Transaction | undefined {
  const transaction = state.tr;
  const context = selectedEditableTableContext(transaction);
  if (!context || tablePositionContext(transaction.selection.$to)?.cell.pos !== context.cell.pos) {
    return undefined;
  }
  const next = context.rowIndex * context.columns + context.cellIndex + direction;
  if (next < 0 || next >= context.rows * context.columns) {
    // Let the browser move focus out of the editor at the table boundaries.
    return undefined;
  }
  const start = tableCellTextblockStart(
    transaction.doc,
    context.table.pos,
    Math.floor(next / context.columns),
    next % context.columns
  );
  return start === undefined ? undefined : transaction.setSelection(TextSelection.create(transaction.doc, start));
}

function keyboardTextblockSelection(transaction: Transaction): TextSelection | undefined {
  const selection = transaction.selection;
  if (!(selection instanceof TextSelection) ||
      !selection.$from.sameParent(selection.$to) ||
      !bookmarkableTextblock(selection.$from.parent)) {
    return undefined;
  }
  const table = tablePositionContext(selection.$from);
  return table && !editableRectangularTable(table.table.node) ? undefined : selection;
}

function splitTextblock(node: ProseMirrorNode, from: number, to: number): [ProseMirrorNode, ProseMirrorNode] {
  const left = node.content.cut(0, from);
  const right = node.content.cut(to);
  const keepBookmarkOnRight = left.size === 0 && right.size > 0;
  const splitBeforeHeading = node.type === supportedSchema.nodes.heading && keepBookmarkOnRight;
  const splitAfterHeading = node.type === supportedSchema.nodes.heading && right.size === 0;
  return [
    splitBeforeHeading
      ? supportedSchema.nodes.paragraph.create()
      : node.type.create({ ...node.attrs, bookmarkId: keepBookmarkOnRight ? null : node.attrs.bookmarkId }, left, node.marks),
    splitAfterHeading
      ? supportedSchema.nodes.paragraph.create()
      : node.type.create({ ...node.attrs, bookmarkId: keepBookmarkOnRight ? node.attrs.bookmarkId : null }, right, node.marks)
  ];
}

export function pastePlainTextAsBlocksTransaction(
  state: EditorState,
  text: string,
  fallbackSelection?: EditorSelectionSnapshot
): Transaction | undefined {
  if (!hasPlainTextLineBreak(text)) {
    return undefined;
  }

  const parsed = parsePlainTextBlocks(sanitizeModelText(text));
  if (parsed.length === 0) {
    return undefined;
  }

  const transaction = transactionWithFallbackSelection(state, fallbackSelection);
  const { from, to } = selectedTopLevelRange(transaction);
  const selected = topLevelNodesInRange(transaction, from, to);
  if (transaction.selection.empty) {
    if (selected.length !== 1 || !selected[0].node.isTextblock || selected[0].node.textContent.trim().length > 0) {
      return undefined;
    }
  } else if (!selectionCoversTopLevelContent(transaction, from, to)) {
    return undefined;
  }
  return transaction.replaceWith(from, to, Fragment.fromArray(parsed));
}

export function smartTypingInputTransaction(
  state: EditorState,
  from: number,
  to: number,
  text: string,
  settings: SmartTypingSettings | undefined
): Transaction | undefined {
  if (!smartTypingEnabled(settings) || from !== to || text.length === 0 || text.length > 2) {
    return undefined;
  }
  if (!isValidDocumentRange(state.doc, from, to)) {
    return undefined;
  }

  const $from = state.doc.resolve(from);
  const parent = $from.parent;
  if (!parent.isTextblock) {
    return undefined;
  }

  const textBefore = parent.textBetween(0, $from.parentOffset, '', '');
  const textAfter = parent.textBetween($from.parentOffset, parent.content.size, '', '');
  const replacement = smartTypingReplacement({
    settings,
    text,
    textBefore,
    textAfter
  });
  if (!replacement) {
    return undefined;
  }

  const replaceFrom = from - replacement.replaceBefore;
  if (replaceFrom < 0 || !isValidDocumentRange(state.doc, replaceFrom, to) ||
      state.doc.rangeHasMark(replaceFrom, to, supportedSchema.marks.trackedChange)) {
    return undefined;
  }
  if (replacement.listTrigger) {
    return listTriggerTransaction(state, $from, replacement.listTrigger);
  }

  const transaction = state.tr.insertText(replacement.insertText, replaceFrom, to);
  removeInheritedRevisionFromInput(transaction, replaceFrom, replacement.insertText);
  return transaction.setSelection(TextSelection.create(transaction.doc, replaceFrom + replacement.insertText.length));
}

export function setEditorSpellIssues(
  view: EditorView | undefined,
  issues: EditorSpellIssue[],
  plainText: string
): EditorSpellIssueRange[] {
  if (!view) {
    return [];
  }

  const ranges = mapSpellIssuesToEditorRanges(view.state.doc, issues, plainText);
  const decorations = ranges.map((issue) =>
    Decoration.inline(issue.from, issue.to, {
      class: 'spell-misspelled',
      'data-spell-word': issue.word
    })
  );
  const holder = spellDecorationStore.get(view);
  if (holder) {
    holder.value = DecorationSet.create(view.state.doc, decorations);
  }
  view.updateState(view.state);
  return ranges;
}

export function mapSpellIssuesToEditorRanges(
  doc: ProseMirrorNode,
  issues: EditorSpellIssue[],
  plainText: string
): EditorSpellIssueRange[] {
  if (issues.length === 0) {
    return [];
  }
  const blocks = editorTextblocks(doc);
  if (spellTextFromBlocks(blocks) !== plainText) {
    return [];
  }
  const positions = spellBytePositions(blocks, issues);
  return issues
    .map((issue) => {
      const from = positions.get(issue.byte_start);
      const to = positions.get(issue.byte_end);
      if (from === undefined || to === undefined || !textRangeMatches(doc, from, to, issue.word)) {
        return undefined;
      }
      return { ...issue, from, to, document: doc };
    })
    .filter((issue): issue is EditorSpellIssueRange => issue !== undefined);
}

export function editorDocSpellText(doc: ProseMirrorNode): string {
  return spellTextFromBlocks(editorTextblocks(doc));
}

export function replaceEditorSpellIssue(
  view: EditorView | undefined,
  issue: EditorSpellIssueRange,
  suggestion: string
): boolean {
  if (!view?.editable || view.state.doc !== issue.document ||
      !textRangeMatches(view.state.doc, issue.from, issue.to, issue.word)) {
    return false;
  }
  const safeSuggestion = sanitizeModelText(suggestion);
  if (!safeSuggestion || safeSuggestion === issue.word) {
    return false;
  }
  // Keep the marks on unchanged characters, including when a word spans several text nodes.
  const original = Array.from(issue.word);
  const replacement = Array.from(safeSuggestion);
  let from = issue.from;
  let to = issue.to;
  let start = 0;
  let originalEnd = original.length;
  let replacementEnd = replacement.length;
  while (start < originalEnd && start < replacementEnd && original[start] === replacement[start]) {
    from += original[start].length;
    start += 1;
  }
  while (originalEnd > start && replacementEnd > start && original[originalEnd - 1] === replacement[replacementEnd - 1]) {
    originalEnd -= 1;
    replacementEnd -= 1;
    to -= original[originalEnd].length;
  }
  const text = replacement.slice(start, replacementEnd).join('');
  const transaction = view.state.tr;
  if (text) {
    const position = transaction.doc.resolve(from);
    const neighbor = from < issue.to ? position.nodeAfter : position.nodeBefore;
    transaction.replaceWith(from, to, supportedSchema.text(text, neighbor?.marks));
  } else {
    transaction.delete(from, to);
  }
  view.dispatch(transaction.scrollIntoView());
  view.focus();
  return true;
}

export function findEditorTextMatches(
  view: EditorView | undefined,
  query: string,
  caseSensitive = false
): EditorFindMatch[] {
  return view ? findEditorDocMatches(view.state.doc, query, caseSensitive) : [];
}

export function findEditorDocMatches(
  doc: ProseMirrorNode,
  query: string,
  caseSensitive = false
): EditorFindMatch[] {
  if (query.length === 0) {
    return [];
  }

  const matches: EditorFindMatch[] = [];
  let documentTextIndex = 0;
  for (const block of editorTextblocks(doc)) {
    for (const range of findTextRanges(block.text, query, caseSensitive)) {
      const from = block.from + range.index;
      const to = from + range.length;
      if (textRangeMatches(doc, from, to, block.text.slice(range.index, range.index + range.length))) {
        matches.push({
          index: documentTextIndex + range.index,
          length: range.length,
          from,
          to
        });
      }
    }
    documentTextIndex += block.text.length + 1;
  }

  return matches;
}

export function selectEditorTextRange(view: EditorView | undefined, from: number, to: number): boolean {
  if (!view) {
    return false;
  }

  if (!isValidDocumentRange(view.state.doc, from, to)) {
    return false;
  }

  view.dispatch(
    view.state.tr.setSelection(TextSelection.create(view.state.doc, from, to)).scrollIntoView()
  );
  view.focus();
  return true;
}

export function selectEditorTopLevelBlock(view: EditorView | undefined, blockIndex: number): boolean {
  if (!view || !Number.isInteger(blockIndex) || blockIndex < 0 || blockIndex >= view.state.doc.childCount) {
    return false;
  }

  let position = 0;
  for (let index = 0; index < blockIndex; index += 1) {
    position += view.state.doc.child(index).nodeSize;
  }
  const block = view.state.doc.child(blockIndex);
  const cursor = Math.min(position + 1, position + block.nodeSize - 1);
  if (!isValidDocumentRange(view.state.doc, cursor, cursor)) {
    return false;
  }

  view.dispatch(view.state.tr.setSelection(TextSelection.create(view.state.doc, cursor)).scrollIntoView());
  view.focus();
  return true;
}

export function editorTopLevelInsertionIndex(
  view: EditorView | undefined,
  fallbackSelection?: EditorSelectionSnapshot
): number | undefined {
  if (!view) {
    return undefined;
  }
  let transaction = transactionWithFallbackSelection(view.state, fallbackSelection);
  const range = selectedTopLevelRange(transaction);
  let index = 0;
  let insertionIndex: number | undefined;
  transaction.doc.nodesBetween(0, transaction.doc.content.size, (node, pos, parent) => {
    if (parent !== transaction.doc) {
      return true;
    }
    const end = pos + node.nodeSize;
    if (range.to <= end && insertionIndex === undefined) {
      insertionIndex = index + 1;
      return false;
    }
    index += 1;
    return false;
  });
  const gap = insertionIndex ?? transaction.doc.childCount;
  // Picture and contents commands bypass the editor transaction guard.
  return transaction.doc.maybeChild(gap)?.attrs.insertedBreakBefore ? undefined : gap;
}

export function replaceEditorTextRange(
  view: EditorView | undefined,
  from: number,
  to: number,
  replacement: string
): boolean {
  if (!view?.editable) {
    return false;
  }

  if (!isValidDocumentRange(view.state.doc, from, to)) {
    return false;
  }

  const safeReplacement = sanitizeModelText(replacement);
  if (replacement && !safeReplacement) {
    return false;
  }
  view.dispatch(view.state.tr.insertText(safeReplacement, from, to).scrollIntoView());
  view.focus();
  return true;
}

export function replaceAllEditorText(
  view: EditorView | undefined,
  ranges: EditorFindMatch[],
  replacement: string
): boolean {
  if (!view?.editable || ranges.length === 0) {
    return false;
  }

  const safeReplacement = sanitizeModelText(replacement);
  if (replacement && !safeReplacement) {
    return false;
  }

  const mappedRanges = ranges
    .filter((range) => isValidDocumentRange(view.state.doc, range.from, range.to))
    .sort((left, right) => right.from - left.from);

  if (mappedRanges.length === 0) {
    return false;
  }

  let transaction = view.state.tr;
  for (const range of mappedRanges) {
    transaction = transaction.insertText(safeReplacement, range.from, range.to);
  }
  view.dispatch(transaction.scrollIntoView());
  view.focus();
  return true;
}

export function editorDocPlainText(doc: ProseMirrorNode): string {
  const blocks: string[] = [];
  doc.forEach((node) => {
    if (node.type.name === 'table_of_contents') {
      blocks.push(tableOfContentsNodePlainText(node));
    } else {
      blocks.push(node.textBetween(0, node.content.size, '\n', ' '));
    }
  });
  return blocks.join('\n');
}

function tableOfContentsNodePlainText(node: ProseMirrorNode): string {
  const entries = Array.isArray(node.attrs.entries) ? node.attrs.entries : [];
  return [
    typeof node.attrs.title === 'string' && node.attrs.title.trim().length > 0
      ? node.attrs.title.trim()
      : 'Contents',
    ...entries
      .filter((entry) => typeof entry?.text === 'string' && Number.isInteger(entry.level))
      .map((entry) => `${'  '.repeat(Math.max(0, Math.min(2, Number(entry.level) - 1)))}${entry.text.trim()}`)
  ]
    .filter(Boolean)
    .join('\n');
}

function transactionWithFallbackSelection(
  state: EditorState,
  fallbackSelection?: EditorSelectionSnapshot
): Transaction {
  let transaction = state.tr;
  if (
    state.selection.empty &&
    fallbackSelection &&
    !fallbackSelection.empty &&
    isValidDocumentRange(state.doc, fallbackSelection.from, fallbackSelection.to)
  ) {
    try {
      transaction = transaction.setSelection(
        TextSelection.create(state.doc, fallbackSelection.from, fallbackSelection.to)
      );
    } catch {
      return transaction;
    }
  }
  return transaction;
}

function selectedTextblockRange(transaction: Transaction): { from: number; to: number } {
  if (transaction.selection.$from.depth === 0 || transaction.selection.$to.depth === 0) {
    return { from: 0, to: transaction.doc.content.size };
  }

  const fromDepth = Math.max(1, transaction.selection.$from.depth);
  const toDepth = Math.max(1, transaction.selection.$to.depth);
  return {
    from: transaction.selection.$from.before(fromDepth),
    to: transaction.selection.$to.after(toDepth)
  };
}

function selectedTopLevelRange(transaction: Transaction): { from: number; to: number } {
  const fromDepth = transaction.selection.$from.depth;
  const toDepth = transaction.selection.$to.depth;
  const from = fromDepth === 0 ? 0 : transaction.selection.$from.before(1);
  const to = toDepth === 0 ? transaction.doc.content.size : transaction.selection.$to.after(1);
  return { from, to };
}

function topLevelNodesInRange(
  transaction: Transaction,
  from: number,
  to: number
): Array<{ node: ProseMirrorNode; pos: number }> {
  const nodes: Array<{ node: ProseMirrorNode; pos: number }> = [];
  transaction.doc.nodesBetween(from, to, (node, pos, parent) => {
    if (parent === transaction.doc) {
      nodes.push({ node, pos });
      return false;
    }
    return true;
  });
  return nodes;
}

function selectionCoversTopLevelContent(transaction: Transaction, from: number, to: number): boolean {
  return transaction.selection.from <= from + 1 && transaction.selection.to >= Math.max(from + 1, to - 1);
}

function selectedTextblock(
  transaction: Transaction
): { node: ProseMirrorNode; pos: number } | undefined {
  const { $from } = transaction.selection;
  for (let depth = $from.depth; depth >= 0; depth -= 1) {
    const node = $from.node(depth);
    if (node.isTextblock) {
      return { node, pos: $from.before(depth) };
    }
  }
  return undefined;
}

function bookmarkableTextblock(node: ProseMirrorNode): boolean {
  return node.type.name === 'paragraph' || node.type.name === 'heading';
}

function selectedBlockBookmarkId(transaction: Transaction): string | null {
  const selected = selectedTextblock(transaction);
  if (!selected || !bookmarkableTextblock(selected.node) || typeof selected.node.attrs.bookmarkId !== 'string') {
    return null;
  }
  return sanitizeBookmarkId(selected.node.attrs.bookmarkId) ?? null;
}

function attrsWithPreservedBookmark(
  currentAttrs: Record<string, unknown>,
  nextAttrs: Record<string, string | number>
): Record<string, string | number | null> {
  const bookmarkId = sanitizeBookmarkId(String(currentAttrs.bookmarkId ?? ''));
  return bookmarkId ? { ...nextAttrs, bookmarkId } : nextAttrs;
}

function selectedImageAttrs(
  transaction: Transaction,
  fallbackSelection?: EditorSelectionSnapshot
): SupportedImageAttrs | null {
  const selected = selectedImageNode(transaction, fallbackSelection);
  if (!selected) {
    return null;
  }
  return {
    altText: typeof selected.node.attrs.altText === 'string' ? selected.node.attrs.altText : 'Image',
    alignment: normalizeImageAlignment(selected.node.attrs.alignment),
    scalePercent: normalizeImageScale(selected.node.attrs.scalePercent),
    caption: typeof selected.node.attrs.caption === 'string' ? selected.node.attrs.caption : null
  };
}

function selectedImageNode(
  transaction: Transaction,
  fallbackSelection?: EditorSelectionSnapshot
): { node: ProseMirrorNode; pos: number } | undefined {
  if (transaction.selection instanceof NodeSelection && transaction.selection.node.type.name === 'image') {
    return { node: transaction.selection.node, pos: transaction.selection.from };
  }

  const from = fallbackSelection?.from ?? transaction.selection.from;
  const to = fallbackSelection?.to ?? transaction.selection.to;
  let found: { node: ProseMirrorNode; pos: number } | undefined;
  transaction.doc.nodesBetween(Math.max(0, from), Math.min(transaction.doc.content.size, to), (node, pos, parent) => {
    if (parent === transaction.doc && node.type.name === 'image') {
      found = { node, pos };
      return false;
    }
    return true;
  });
  return found;
}

function handleImageResizePointerDown(view: EditorView, event: Event): boolean {
  if (!(event instanceof PointerEvent) || event.button !== 0) {
    return false;
  }

  const target = event.target;
  if (!(target instanceof Element) || !target.closest('.image-resize-handle')) {
    return false;
  }

  const figure = target.closest('figure[data-asset-id]');
  if (!(figure instanceof HTMLElement)) {
    return false;
  }

  let position: number;
  try {
    position = view.posAtDOM(figure, 0);
  } catch {
    return false;
  }

  const selected = imageNodeAtOrBeforePosition(view.state.doc, position);
  if (!selected) {
    return false;
  }

  event.preventDefault();
  try {
    target.setPointerCapture?.(event.pointerId);
  } catch {
    // The resize still works through document-level pointer listeners if capture is unavailable.
  }

  const initialX = event.clientX;
  const initialWidth = figure.getBoundingClientRect().width;
  const initialScale = normalizeImageScale(selected.node.attrs.scalePercent);

  view.dispatch(view.state.tr.setSelection(NodeSelection.create(view.state.doc, selected.pos)));
  view.focus();

  const ownerDocument = view.dom.ownerDocument;
  const updateScale = (pointerEvent: PointerEvent) => {
    const scalePercent = imageScalePercentFromResizeDrag({
      initialScalePercent: initialScale,
      initialWidthPx: initialWidth,
      deltaXPx: pointerEvent.clientX - initialX
    });
    const transaction = setSelectedImageAttrsTransaction(view.state, { scalePercent });
    if (transaction) {
      transaction.setMeta(REFRESH_SELECTION_FORMATTING_META, true);
      view.dispatch(transaction);
    }
  };
  const cleanupResize = () => {
    ownerDocument.removeEventListener('pointermove', updateScale);
    ownerDocument.removeEventListener('pointerup', finishResize);
    ownerDocument.removeEventListener('pointercancel', cancelResize);
    try {
      target.releasePointerCapture?.(event.pointerId);
    } catch {
      // The handle may have been redrawn after node-attribute updates.
    }
  };
  const finishResize = (pointerEvent: PointerEvent) => {
    try {
      updateScale(pointerEvent);
    } finally {
      cleanupResize();
    }
  };
  const cancelResize = () => {
    cleanupResize();
  };

  ownerDocument.addEventListener('pointermove', updateScale);
  ownerDocument.addEventListener('pointerup', finishResize, { once: true });
  ownerDocument.addEventListener('pointercancel', cancelResize, { once: true });
  return true;
}

function imageNodeAtOrBeforePosition(
  doc: ProseMirrorNode,
  position: number
): { node: ProseMirrorNode; pos: number } | undefined {
  const bounded = Math.min(Math.max(0, position), doc.content.size);
  const direct = doc.nodeAt(bounded);
  if (direct?.type.name === 'image') {
    return { node: direct, pos: bounded };
  }
  if (bounded === 0) {
    return undefined;
  }
  const nodeBefore = doc.resolve(bounded).nodeBefore;
  if (nodeBefore?.type.name !== 'image') {
    return undefined;
  }
  return { node: nodeBefore, pos: bounded - nodeBefore.nodeSize };
}

function selectedListContext($pos: ResolvedPos): EditorFormattingSnapshot['list'] {
  const context = selectedListPositionContext($pos);
  if (!context) {
    return null;
  }
  return {
    type: context.list.node.type.name as SupportedListName,
    level: Number(context.item.node.attrs.level || 1)
  };
}

function selectedListPositionContext($pos: ResolvedPos):
  | {
      list: { node: ProseMirrorNode; pos: number };
      item: { node: ProseMirrorNode; pos: number };
      itemIndex: number;
      textblock: { node: ProseMirrorNode; pos: number };
    }
  | undefined {
  let itemDepth = -1;
  let textblockDepth = -1;
  for (let depth = $pos.depth; depth > 0; depth -= 1) {
    const node = $pos.node(depth);
    if (textblockDepth < 0 && node.isTextblock) {
      textblockDepth = depth;
    }
    if (node.type.name === 'list_item') {
      itemDepth = depth;
      break;
    }
  }
  if (itemDepth < 0 || textblockDepth < 0) {
    return undefined;
  }

  const listDepth = itemDepth - 1;
  const listNode = $pos.node(listDepth);
  if (listNode.type.name !== 'bullet_list' && listNode.type.name !== 'ordered_list') {
    return undefined;
  }

  return {
    list: { node: listNode, pos: $pos.before(listDepth) },
    item: { node: $pos.node(itemDepth), pos: $pos.before(itemDepth) },
    itemIndex: $pos.index(listDepth),
    textblock: { node: $pos.node(textblockDepth), pos: $pos.before(textblockDepth) }
  };
}

function selectedTableSnapshot(transaction: Transaction): EditorTableSnapshot | null {
  const context = selectedEditableTableContext(transaction);
  if (!context) {
    return null;
  }
  const columnWidths = effectiveTableColumnWidths(context.table.node.attrs.columnWidths, context.columns);

  return {
    rows: context.rows,
    columns: context.columns,
    cell: compactTableCellAttrs(context.cell.node.attrs),
    column: {
      index: context.cellIndex,
      widthPercent: Math.round(columnWidths[context.cellIndex] / 10),
      minPercent: context.columns === 1 ? 100 : Math.ceil(MIN_TABLE_COLUMN_WIDTH_PER_MILLE / 10),
      maxPercent: Math.floor(clampTableColumnWidthPerMille(TABLE_COLUMN_WIDTH_TOTAL_PER_MILLE, context.columns) / 10)
    },
    canAddRow: context.rows < MAX_TABLE_ROWS,
    canDeleteRow: context.rows > MIN_TABLE_ROWS,
    canAddColumn: context.columns < MAX_TABLE_COLUMNS,
    canDeleteColumn: context.columns > MIN_TABLE_COLUMNS,
    canDeleteTable: true
  };
}

function selectedEditableTableContext(transaction: Transaction):
  | {
      table: { node: ProseMirrorNode; pos: number };
      row: { node: ProseMirrorNode; pos: number };
      cell: { node: ProseMirrorNode; pos: number };
      rowIndex: number;
      cellIndex: number;
      rows: number;
      columns: number;
    }
  | undefined {
  const fromContext = tablePositionContext(transaction.selection.$from);
  const toContext = tablePositionContext(transaction.selection.$to);
  if (!fromContext || !toContext || fromContext.table.pos !== toContext.table.pos) {
    return undefined;
  }
  if (!editableRectangularTable(fromContext.table.node)) {
    return undefined;
  }

  return {
    ...fromContext,
    rows: fromContext.table.node.childCount,
    columns: fromContext.row.node.childCount
  };
}

function tablePositionContext($pos: ResolvedPos):
  | {
      table: { node: ProseMirrorNode; pos: number };
      row: { node: ProseMirrorNode; pos: number };
      cell: { node: ProseMirrorNode; pos: number };
      rowIndex: number;
      cellIndex: number;
    }
  | undefined {
  let tableDepth = -1;
  let rowDepth = -1;
  let cellDepth = -1;
  for (let depth = $pos.depth; depth > 0; depth -= 1) {
    const name = $pos.node(depth).type.name;
    if (cellDepth < 0 && name === 'table_cell') {
      cellDepth = depth;
    } else if (rowDepth < 0 && name === 'table_row') {
      rowDepth = depth;
    } else if (tableDepth < 0 && name === 'table') {
      tableDepth = depth;
    }
  }

  if (tableDepth < 0 || rowDepth < 0 || cellDepth < 0) {
    return undefined;
  }

  return {
    table: { node: $pos.node(tableDepth), pos: $pos.before(tableDepth) },
    row: { node: $pos.node(rowDepth), pos: $pos.before(rowDepth) },
    cell: { node: $pos.node(cellDepth), pos: $pos.before(cellDepth) },
    rowIndex: $pos.index(tableDepth),
    cellIndex: $pos.index(rowDepth)
  };
}

function editableRectangularTable(table: ProseMirrorNode): boolean {
  if (table.type.name !== 'table' || table.childCount < MIN_TABLE_ROWS) {
    return false;
  }

  const columns = table.child(0).childCount;
  if (columns < MIN_TABLE_COLUMNS || columns > MAX_TABLE_COLUMNS) {
    return false;
  }

  let editable = true;
  table.forEach((row) => {
    if (row.type.name !== 'table_row' || row.childCount !== columns) {
      editable = false;
      return;
    }
    row.forEach((cell) => {
      if (
        cell.type.name !== 'table_cell' ||
        cell.attrs.unsupported === true ||
        cell.attrs.sourceEmpty === true
      ) {
        editable = false;
      }
    });
  });
  return editable;
}

function deleteSelectedTable(
  transaction: Transaction,
  context: NonNullable<ReturnType<typeof selectedEditableTableContext>>
): Transaction {
  const paragraph = supportedSchema.nodes.paragraph.create({ style: 'body' });
  if (transaction.doc.childCount === 1) {
    transaction = transaction.replaceWith(
      context.table.pos,
      context.table.pos + context.table.node.nodeSize,
      paragraph
    );
    return transaction.setSelection(TextSelection.create(transaction.doc, context.table.pos + 1));
  }

  transaction = transaction.delete(context.table.pos, context.table.pos + context.table.node.nodeSize);
  const cursor =
    firstTextblockStartBetween(transaction.doc, context.table.pos, transaction.doc.content.size) ??
    firstTextblockStartBetween(transaction.doc, 0, Math.min(context.table.pos, transaction.doc.content.size));
  if (cursor !== undefined) {
    transaction = transaction.setSelection(TextSelection.create(transaction.doc, cursor));
  }
  return transaction;
}

function replaceSelectedTable(
  transaction: Transaction,
  context: NonNullable<ReturnType<typeof selectedEditableTableContext>>,
  rows: ProseMirrorNode[],
  targetRowIndex: number,
  targetCellIndex: number,
  tableAttrs: Record<string, unknown> = context.table.node.attrs
): Transaction | undefined {
  const nextTable = context.table.node.type.create(tableAttrs, rows, context.table.node.marks);
  transaction = transaction.replaceWith(
    context.table.pos,
    context.table.pos + context.table.node.nodeSize,
    nextTable
  );

  const cursor = tableCellTextblockStart(transaction.doc, context.table.pos, targetRowIndex, targetCellIndex);
  return cursor === undefined ? undefined : transaction.setSelection(TextSelection.create(transaction.doc, cursor));
}

function tableCellTextblockStart(
  doc: ProseMirrorNode,
  tablePos: number,
  rowIndex: number,
  cellIndex: number
): number | undefined {
  const table = doc.nodeAt(tablePos);
  if (!table || rowIndex < 0 || rowIndex >= table.childCount) {
    return undefined;
  }

  let rowPos = tablePos + 1;
  for (let index = 0; index < rowIndex; index += 1) {
    rowPos += table.child(index).nodeSize;
  }

  const row = table.child(rowIndex);
  if (cellIndex < 0 || cellIndex >= row.childCount) {
    return undefined;
  }

  let cellPos = rowPos + 1;
  for (let index = 0; index < cellIndex; index += 1) {
    cellPos += row.child(index).nodeSize;
  }

  let found: number | undefined;
  row.child(cellIndex).descendants((node, pos) => {
    if (found !== undefined) {
      return false;
    }
    if (node.isTextblock) {
      found = cellPos + 1 + pos + 1;
      return false;
    }
    return true;
  });
  return found;
}

function exitEmptyListItem(
  transaction: Transaction,
  context: NonNullable<ReturnType<typeof selectedListPositionContext>>
): Transaction | undefined {
  const items = nodeChildren(context.list.node);
  const replacement: ProseMirrorNode[] = [];
  const beforeItems = items.slice(0, context.itemIndex);
  const afterItems = items.slice(context.itemIndex + 1);

  if (beforeItems.length > 0) {
    replacement.push(context.list.node.type.create(context.list.node.attrs, beforeItems, context.list.node.marks));
  }

  replacement.push(context.textblock.node);

  if (afterItems.length > 0) {
    replacement.push(context.list.node.type.create(context.list.node.attrs, afterItems, context.list.node.marks));
  }

  transaction = transaction.replaceWith(
    context.list.pos,
    context.list.pos + context.list.node.nodeSize,
    Fragment.fromArray(replacement)
  );

  const beforeSize = beforeItems.length > 0 ? replacement[0].nodeSize : 0;
  const paragraphPos = context.list.pos + beforeSize;
  return transaction.setSelection(TextSelection.create(transaction.doc, paragraphPos + 1));
}

function listItemParagraphStart(
  doc: ProseMirrorNode,
  listPos: number,
  itemIndex: number
): number | undefined {
  const list = doc.nodeAt(listPos);
  if (!list || itemIndex < 0 || itemIndex >= list.childCount) {
    return undefined;
  }

  let itemPos = listPos + 1;
  for (let index = 0; index < itemIndex; index += 1) {
    itemPos += list.child(index).nodeSize;
  }

  const item = list.child(itemIndex);
  if (item.childCount === 0 || !item.child(0).isTextblock) {
    return undefined;
  }
  return itemPos + 2;
}

function nodeChildren(node: ProseMirrorNode): ProseMirrorNode[] {
  const children: ProseMirrorNode[] = [];
  node.forEach((child) => children.push(child));
  return children;
}

function createTableNode(rows: number, columns: number): ProseMirrorNode | undefined {
  if (!validTableDimensions(rows, columns)) {
    return undefined;
  }

  return createTableNodeFromCells(
    Array.from({ length: rows }, () => Array.from({ length: columns }, () => ''))
  );
}

function createTableNodeFromCells(cells: string[][]): ProseMirrorNode | undefined {
  const tableType = supportedSchema.nodes.table;
  const rowType = supportedSchema.nodes.table_row;
  if (!tableType || !rowType) {
    return undefined;
  }

  const rows = cells.length;
  const columns = cells[0]?.length ?? 0;
  if (!validTableDimensions(rows, columns) || cells.some((row) => row.length !== columns)) {
    return undefined;
  }

  return tableType.create(
    null,
    cells.map((row) => createTableRowFromCells(row))
  );
}

function createEmptyTableRow(columns: number): ProseMirrorNode {
  return createTableRowFromCells(Array.from({ length: columns }, () => ''));
}

function createTableRowFromCells(cells: string[]): ProseMirrorNode {
  return supportedSchema.nodes.table_row.create(null, cells.map((cell) => createTableCell(cell)));
}

function createEmptyTableCell(): ProseMirrorNode {
  return createTableCell('');
}

function createTableCell(text: string): ProseMirrorNode {
  const paragraph = supportedSchema.nodes.paragraph.create(
    { style: 'body' },
    text.length > 0 ? supportedSchema.text(text) : undefined
  );
  return supportedSchema.nodes.table_cell.create(
    { unsupported: false, sourceEmpty: false },
    paragraph
  );
}

function listTriggerTransaction(
  state: EditorState,
  $from: ResolvedPos,
  listName: SupportedListName
): Transaction | undefined {
  const listType = supportedSchema.nodes[listName];
  const itemType = supportedSchema.nodes.list_item;
  const paragraphType = supportedSchema.nodes.paragraph;
  if (!listType || !itemType || !paragraphType || $from.depth !== 1) {
    return undefined;
  }

  const paragraph = $from.parent;
  if (paragraph.type.name !== 'paragraph' || hasInsertedParagraphBreak(paragraph) ||
      $from.parentOffset !== paragraph.content.size) {
    return undefined;
  }

  const marker = listName === 'ordered_list' ? '1.' : '-';
  if (paragraph.textContent !== marker) {
    return undefined;
  }

  const blockPos = $from.before(1);
  const definitionId = listName === 'ordered_list' ? '900w-ordered' : '900w-unordered';
  const list = listType.create(
    { definitionId },
    itemType.create(
      { level: 1 },
      paragraphType.create({
        style: paragraph.attrs.style || 'body',
        bookmarkId: paragraph.attrs.bookmarkId ?? null
      })
    )
  );
  const transaction = state.tr.replaceWith(blockPos, blockPos + paragraph.nodeSize, list);
  const cursor = listItemParagraphStart(transaction.doc, blockPos, 0);
  return cursor === undefined ? undefined : transaction.setSelection(TextSelection.create(transaction.doc, cursor));
}

function validTableDimension(value: number, min: number, max: number): boolean {
  return Number.isInteger(value) && value >= min && value <= max;
}

function validTableDimensions(rows: number, columns: number): boolean {
  return (
    validTableDimension(rows, MIN_TABLE_ROWS, MAX_TABLE_ROWS) &&
    validTableDimension(columns, MIN_TABLE_COLUMNS, MAX_TABLE_COLUMNS)
  );
}

function isEmptyParagraphNode(node: ProseMirrorNode): boolean {
  return node.type.name === 'paragraph' && node.textContent.length === 0;
}

function firstTextblockStartBetween(doc: ProseMirrorNode, from: number, to: number): number | undefined {
  let found: number | undefined;
  doc.nodesBetween(from, Math.min(to, doc.content.size), (node, pos) => {
    if (found !== undefined) {
      return false;
    }
    if (node.isTextblock) {
      found = pos + 1;
      return false;
    }
    return true;
  });
  return found;
}

function parsePlainTextBlocks(text: string): ProseMirrorNode[] {
  const normalized = normalizePlainTextNewlines(text);
  const lines = normalized
    .split('\n')
    .map((line) => line.trimEnd())
    .filter((line) => line.trim().length > 0);
  if (lines.length === 0) {
    return [];
  }

  const parsedListLines = lines.map(parsePlainTextListLine);
  if (parsedListLines.every((line) => line !== undefined)) {
    const listLines = parsedListLines as Array<NonNullable<ReturnType<typeof parsePlainTextListLine>>>;
    const ordered = listLines.every((line) => line.ordered);
    const listType = supportedSchema.nodes[ordered ? 'ordered_list' : 'bullet_list'];
    const itemType = supportedSchema.nodes.list_item;
    const paragraphType = supportedSchema.nodes.paragraph;
    const definitionId = ordered ? '900w-ordered' : '900w-unordered';
    return [
      listType.create(
        { definitionId },
        listLines.map((line) =>
          itemType.create(
            { level: line.level },
            paragraphType.create({ style: 'body' }, line.text ? supportedSchema.text(line.text) : undefined)
          )
        )
      )
    ];
  }

  const table = parsePlainTextTable(normalized);
  if (table) {
    return [table];
  }

  return lines.map((line) =>
    supportedSchema.nodes.paragraph.create(
      { style: 'body' },
      line.trim().length > 0 ? supportedSchema.text(line.trim()) : undefined
    )
  );
}

function normalizePlainTextNewlines(text: string): string {
  return text.replace(/\r\n/g, '\n').replace(/\r/g, '\n');
}

function hasPlainTextLineBreak(text: string): boolean {
  return text.includes('\n') || text.includes('\r');
}

function parsePlainTextTable(text: string): ProseMirrorNode | undefined {
  if (!text.includes('\t')) {
    return undefined;
  }

  const rows = text.split('\n');
  while (rows.length > 0 && rows[rows.length - 1] === '') {
    rows.pop();
  }
  if (
    rows.length < 2 ||
    rows.length > MAX_TABLE_ROWS ||
    rows.some((row) => row.length === 0 || (!row.includes('\t') && row.trim().length === 0))
  ) {
    return undefined;
  }

  const cells = rows.map((row) => row.split('\t'));
  if (cells.some((row) => row.every((cell) => cell.trim().length === 0))) {
    return undefined;
  }
  const columns = Math.max(...cells.map((row) => row.length));
  if (!validTableDimension(columns, MIN_TABLE_COLUMNS, MAX_TABLE_COLUMNS)) {
    return undefined;
  }
  if (cells.some((row) => row.length < columns - 1)) {
    return undefined;
  }

  return createTableNodeFromCells(cells.map((row) => [...row, ...Array.from({ length: columns - row.length }, () => '')]));
}

function parsePlainTextListLine(line: string): { ordered: boolean; text: string; level: number } | undefined {
  const match = /^(\s*)(?:(?:[-*•])|(?:(?:\d+|[A-Za-z])[.)]))\s+(.+)$/.exec(line);
  if (!match) {
    return undefined;
  }
  const marker = line.trimStart();
  const ordered = /^(?:\d+|[A-Za-z])[.)]\s+/.test(marker);
  const indentUnits = match[1].replace(/\t/g, '    ').length;
  return {
    ordered,
    text: match[2].trim(),
    level: Math.min(8, Math.max(1, Math.floor(indentUnits / 2) + 1))
  };
}

function emptyEditorFormattingSnapshot(): EditorFormattingSnapshot {
  return {
    blockType: null,
    styleId: 'body',
    paragraphFormat: {},
    textStyle: {},
    marks: {
      bold: false,
      italic: false,
      underline: false,
      strikethrough: false,
      superscript: false,
      subscript: false
    },
    linkHref: null,
    blockBookmarkId: null,
    list: null,
    table: null,
    image: null,
    selectionWordCount: 0
  };
}

function compactImageAttrs(attrs: SupportedImageAttrs): SupportedImageAttrs {
  const compact: SupportedImageAttrs = {};
  if (typeof attrs.altText === 'string') {
    compact.altText = attrs.altText.trim().length > 0 ? attrs.altText : 'Image';
  }
  if (attrs.alignment !== undefined && attrs.alignment !== null) {
    compact.alignment = normalizeImageAlignment(attrs.alignment);
  }
  if (attrs.scalePercent !== undefined && attrs.scalePercent !== null) {
    compact.scalePercent = normalizeImageScale(attrs.scalePercent);
  }
  if (typeof attrs.caption === 'string') {
    compact.caption = attrs.caption.trim().length > 0 ? attrs.caption : null;
  }
  return compact;
}

function compactTableCellAttrs(attrs: SupportedTableCellAttrs | Record<string, unknown>): SupportedTableCellAttrs {
  const compact: SupportedTableCellAttrs = {};
  if (attrs.backgroundColor !== undefined) {
    compact.backgroundColor = normalizeTableCellBackgroundColor(attrs.backgroundColor);
  }
  if (attrs.align !== undefined) {
    compact.align = normalizeTableCellAlignment(attrs.align);
  }
  if (attrs.border !== undefined) {
    compact.border = normalizeTableCellBorder(attrs.border);
  }
  return compact;
}

function tableAttrsWithColumnWidths(
  attrs: Record<string, unknown>,
  columnWidths: number[] | null
): Record<string, unknown> {
  return {
    ...attrs,
    columnWidths
  };
}

function effectiveTableColumnWidths(value: unknown, columns: number): number[] {
  return normalizeTableColumnWidths(value, columns) ?? equalTableColumnWidths(columns);
}

function normalizeTableColumnWidths(value: unknown, columns: number): number[] | null {
  if (!Array.isArray(value) || value.length !== columns || columns < MIN_TABLE_COLUMNS || columns > MAX_TABLE_COLUMNS) {
    return null;
  }
  if (!value.every((width) => Number.isInteger(width))) {
    return null;
  }
  if (columns === 1) {
    return value[0] === TABLE_COLUMN_WIDTH_TOTAL_PER_MILLE ? [TABLE_COLUMN_WIDTH_TOTAL_PER_MILLE] : null;
  }
  const total = value.reduce((sum, width) => sum + width, 0);
  return total === TABLE_COLUMN_WIDTH_TOTAL_PER_MILLE &&
    value.every((width) => width >= MIN_TABLE_COLUMN_WIDTH_PER_MILLE && width <= TABLE_COLUMN_WIDTH_TOTAL_PER_MILLE)
    ? [...value]
    : null;
}

function equalTableColumnWidths(columns: number): number[] {
  const safeColumns = Math.min(MAX_TABLE_COLUMNS, Math.max(MIN_TABLE_COLUMNS, Math.trunc(columns)));
  const base = Math.floor(TABLE_COLUMN_WIDTH_TOTAL_PER_MILLE / safeColumns);
  const remainder = TABLE_COLUMN_WIDTH_TOTAL_PER_MILLE % safeColumns;
  return Array.from({ length: safeColumns }, (_, index) => base + (index < remainder ? 1 : 0));
}

function clampTableColumnWidthPerMille(value: number, columns: number): number {
  if (columns <= 1) {
    return TABLE_COLUMN_WIDTH_TOTAL_PER_MILLE;
  }
  const maximum = TABLE_COLUMN_WIDTH_TOTAL_PER_MILLE - MIN_TABLE_COLUMN_WIDTH_PER_MILLE * (columns - 1);
  if (!Number.isFinite(value)) {
    return Math.round(TABLE_COLUMN_WIDTH_TOTAL_PER_MILLE / columns);
  }
  return Math.min(maximum, Math.max(MIN_TABLE_COLUMN_WIDTH_PER_MILLE, Math.round(value)));
}

function withSelectedTableColumnWidth(widths: number[], selectedIndex: number, selectedWidth: number): number[] {
  if (widths.length <= 1) {
    return [TABLE_COLUMN_WIDTH_TOTAL_PER_MILLE];
  }
  const fixedWidth = clampTableColumnWidthPerMille(selectedWidth, widths.length);
  const otherWidths = widths.filter((_, index) => index !== selectedIndex);
  const distributed = distributeTableColumnWidths(
    otherWidths,
    TABLE_COLUMN_WIDTH_TOTAL_PER_MILLE - fixedWidth
  );
  const next: number[] = [];
  let otherIndex = 0;
  for (let index = 0; index < widths.length; index += 1) {
    next.push(index === selectedIndex ? fixedWidth : distributed[otherIndex++]);
  }
  return next;
}

function tableColumnWidthsAfterInsert(value: unknown, columns: number, insertionIndex: number): number[] | null {
  const current = normalizeTableColumnWidths(value, columns);
  if (!current || columns >= MAX_TABLE_COLUMNS) {
    return null;
  }
  const nextColumns = columns + 1;
  const insertedWidth = Math.round(TABLE_COLUMN_WIDTH_TOTAL_PER_MILLE / nextColumns);
  const distributed = distributeTableColumnWidths(
    current,
    TABLE_COLUMN_WIDTH_TOTAL_PER_MILLE - insertedWidth
  );
  return [
    ...distributed.slice(0, insertionIndex),
    insertedWidth,
    ...distributed.slice(insertionIndex)
  ];
}

function tableColumnWidthsAfterDelete(value: unknown, columns: number, deletedIndex: number): number[] | null {
  const current = normalizeTableColumnWidths(value, columns);
  if (!current || columns <= MIN_TABLE_COLUMNS) {
    return null;
  }
  const remaining = current.filter((_, index) => index !== deletedIndex);
  if (remaining.length === 1) {
    return [TABLE_COLUMN_WIDTH_TOTAL_PER_MILLE];
  }
  return distributeTableColumnWidths(remaining, TABLE_COLUMN_WIDTH_TOTAL_PER_MILLE);
}

function distributeTableColumnWidths(weights: number[], total: number): number[] {
  if (weights.length === 0) {
    return [];
  }
  if (weights.length === 1) {
    return [total];
  }
  const minimumTotal = MIN_TABLE_COLUMN_WIDTH_PER_MILLE * weights.length;
  const available = Math.max(0, total - minimumTotal);
  const weightExtras = weights.map((width) => Math.max(0, width - MIN_TABLE_COLUMN_WIDTH_PER_MILLE));
  const weightTotal = weightExtras.reduce((sum, width) => sum + width, 0);
  const rawExtras = weightExtras.map((weight) =>
    weightTotal > 0 ? (available * weight) / weightTotal : available / weights.length
  );
  const extras = rawExtras.map(Math.floor);
  let remainder = available - extras.reduce((sum, value) => sum + value, 0);
  rawExtras
    .map((value, index) => ({ index, fraction: value - Math.floor(value) }))
    .sort((left, right) => right.fraction - left.fraction || left.index - right.index)
    .forEach(({ index }) => {
      if (remainder > 0) {
        extras[index] += 1;
        remainder -= 1;
      }
    });
  return extras.map((extra) => MIN_TABLE_COLUMN_WIDTH_PER_MILLE + extra);
}

function tableColumnWidthsEqual(left: number[], right: number[]): boolean {
  return left.length === right.length && left.every((value, index) => value === right[index]);
}

function normalizeTableCellBackgroundColor(value: unknown): SupportedTableCellAttrs['backgroundColor'] {
  return value === '#f1f5f9' || value === '#fff3bf' || value === '#dbeafe' || value === '#dcfce7'
    ? value
    : null;
}

function normalizeTableCellAlignment(value: unknown): SupportedTableCellAttrs['align'] {
  return value === 'left' || value === 'center' || value === 'right' || value === 'justify' ? value : null;
}

function normalizeTableCellBorder(value: unknown): NonNullable<SupportedTableCellAttrs['border']> {
  return value === 'hidden' ? 'hidden' : 'visible';
}

function normalizeImageAlignment(value: unknown): 'inline' | 'left' | 'center' | 'right' {
  return value === 'left' || value === 'center' || value === 'right' || value === 'inline'
    ? value
    : 'inline';
}

function normalizeImageScale(value: unknown): number {
  const scale = Number(value);
  if (!Number.isFinite(scale)) {
    return 100;
  }
  return Math.min(200, Math.max(25, Math.round(scale)));
}

function markActive(transaction: Transaction, markName: SupportedMarkName): boolean {
  const markType = supportedSchema.marks[markName];
  if (!markType) {
    return false;
  }

  if (transaction.selection.empty) {
    return Boolean(markType.isInSet(transaction.storedMarks ?? transaction.selection.$from.marks()));
  }
  return transaction.doc.rangeHasMark(transaction.selection.from, transaction.selection.to, markType);
}

function linkHrefNearSelection(transaction: Transaction): string | null {
  const markType = supportedSchema.marks.link;
  if (!markType) {
    return null;
  }

  if (!transaction.selection.empty) {
    let href: string | null = null;
    transaction.doc.nodesBetween(transaction.selection.from, transaction.selection.to, (node) => {
      if (!node.isText) {
        return true;
      }
      const mark = markType.isInSet(node.marks);
      if (typeof mark?.attrs.href === 'string') {
        href = mark.attrs.href;
        return false;
      }
      return true;
    });
    return href;
  }

  const stored = markType.isInSet(transaction.storedMarks ?? transaction.selection.$from.marks());
  if (typeof stored?.attrs.href === 'string') {
    return stored.attrs.href;
  }

  const activeRange = markRangeAroundPosition(transaction.doc, transaction.selection.from, markType);
  if (activeRange) {
    return activeRange.href;
  }
  return null;
}

function markRangeAroundPosition(
  doc: ProseMirrorNode,
  position: number,
  markType: MarkType
): { from: number; to: number; href: string } | undefined {
  const activeMark = markType.isInSet(doc.resolve(position).marks());
  if (typeof activeMark?.attrs.href !== 'string') {
    return undefined;
  }

  const activeHref = activeMark.attrs.href;
  let range: { from: number; to: number; href: string } | undefined;
  const from = Math.max(0, position - 1);
  const to = Math.min(doc.content.size, position + 1);
  doc.nodesBetween(from, to, (node, pos, parent, index) => {
    if (range || !node.isText || !parent || index === undefined) {
      return !range;
    }

    const mark = markType.isInSet(node.marks);
    if (mark?.attrs.href !== activeHref) {
      return true;
    }

    let start = pos;
    let previousOffset = pos;
    for (let previous = index - 1; previous >= 0; previous -= 1) {
      const sibling = parent.child(previous);
      previousOffset -= sibling.nodeSize;
      const siblingMark = markType.isInSet(sibling.marks);
      if (siblingMark?.attrs.href !== activeHref) {
        break;
      }
      start = previousOffset;
    }

    let end = pos + node.nodeSize;
    let nextOffset = end;
    for (let next = index + 1; next < parent.childCount; next += 1) {
      const sibling = parent.child(next);
      const siblingMark = markType.isInSet(sibling.marks);
      if (siblingMark?.attrs.href !== activeHref) {
        break;
      }
      end = nextOffset + sibling.nodeSize;
      nextOffset = end;
    }

    range = { from: start, to: end, href: activeHref };
    return false;
  });
  return range;
}

function countSelectionWords(transaction: Transaction): number {
  if (transaction.selection.empty) {
    return 0;
  }
  return countWords(transaction.doc.textBetween(transaction.selection.from, transaction.selection.to, '\n'));
}

function assignDefinedParagraphAttrs(target: SupportedParagraphAttrs, attrs: SupportedParagraphAttrs) {
  const keys: Array<keyof SupportedParagraphAttrs> = [
    'align',
    'lineSpacing',
    'spacingBefore',
    'spacingAfter',
    'indentStart',
    'indentEnd',
    'firstLineIndent'
  ];
  for (const key of keys) {
    if (attrs[key] !== undefined) {
      target[key] = attrs[key] as never;
    }
  }
}

interface EditorTextblock {
  text: string;
  from: number;
}

function editorTextblocks(doc: ProseMirrorNode): EditorTextblock[] {
  const blocks: EditorTextblock[] = [];
  doc.descendants((node, pos) => {
    if (!node.isTextblock) {
      return true;
    }
    // Inside a textblock each supported inline atom occupies one editor position.
    blocks.push({ text: node.textBetween(0, node.content.size, '', ' '), from: pos + 1 });
    return false;
  });
  return blocks;
}

function spellTextFromBlocks(blocks: EditorTextblock[]): string {
  return blocks.map((block) => block.text).join('\n');
}

function spellBytePositions(blocks: EditorTextblock[], issues: EditorSpellIssue[]): Map<number, number> {
  const requestedOffsets = new Set(issues.flatMap((issue) => [issue.byte_start, issue.byte_end]));
  const positions = new Map<number, number>();
  let bytes = 0;
  for (const block of blocks) {
    let position = block.from;
    for (const character of block.text) {
      if (requestedOffsets.has(bytes)) {
        positions.set(bytes, position);
      }
      bytes += utf8CharacterLength(character);
      position += character.length;
    }
    if (requestedOffsets.has(bytes)) {
      positions.set(bytes, position);
    }
    bytes += 1; // The newline between textblocks.
  }
  return positions;
}

function utf8CharacterLength(character: string): number {
  if (character.length === 2) {
    return 4;
  }
  const codeUnit = character.charCodeAt(0);
  return codeUnit < 0x80 ? 1 : codeUnit < 0x800 ? 2 : 3;
}

function compactTextStyleAttrs(attrs: SupportedTextStyleAttrs): Record<string, string | number> {
  const output: Record<string, string | number> = {};
  if (attrs.fontFamily) {
    output.fontFamily = attrs.fontFamily;
  }
  if (attrs.fontSizePt) {
    output.fontSizePt = attrs.fontSizePt;
  }
  if (attrs.textColor) {
    output.textColor = attrs.textColor;
  }
  if (attrs.highlightColor) {
    output.highlightColor = attrs.highlightColor;
  }
  return output;
}

function compactParagraphAttrs(attrs: SupportedParagraphAttrs): Record<string, string | number | null> {
  const output: Record<string, string | number | null> = {};
  for (const [key, value] of Object.entries(attrs)) {
    output[key] = value ?? null;
  }
  return output;
}

function textStyleAttrsNearSelection(
  transaction: Transaction,
  markType: (typeof supportedSchema.marks)['textStyle']
): Record<string, string | number> {
  const active = markType.isInSet(transaction.storedMarks ?? transaction.selection.$from.marks());
  if (active) {
    return compactTextStyleAttrs(active.attrs as SupportedTextStyleAttrs);
  }

  const { from, to } = transaction.selection;
  let found: Record<string, string | number> = {};
  transaction.doc.nodesBetween(from, to, (node) => {
    if (!node.isText) {
      return true;
    }
    const mark = markType.isInSet(node.marks);
    if (mark) {
      found = compactTextStyleAttrs(mark.attrs as SupportedTextStyleAttrs);
      return false;
    }
    return true;
  });
  return found;
}

function textRangeMatches(doc: ProseMirrorNode, from: number, to: number, text: string): boolean {
  if (from >= to || to - from !== text.length || !isValidDocumentRange(doc, from, to)) {
    return false;
  }
  const start = doc.resolve(from);
  return start.parent.isTextblock && start.sameParent(doc.resolve(to)) && doc.textBetween(from, to, '', () => '') === text;
}

function isValidDocumentRange(doc: ProseMirrorNode, from: number, to: number): boolean {
  return Number.isInteger(from) && Number.isInteger(to) && from >= 0 && to >= from && to <= doc.content.size;
}
