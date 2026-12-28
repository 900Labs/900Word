<script lang="ts">
  import { version as appVersion } from '../package.json';
  import ToolbarIcon from './lib/ToolbarIcon.svelte';
  import ContentsDialog from './lib/ContentsDialog.svelte';
  import PasteDialog from './lib/PasteDialog.svelte';
  import HistoryDialog, { type HistoryEntry } from './lib/HistoryDialog.svelte';
  import { contentsHeadings } from './lib/contentsEditing';
  import { mappedSelection } from './lib/editSelection';
  import NoteDialog from './lib/NoteDialog.svelte';
  import { fitPopup } from './lib/fitPopup';
  import { invoke } from '@tauri-apps/api/core';
  import { listen } from '@tauri-apps/api/event';
  import { open as openDialog, save as saveDialog } from '@tauri-apps/plugin-dialog';
  import { onMount, tick, untrack } from 'svelte';
  import {
    addEditorCommentToSelection,
    createEditor,
    createEditorBookmarkId,
    createEditorCommentId,
    createEditorNoteId,
    editorDocSpellText,
    editorTopLevelInsertionIndex,
    editTableStructure,
    findEditorTextMatches,
    flushPendingEditorChanges,
    insertEditorNoteReference,
    canInsertPageBreak,
    insertPageBreak,
    insertTable as insertEditorTable,
    replaceAllEditorText,
    replaceEditorSpellIssue,
    replaceEditorTextRange,
    removeEditorNoteReferenceFromDocument,
    removeEditorLink,
    removeEditorBlockBookmark,
    removeEditorCommentFromDocument,
    restoreEditorSelection,
    selectEditorCommentRange,
    selectEditorTrackedChangeRange,
    selectEditorTopLevelBlock,
    selectEditorTextRange,
    adjustSelectedListLevel,
    clearEditorDirectFormatting,
    setEditorBlockType,
    setEditorBlockBookmark,
    setEditorLink,
    setEditorParagraphFormat,
    setSelectedImageAttrs,
    setSelectedTableCellAttrs,
    setSelectedTableColumnWidth,
    setEditorSpellIssues,
    setEditorTextStyle,
    selectedEditorText,
    snapshotEditorFormatting,
    snapshotEditorDomSelection,
    snapshotEditorSelection,
    toggleEditorList,
    toggleEditorMark,
    type EditorFindMatch,
    type EditorFormattingSnapshot,
    type EditorSelectionSnapshot,
    type EditorSpellIssueRange,
    type SupportedImageAttrs,
    type SupportedTableCellAttrs,
    type SupportedListName,
    type SupportedMarkName,
    type SupportedParagraphAttrs,
    type SupportedTableEditAction,
    type SupportedTextStyleAttrs
  } from './lib/editor';
  import {
    buildEditorSyncCommands,
    buildPageRegionUpdateCommands,
    canEditProjectedDocument,
    createPageRegionDraft,
    documentLinkTargets,
    documentLinkTargetsFromEditableBlocks,
    documentOutline,
    documentOutlineFromEditableBlocks,
    documentProjectionWarnings,
    documentToText,
    formattedDateFields,
    nextNoteLabelInDocument,
    noteSummariesInDocument,
    pageFieldTokens,
    pageRegionKinds,
    pageRegionsHaveReadOnlyContent,
    trackedChangesInDocument,
    type Block,
    type DatePageField,
    type DocumentStyle,
    isTableOfContentsBlock,
    type DocumentCommand,
    type DocumentState,
    type EditorProjectedChange,
    type CommentThread,
    type DocumentLinkTarget,
    type DocumentOutlineEntry,
    type NoteSummary,
    type TrackedChangeSummary,
    type NoteKind,
    type PageField,
    type PageRegionKind,
    type PageSetup
  } from './lib/documentProjection';
  import { localeDirection, translate, uiLocales, type UiStringKey } from './lib/i18n';
  import {
    identifyGlobalShortcut,
    isCompositionKeydown,
    isDialogTab,
    shortcutLabel,
    shortcutLabels,
    normalizeShortcutLabel,
    shortcutPlatformFromNavigator,
    tabIndexForKey,
    type GlobalShortcutCommand
  } from './lib/keyboardShortcuts';
  import { defaultSmartTypingSettings, type SmartTypingSettings } from './lib/smartTyping';
  import {
    buildExpandedDocumentStats,
    type CoreDocumentStats,
    type ExpandedDocumentStats
  } from './lib/documentStats';
  import {
    buildDocumentInspectorSummary,
    type DocumentInspectorLocationStatus,
    type DocumentInspectorPrivacyWarningKind,
    type DocumentInspectorSavedStatus,
    type DocumentInspectorSummary
  } from './lib/documentInspector';
  import { printIsolatedHtml, substitutionSummary, type PdfSubstitution } from './lib/printWorkflow';
  import {
    buildPdfExportOptions,
    exportReviewWarning,
    type ExportFormat,
    type ExportReviewWarning,
    type PdfExportOptions,
    type PdfPageRangeMode
  } from './lib/exportWorkflow';
  import {
    clampEditorZoom,
    editorViewportStyle,
    editorZoomStep,
    fitWidthZoomPercent,
    maxEditorZoom,
    minEditorZoom,
    type EditorViewMode,
    type EditorZoomChoice
  } from './lib/editorViewport';
  import {
    handleToolbarClickActivation,
    handleToolbarMouseActivation,
    handleToolbarPointerActivation,
    type ToolbarActivationState
  } from './lib/toolbarActivation';
  import { buildTemplateCardMetadata } from './lib/creationWorkspace';
  import { createDraftWorkflow, type DraftDecision } from './lib/draftWorkflow';

  interface SpellIssue {
    word: string;
    byte_start: number;
    byte_end: number;
    suggestions?: string[];
  }

  interface SpellCheckResult {
    language_tag: string;
    dictionary_display_name: string;
    issues: SpellIssue[];
    warnings: string[];
  }

  interface ExportFileResult {
    format: string;
    warnings: PdfSubstitution[];
    encoding_replacement_count: number;
    byte_len: number;
  }

  type SharingDialogContent = { kind: 'confirmation'; warning: ExportReviewWarning } | { kind: 'pdf'; warning: string };

  interface DictionaryInfo {
    language_tag: string;
    display_name: string;
    bundled: boolean;
    user: boolean;
    license: string;
    source: string;
  }

  interface Settings {
    telemetry_enabled: boolean;
    language_tag: string;
    ui_locale: string;
    high_contrast: boolean;
    large_toolbar: boolean;
    reduced_motion: boolean;
    low_resource: boolean;
    smart_typing: SmartTypingSettings;
  }

  interface RecentDocumentSummary {
    token: string;
    label: string;
    is_current: boolean;
  }

  interface RecoveryDocumentSummary {
    token: string;
    label: string;
    modified_unix_seconds: number;
    byte_len: number;
  }

  interface DocumentFileState {
    has_current_path: boolean;
    dirty: boolean;
    overwrite_protected: boolean;
    recent_documents: RecentDocumentSummary[];
    recovery_documents: RecoveryDocumentSummary[];
    recovery_warning: string | null;
  }

  interface TemplateSummary {
    id: string;
    name: string;
    description: string;
    source: string;
    is_user: boolean;
    deletable: boolean;
  }

  interface PageFormat {
    id: string;
    label: string;
    width_mm: number;
    height_mm: number;
  }

  interface MarginPreset {
    id: string;
    labelKey: UiStringKey;
    margins: Pick<PageSetup, 'margin_top_mm' | 'margin_right_mm' | 'margin_bottom_mm' | 'margin_left_mm'>;
  }

  type ViewId = 'start' | 'editor' | 'settings' | 'about';
  type MainMenuId = 'file' | 'edit' | 'insert' | 'format' | 'table' | 'review' | 'view' | 'tools' | 'help';
  type RibbonTabId = 'home' | 'insert' | 'layout' | 'review' | 'view';
  const viewOrder: ViewId[] = ['start', 'editor', 'settings', 'about'];
  const ribbonOrder: RibbonTabId[] = ['home', 'insert', 'layout', 'review', 'view'];
  const odtFileFilters = [{ name: 'OpenDocument Text', extensions: ['odt'] }];
  const documentFileFilters = [
    { name: 'Documents', extensions: ['odt', 'docx'] },
    ...odtFileFilters,
    { name: 'Word Document', extensions: ['docx'] }
  ];
  const exportFileFilters: Record<ExportFormat, Array<{ name: string; extensions: string[] }>> = {
    txt: [{ name: 'Plain Text', extensions: ['txt'] }],
    html: [{ name: 'HTML Document', extensions: ['html'] }],
    pdf: [{ name: 'PDF Document', extensions: ['pdf'] }],
    docx: [{ name: 'Word Document', extensions: ['docx'] }]
  };
  const imageFileFilters = [{ name: 'Images', extensions: ['png', 'jpg', 'jpeg', 'gif', 'webp'] }];
  const pageFormats: PageFormat[] = [
    { id: 'a4', label: 'A4 (210 x 297 mm)', width_mm: 210, height_mm: 297 },
    { id: 'a3', label: 'A3 (297 x 420 mm)', width_mm: 297, height_mm: 420 },
    { id: 'a5', label: 'A5 (148 x 210 mm)', width_mm: 148, height_mm: 210 },
    { id: 'letter', label: 'US Letter (216 x 279 mm)', width_mm: 216, height_mm: 279 },
    { id: 'legal', label: 'US Legal (216 x 356 mm)', width_mm: 216, height_mm: 356 },
    { id: 'tabloid', label: 'Tabloid (279 x 432 mm)', width_mm: 279, height_mm: 432 }
  ];
  const marginPresets: MarginPreset[] = [
    {
      id: 'normal',
      labelKey: 'marginNormal',
      margins: { margin_top_mm: 25, margin_right_mm: 25, margin_bottom_mm: 25, margin_left_mm: 25 }
    },
    {
      id: 'narrow',
      labelKey: 'marginNarrow',
      margins: { margin_top_mm: 13, margin_right_mm: 13, margin_bottom_mm: 13, margin_left_mm: 13 }
    },
    {
      id: 'moderate',
      labelKey: 'marginModerate',
      margins: { margin_top_mm: 25, margin_right_mm: 19, margin_bottom_mm: 25, margin_left_mm: 19 }
    },
    {
      id: 'wide',
      labelKey: 'marginWide',
      margins: { margin_top_mm: 25, margin_right_mm: 51, margin_bottom_mm: 25, margin_left_mm: 51 }
    }
  ];
  const paragraphStyles = [
    { id: 'body', label: 'Normal' },
    { id: 'title', label: 'Title' },
    { id: 'subtitle', label: 'Subtitle' },
    { id: 'heading-1', label: 'Heading 1' },
    { id: 'heading-2', label: 'Heading 2' },
    { id: 'heading-3', label: 'Heading 3' },
    { id: 'quote', label: 'Quote' },
    { id: 'code', label: 'Code' },
    { id: 'caption', label: 'Caption' }
  ];
  const fontFamilies = [
    { id: 'system-ui', label: 'System' },
    { id: 'serif', label: 'Serif' },
    { id: 'sans-serif', label: 'Sans' },
    { id: 'monospace', label: 'Mono' }
  ];
  const fontSizes = [9, 10, 11, 12, 14, 16, 18, 24, 32];
  const tableDimensions = [1, 2, 3, 4, 5, 6, 7, 8];
  const lineSpacings = [
    { id: 1000, label: '1.0' },
    { id: 1150, label: '1.15' },
    { id: 1500, label: '1.5' },
    { id: 2000, label: '2.0' }
  ];
  const imageAlignments: Array<{ id: NonNullable<SupportedImageAttrs['alignment']>; label: string }> = [
    { id: 'inline', label: 'Inline' },
    { id: 'left', label: 'Left' },
    { id: 'center', label: 'Center' },
    { id: 'right', label: 'Right' }
  ];
  const tableCellBackgrounds: Array<{ id: NonNullable<SupportedTableCellAttrs['backgroundColor']> | 'none'; labelKey: UiStringKey }> = [
    { id: 'none', labelKey: 'tableCellBackgroundNone' },
    { id: '#f1f5f9', labelKey: 'tableCellBackgroundLightGray' },
    { id: '#fff3bf', labelKey: 'tableCellBackgroundLightYellow' },
    { id: '#dbeafe', labelKey: 'tableCellBackgroundLightBlue' },
    { id: '#dcfce7', labelKey: 'tableCellBackgroundLightGreen' }
  ];
  const tableCellAlignments: Array<{ id: NonNullable<SupportedTableCellAttrs['align']> | 'inherit'; labelKey: UiStringKey }> = [
    { id: 'inherit', labelKey: 'tableCellAlignInherit' },
    { id: 'left', labelKey: 'alignLeft' },
    { id: 'center', labelKey: 'alignCenter' },
    { id: 'right', labelKey: 'alignRight' },
    { id: 'justify', labelKey: 'alignJustify' }
  ];
  const localCommentAuthor = 'Local User';
  const localTrackedChangeAuthor = 'Local User';
  const maxCommentBodyChars = 2000;
  const maxNoteBodyChars = 4000;

  let contentsDialog: ContentsDialog;
  let pasteDialog: PasteDialog;
  let historyDialog: HistoryDialog;
  let noteDialog: NoteDialog;
  let propertiesOpen = $state(false);
  let warningsOpen = $state(false);
  let title = $state('900Word');
  let status = $state(translate('en-US', 'starting'));
  let activeView = $state<ViewId>('start');
  let activeRibbonTab = $state<RibbonTabId>('home');
  let editorViewMode = $state<EditorViewMode>('page-layout');
  let zoomChoice = $state<EditorZoomChoice>('fit-width');
  let customZoomPercent = $state(100);
  let showRulers = $state(false);
  let editorViewportWidth = $state(0);

  function observeViewportWidth(element: HTMLElement) {
    // At fit width, changing zoom can resize the observed element vertically.
    // Publish width changes on the next frame to avoid a WebKit resize loop.
    let frame = 0;
    const observer = new ResizeObserver(() => {
      if (frame || editorViewportWidth === element.clientWidth) return;
      frame = requestAnimationFrame(() => {
        frame = 0;
        editorViewportWidth = element.clientWidth;
      });
    });
    observer.observe(element);
    return {
      destroy() {
        cancelAnimationFrame(frame);
        observer.disconnect();
      }
    };
  }

  let plainText = $state('');
  let stats = $state<CoreDocumentStats>({ word_count: 0, character_count: 0, block_count: 0 });
  let spellIssues = $state<SpellIssue[]>([]);
  let projectionWarnings = $state<string[]>([]);
  let pdfPageRangeMode = $state<PdfPageRangeMode>('all');
  let pdfPageStartInput = $state('1');
  let pdfPageEndInput = $state('1');
  let fileState = $state<DocumentFileState>({
    has_current_path: false,
    dirty: false,
    overwrite_protected: false,
    recent_documents: [],
    recovery_documents: [],
    recovery_warning: null
  });
  let templates = $state<TemplateSummary[]>([]);
  let selectedTemplateId = $state('blank');
  let userTemplateName = $state('');
  let selectedStyleId = $state('body');
  let selectedFontFamily = $state('system-ui');
  let selectedFontSize = $state(12);
  let selectedTextColor = $state('#20242c');
  let selectedHighlightColor = $state('#fff3bf');
  let selectedLineSpacing = $state(1150);
  let spacingBefore = $state(0);
  let spacingAfter = $state(3);
  let firstLineIndent = $state(0);
  let activeFormatting = $state<EditorFormattingSnapshot>(emptyFormattingSnapshot());
  let imageAltText = $state('Image');
  let imageCaption = $state('');
  let imageAlignment = $state<NonNullable<SupportedImageAttrs['alignment']>>('inline');
  let imageScalePercent = $state(100);
  let tableCellBackground = $state<NonNullable<SupportedTableCellAttrs['backgroundColor']> | 'none'>('none');
  let tableCellAlignment = $state<NonNullable<SupportedTableCellAttrs['align']> | 'inherit'>('inherit');
  let tableCellBorder = $state<NonNullable<SupportedTableCellAttrs['border']>>('visible');
  let tableColumnWidthPercent = $state(50);
  let spellIssueRanges = $state<EditorSpellIssueRange[]>([]);
  let spellPopover = $state<{
    issue: EditorSpellIssueRange;
    x: number;
    y: number;
  } | null>(null);
  let objectsPanelOpen = $state(false);
  let layoutPanelOpen = $state(false);
  let spellingPanelOpen = $state(false);
  let activeSpellIssueKey = $state<string | null>(null);
  let lastSpellCheckDictionary = $state('');
  let lastSpellCheckWarnings = $state<string[]>([]);
  let statsPanelOpen = $state(false);
  let inspectorPanelOpen = $state(false);
  let ignoredSpellWords = new Set<string>();
  let ignoredSpellInstances = new Set<string>();
  let pageSetup = $state<PageSetup>(defaultPageSetup());
  let pageRegionDraft = $state(createPageRegionDraft());
  let datePageField = $state<DatePageField>('date');
  const pageRegionLabels: Record<PageRegionKind, { text: UiStringKey; fields: UiStringKey; id?: string }> = {
    header: { text: 'header', fields: 'headerFields' },
    footer: { text: 'footer', fields: 'footerFields' },
    first_header: { text: 'firstHeader', fields: 'firstHeaderFields' },
    first_footer: { text: 'firstFooter', fields: 'firstFooterFields' },
    even_header: { text: 'evenHeader', fields: 'evenHeaderFields', id: 'even-header' },
    even_footer: { text: 'evenFooter', fields: 'evenFooterFields', id: 'even-footer' }
  };
  let findQuery = $state('');
  let replaceText = $state('');
  let findCaseSensitive = $state(false);
  let findRanges = $state<EditorFindMatch[]>([]);
  let activeFindIndex = $state(-1);
  let findPanelOpen = $state(false);
  let navigationPanelOpen = $state(false);
  let linkPanelOpen = $state(false);
  let linkHrefInput = $state('');
  let selectedLinkTargetId = $state('');
  let commentsPanelOpen = $state(false);
  let reviewPanelOpen = $state(false);
  let notesPanelOpen = $state(false);
  let newCommentBody = $state('');
  let selectedCommentText = $state('');
  let activeCommentId = $state<string | null>(null);
  let activeTrackedChangeId = $state<string | null>(null);
  let commentFilter = $state<'all' | 'unresolved' | 'resolved'>('unresolved');
  let reviewChangeFilter = $state<'all' | 'insertions' | 'deletions'>('all');
  let activeMenu = $state<MainMenuId | null>(null);
  let exportMenuOpen = $state(false);
  let navigatorHeadings = $state<DocumentOutlineEntry[]>([]);
  let linkTargets = $state<DocumentLinkTarget[]>([]);
  let dictionaries = $state<DictionaryInfo[]>([]);
  let personalDictionaryWords = $state<string[]>([]);
  let personalDictionaryError = $state<string | null>(null);
  let installDictionaryLanguageTag = $state('en-US');
  let installDictionaryAffPath = $state<string | null>(null);
  let installDictionaryDicPath = $state<string | null>(null);
  let removingDictionaryLanguageTag = $state<string | null>(null);
  let settings = $state<Settings>({
    telemetry_enabled: false,
    language_tag: 'en-US',
    ui_locale: 'en-US',
    high_contrast: false,
    large_toolbar: false,
    reduced_motion: false,
    low_resource: false,
    smart_typing: defaultSmartTypingSettings()
  });
  let uiDirection = $derived(localeDirection(settings.ui_locale));
  let normalizedDictionaryLanguageTag = $derived(normalizeDictionaryLanguageTag(settings.language_tag));
  let selectedDictionary = $derived(
    dictionaries.find((dictionary) => dictionaryMatchesSelectedLanguage(dictionary, normalizedDictionaryLanguageTag))
  );
  let personalDictionaryLanguageTag = $derived(selectedDictionary?.language_tag ?? normalizedDictionaryLanguageTag);
  let canInstallDictionary = $derived(
    installDictionaryLanguageTag.trim().length > 0 && Boolean(installDictionaryAffPath && installDictionaryDicPath)
  );
  let selectedTemplate = $derived(
    templates.find((template) => template.id === selectedTemplateId) ?? templates[0]
  );
  let templateCards = $derived(
    templates.map((template) => ({
      template,
      metadata: buildTemplateCardMetadata(template)
    }))
  );
  let canSaveUserTemplate = $derived(userTemplateName.trim().length > 0);
  const shortcutPlatform = shortcutPlatformFromNavigator();
  const pasteShortcut = normalizeShortcutLabel({ primary: true, key: 'V' }, shortcutPlatform);
  let documentState = $state.raw<DocumentState | undefined>(undefined);
  let hasContents = $derived(Boolean(documentState && tableOfContentsBlockIndex(documentState) >= 0));
  let editorEditable = $derived(documentState ? canEditProjectedDocument(documentState) : false);
  let commentThreads = $derived(sortedCommentThreads(documentState));
  let noteSummaries = $derived(noteSummariesInDocument(documentState));
  let trackedChanges = $derived(trackedChangesInDocument(documentState));
  let trackChangesRecording = $derived(Boolean(documentState?.track_changes?.recording));
  let unresolvedCommentCount = $derived(commentThreads.filter((comment) => !comment.resolved).length);
  let trackedChangeCount = $derived(trackedChanges.length);
  let filteredCommentThreads = $derived(
    commentThreads.filter((comment) => {
      if (commentFilter === 'resolved') {
        return comment.resolved;
      }
      if (commentFilter === 'unresolved') {
        return !comment.resolved;
      }
      return true;
    })
  );
  let filteredTrackedChanges = $derived(
    trackedChanges.filter((change) => {
      if (reviewChangeFilter === 'insertions') {
        return change.kind === 'insertion';
      }
      if (reviewChangeFilter === 'deletions') {
        return change.kind === 'deletion';
      }
      return true;
    })
  );
  let selectionWordCount = $derived(activeFormatting.selectionWordCount);
  let expandedStats = $derived<ExpandedDocumentStats>(
    buildExpandedDocumentStats({
      coreStats: stats,
      document: documentState,
      plainText,
      selectionWordCount,
      pageSetup
    })
  );
  let inspectorSummary = $derived<DocumentInspectorSummary>(
    buildDocumentInspectorSummary({
      coreStats: stats,
      document: documentState,
      fileState,
      plainText,
      selectionWordCount
    })
  );
  let fitWidthZoom = $derived(
    editorViewMode === 'page-layout' ? fitWidthZoomPercent(pageSetup, editorViewportWidth, showRulers ? 22 : 0) : 100
  );
  let effectiveZoomPercent = $derived(zoomChoice === 'fit-width' ? fitWidthZoom : customZoomPercent);
  let editorSurfaceStyle = $derived(editorViewportStyle(pageSetup, effectiveZoomPercent));
  let currentPageFormatLabel = $derived(pageFormats.find((format) => format.id === currentPageFormatId())?.label ?? tr('custom'));
  let marginSummary = $derived(pageMarginSummaryLabel());
  let pdfPageRangeOptionsPreview = $derived(pdfExportOptions());
  let pdfPageRangeInvalid = $derived(pdfPageRangeMode === 'range' && pdfPageRangeOptionsPreview === null);
  let headingLevelCounts = $derived({
    h1: navigatorHeadings.filter((heading) => heading.level === 1).length,
    h2: navigatorHeadings.filter((heading) => heading.level === 2).length,
    h3: navigatorHeadings.filter((heading) => heading.level === 3).length
  });
  let tableCount = $derived(countDocumentTables(documentState));
  let selectedObjectLabel = $derived(
    activeFormatting.image ? tr('imageControls') : activeFormatting.table ? tr('tables') : tr('noObjectSelected')
  );
  let activeFindLabel = $derived(
    findRanges.length === 0 ? '0' : tr('matchCount', { current: activeFindIndex + 1, total: findRanges.length })
  );
  let linkTargetCounts = $derived({
    headings: linkTargets.filter((target) => target.kind === 'heading').length,
    bookmarks: linkTargets.filter((target) => target.kind === 'bookmark').length
  });
  let activeSpellIssue = $derived<EditorSpellIssueRange | undefined>(
    spellIssueRanges.find((issue) => spellInstanceKey(issue) === activeSpellIssueKey) ?? spellIssueRanges[0]
  );
  let activeSpellIssueIndex = $derived(
    activeSpellIssue ? spellIssueRanges.findIndex((issue) => spellInstanceKey(issue) === spellInstanceKey(activeSpellIssue)) : -1
  );
  let visibleDictionaryLabel = $derived(
    lastSpellCheckDictionary || selectedDictionary?.display_name || settings.language_tag
  );
  let showWorkspaceSidebar = $derived(activeView === 'editor' && (
    commentsPanelOpen || notesPanelOpen || reviewPanelOpen || navigationPanelOpen ||
    objectsPanelOpen || layoutPanelOpen || spellingPanelOpen || (warningsOpen && projectionWarnings.length > 0)
  ));
  let showContextInspector = $derived(activeView === 'editor' && !settings.low_resource && propertiesOpen);
  let contextInspectorTitle = $derived(contextInspectorLabel());
  let editorSyncQueue = Promise.resolve();
  let editorLoadGeneration = 0;
  let editorSyncError: string | null = null;
  let extraEditorCommand: DocumentCommand | undefined;
  let spellCheckRequestId = 0;
  let focusEditorAfterAction = false;
  let documentActionBusy = $state(false);
  let documentActionFocusTarget: HTMLElement | null = null;
  let restoreDocumentActionSelection: (() => boolean) | undefined;
  let draftDialog: HTMLDialogElement;
  let resolveDraftDecision: ((choice: DraftDecision) => void) | undefined;
  let tableRows = $state(2);
  let tableColumns = $state(2);
  let lastEditorSelection = $state<EditorSelectionSnapshot | undefined>();
  let editorHasStarted = $state(false);
  let editorIsEmpty = $state(true);
  let editorHost: HTMLDivElement;
  let printHost: HTMLDivElement;
  let sharingDialog: HTMLDialogElement;
  let sharingDialogContent = $state<SharingDialogContent>({ kind: 'confirmation', warning: 'pendingDeletions' });
  let findInput = $state<HTMLInputElement | undefined>();
  let replaceInput = $state<HTMLInputElement | undefined>();
  let commentBodyInput = $state<HTMLTextAreaElement | undefined>();
  let linkInput = $state<HTMLInputElement | undefined>();
  let mainMenuRoot = $state<HTMLElement | undefined>();
  let linkToolsRoot = $state<HTMLDivElement | undefined>();
  let view = $state.raw<ReturnType<typeof createEditor> | undefined>(undefined);
  const toolbarActivationState: ToolbarActivationState = { pointerCommandHandled: false };
  const draftWorkflow = createDraftWorkflow({
    drainEdits: drainEditorSyncQueue,
    hasUnsavedChanges: () => fileState.dirty || editorSyncError !== null,
    decide: askDraftDecision,
    save: saveDraft,
    setBusy: setDocumentActionBusy
  });

  $effect(() => {
    const editable = editorEditable;
    const editorLabel = tr('documentEditor');
    view?.setProps({
      attributes: {
        role: 'textbox',
        'aria-label': editorLabel,
        'aria-multiline': 'true',
        'aria-readonly': String(!editable),
        tabindex: '0',
        spellcheck: 'true',
        autocapitalize: 'sentences'
      }
    });
  });

  $effect(() => {
    settings.language_tag;
    untrack(clearSpellDecorations);
  });

  function setDocumentActionBusy(busy: boolean) {
    if (busy === documentActionBusy) {
      return;
    }
    if (busy) {
      documentActionFocusTarget = document.activeElement instanceof HTMLElement ? document.activeElement : null;
      const currentView = view;
      const editorDocument = currentView?.state.doc;
      const editorHadFocus = currentView?.dom.contains(documentActionFocusTarget);
      const selection = snapshotEditorDomSelection(currentView) ??
        (editorHadFocus && currentView ? snapshotEditorSelection(currentView) : lastEditorSelection);
      restoreDocumentActionSelection = () => {
        if (!currentView || view !== currentView || view.state.doc !== editorDocument ||
            activeView !== 'editor' || !selection || (selection.empty && !editorHadFocus)) {
          return false;
        }
        restoreEditorSelection(currentView, selection);
        currentView.focus();
        return true;
      };
    }
    documentActionBusy = busy;
    if (!busy) {
      const target = documentActionFocusTarget;
      const restoreSelection = restoreDocumentActionSelection;
      documentActionFocusTarget = null;
      restoreDocumentActionSelection = undefined;
      const focusEditor = focusEditorAfterAction;
      focusEditorAfterAction = false;
      void tick().then(() => {
        if (focusEditor && !documentActionBusy && activeView === 'editor') {
          view?.focus();
          return;
        }
        requestAnimationFrame(() => {
          if (documentActionBusy || document.querySelector('dialog[open]') ||
              restoreSelection?.() || document.activeElement !== document.body) {
            return;
          }
          if (target && target !== document.body && target.isConnected && target.getClientRects().length > 0) {
            target.focus({ preventScroll: true });
          } else if (activeView === 'editor') {
            view?.focus();
          }
        });
      });
    }
  }

  function askDraftDecision(): Promise<DraftDecision> {
    draftDialog.returnValue = 'cancel';
    draftDialog.showModal();
    draftDialog.querySelector<HTMLButtonElement>('[value="cancel"]')?.focus();
    return new Promise((resolve) => {
      resolveDraftDecision = resolve;
    });
  }

  function finishDraftDecision() {
    const choice = draftDialog.returnValue;
    resolveDraftDecision?.(choice === 'save' || choice === 'discard' ? choice : 'cancel');
    resolveDraftDecision = undefined;
  }

  function navigateDecision(event: KeyboardEvent) {
    if (!isDialogTab(event)) {
      return;
    }
    const dialog = event.currentTarget;
    if (!(dialog instanceof HTMLDialogElement)) return;
    const buttons = Array.from(dialog.querySelectorAll('button'));
    const current = buttons.findIndex((button) => button === document.activeElement);
    const next = current === -1 ? (event.shiftKey ? buttons.length - 1 : 0) :
      wrapIndex(current + (event.shiftKey ? -1 : 1), buttons.length);
    event.preventDefault();
    buttons[next]?.focus();
  }

  async function replaceCurrentDocument(action: () => Promise<void>) {
    return draftWorkflow.transition(async () => {
      if (!await draftWorkflow.allowReplacement()) {
        return false;
      }
      const before = view;
      await action();
      focusEditorAfterAction = view !== before && activeView === 'editor';
      return true;
    });
  }

  function guardDocumentMutation<Args extends unknown[]>(action: (...args: Args) => Promise<void>) {
    return async (...args: Args) => {
      await draftWorkflow.mutate(() => action(...args)).catch(setStatusFromError);
    };
  }

  async function loadNewDocument(openEditor: boolean) {
    const document = await invoke<DocumentState>('new_document');
    await loadDocumentIntoEditor(document, '', true);
    await refreshFileState();
    if (openEditor) {
      activeView = 'editor';
    }
  }

  async function newDocument() {
    await replaceCurrentDocument(() => loadNewDocument(true)).catch(setStatusFromError);
  }

  async function newDocumentFromTemplate(templateId = selectedTemplateId) {
    await replaceCurrentDocument(async () => {
      const document = await invoke<DocumentState>('new_document_from_template', { templateId });
      await loadDocumentIntoEditor(document, tr('templateLoaded'), true);
      await refreshFileState();
      selectedTemplateId = templateId;
      activeView = 'editor';
    }).catch(setStatusFromError);
  }

  async function requestDocumentExit(action: 'close' | 'quit') {
    await replaceCurrentDocument(async () => {
      await invoke('complete_document_exit', { action });
    }).catch(setStatusFromError);
  }

  async function refreshTemplates(preferredTemplateId = selectedTemplateId) {
    const nextTemplates = await invoke<TemplateSummary[]>('list_templates');
    templates = nextTemplates;
    if (templates.some((template) => template.id === preferredTemplateId)) {
      selectedTemplateId = preferredTemplateId;
    } else {
      selectedTemplateId = templates[0]?.id ?? 'blank';
    }
  }

  const saveCurrentDocumentAsTemplate = guardDocumentMutation(async () => {
    if (!canSaveUserTemplate) {
      return;
    }
    try {
      await waitForEditorSync();
      const summary = await invoke<TemplateSummary>('save_current_document_as_template', {
        displayName: userTemplateName
      });
      userTemplateName = '';
      await refreshTemplates(summary.id);
      status = tr('templateSaved');
    } catch {
      status = tr('templateSaveFailed');
    }
  });

  async function deleteSelectedUserTemplate() {
    if (!selectedTemplate?.deletable) {
      return;
    }
    try {
      await invoke('delete_user_template', {
        templateId: selectedTemplate.id
      });
      await refreshTemplates('blank');
      status = tr('templateDeleted');
    } catch {
      status = tr('templateDeleteFailed');
    }
  }

  async function loadDocumentIntoEditor(document: DocumentState, nextStatus: string, newDraft = false) {
    editorLoadGeneration += 1;
    editorSyncQueue = Promise.resolve();
    editorSyncError = null;
    spellCheckRequestId += 1;
    documentState = document;
    if (activeCommentId && !document.comments?.[activeCommentId]) {
      activeCommentId = null;
    }
    if (newDraft) {
      notesPanelOpen = false;
      statsPanelOpen = false;
      inspectorPanelOpen = false;
      commentsPanelOpen = false;
      reviewPanelOpen = false;
      warningsOpen = false;
      findPanelOpen = false;
      navigationPanelOpen = false;
      linkPanelOpen = false;
      layoutPanelOpen = false;
      objectsPanelOpen = false;
      spellingPanelOpen = false;
      activeRibbonTab = 'home';
    }
    if (newDraft && !settings.low_resource && Object.keys(document.comments ?? {}).length > 0) {
      commentsPanelOpen = true;
    }
    if (newDraft && !settings.low_resource && window.innerWidth >= 960 && noteSummariesInDocument(document).length > 0) {
      notesPanelOpen = true;
    }
    if (newDraft && !settings.low_resource && (trackedChangesInDocument(document).length > 0 || document.track_changes?.recording)) {
      reviewPanelOpen = true;
    }
    title = document.meta.title;
    plainText = documentToText(document);
    navigatorHeadings = documentOutline(document);
    linkTargets = documentLinkTargets(document);
    editorIsEmpty = plainText.trim().length === 0;
    editorHasStarted = !editorIsEmpty;
    pageSetup = document.sections[0]?.page ?? defaultPageSetup();
    pageRegionDraft = createPageRegionDraft(document.sections[0]?.page_regions);
    projectionWarnings = collectDocumentWarnings(document);
    spellIssues = [];
    spellIssueRanges = [];
    spellPopover = null;
    activeSpellIssueKey = null;
    lastSpellCheckDictionary = '';
    lastSpellCheckWarnings = [];
    ignoredSpellInstances = new Set();
    lastEditorSelection = undefined;
    status = nextStatus;
    const previous = newDraft ? undefined : view?.state.selection;
    view?.destroy();
    view = createEditor(editorHost, document, handleEditorChange, {
      editable: editorEditable,
      trackChanges: {
        recording: Boolean(document.track_changes?.recording),
        author: localTrackedChangeAuthor
      },
      smartTyping: () => settings.smart_typing ?? defaultSmartTypingSettings(),
      onReviewLimit: (kind) => {
        status = tr(({
          paste: 'reviewPasteLimit',
          drop: 'reviewDropLimit',
          delete: 'reviewDeleteLimit',
          boundary: 'reviewBoundaryLimit'
        } as const)[kind]);
      },
      onSelectionChange: (selection) => {
        lastEditorSelection = selection;
        refreshSelectionFormatting(selection);
      }
    });
    if (previous && editorEditable) {
      const selection = mappedSelection(previous, view.state.doc);
      view.dispatch(view.state.tr.setSelection(selection).scrollIntoView());
      lastEditorSelection = snapshotEditorSelection(view);
    }
    refreshSelectionFormatting();
    refreshFindState();
    await refreshDocumentStats();
  }

  function handleEditorChange(change: EditorProjectedChange) {
    plainText = change.text;
    navigatorHeadings = documentOutlineFromEditableBlocks(change.blocks);
    linkTargets = documentLinkTargetsFromEditableBlocks(change.blocks);
    editorHasStarted = true;
    editorIsEmpty = change.text.trim().length === 0;
    refreshFindState();
    clearSpellDecorations();
    refreshSelectionFormatting();
    const generation = editorLoadGeneration;
    const additionalCommand = extraEditorCommand;
    editorSyncQueue = editorSyncQueue
      .then(() => syncEditorChange(change, generation, additionalCommand))
      .then(() => {
        editorSyncError = null;
      })
      .catch((error: unknown) => {
        editorSyncError = error instanceof Error ? error.message : String(error);
        status = editorSyncError;
      });
  }

  async function syncEditorChange(
    change: EditorProjectedChange,
    generation: number,
    additionalCommand: DocumentCommand | undefined
  ) {
    if (generation !== editorLoadGeneration || !documentState || !editorEditable) {
      return;
    }

    const commands = buildEditorSyncCommands(documentState, change.blocks);
    if (additionalCommand) {
      commands.push(additionalCommand);
    }
    if (commands.length === 0) {
      return;
    }

    const nextDocument = await invoke<DocumentState>('apply_document_commands', { commands });
    if (generation !== editorLoadGeneration) {
      return;
    }
    documentState = nextDocument;
    navigatorHeadings = documentOutline(nextDocument);
    linkTargets = documentLinkTargets(nextDocument);
    projectionWarnings = collectDocumentWarnings(nextDocument);
    fileState = { ...fileState, dirty: true };
    await refreshDocumentStats();
  }

  function applyEditorEditWithCommand(command: DocumentCommand, applyEdit: () => boolean) {
    extraEditorCommand = command;
    try {
      return applyEdit();
    } finally {
      extraEditorCommand = undefined;
    }
  }

  async function refreshDocumentStats() {
    try {
      stats = await invoke<CoreDocumentStats>('get_document_stats');
    } catch (error) {
      setStatusFromError(error);
    }
  }

  async function refreshFileState() {
    fileState = await invoke<DocumentFileState>('get_document_file_state');
  }

  async function drainEditorSyncQueue() {
    flushPendingEditorChanges(view);
    let pending: Promise<void>;
    do {
      pending = editorSyncQueue;
      await pending;
      flushPendingEditorChanges(view);
    } while (pending !== editorSyncQueue);
  }

  async function waitForEditorSync() {
    await drainEditorSyncQueue();
    if (editorSyncError) {
      throw new Error(editorSyncError);
    }
  }

  async function openDocumentAtPath(path: string) {
    const isDocx = path.trim().toLocaleLowerCase().endsWith('.docx');
    const document = await invoke<DocumentState>(isDocx ? 'open_docx_document' : 'open_document', {
      path
    });
    await loadDocumentIntoEditor(document, isDocx ? tr('docxImported') : tr('documentOpened'), true);
    await refreshFileState();
    activeView = 'editor';
  }

  async function openDocumentWithDialog() {
    await draftWorkflow.transition(async () => {
      const selected = await openDialog({
        multiple: false,
        filters: documentFileFilters
      });
      if (typeof selected !== 'string' || !await draftWorkflow.allowReplacement()) {
        return false;
      }
      await openDocumentAtPath(selected);
      return true;
    }).catch(setStatusFromError);
  }

  async function openRecentDocument(token: string) {
    await replaceCurrentDocument(async () => {
      const document = await invoke<DocumentState>('open_recent_document', { token });
      await loadDocumentIntoEditor(document, tr('documentOpened'), true);
      await refreshFileState();
      activeView = 'editor';
    }).catch(setStatusFromError);
  }

  async function saveDraft(saveAs = false): Promise<boolean> {
    await waitForEditorSync();
    if (saveAs || !fileState.has_current_path || fileState.overwrite_protected) {
      const selected = await saveDialog({
        defaultPath: defaultDocumentFileName(),
        filters: odtFileFilters
      });
      if (!selected) {
        return false;
      }
      fileState = await invoke<DocumentFileState>('save_document_as', { path: selected });
      status = tr('documentSavedAs');
    } else {
      fileState = await invoke<DocumentFileState>('save_document');
      status = tr('documentSaved');
    }
    return true;
  }

  async function saveCurrentDocument() {
    await draftWorkflow.mutate(() => saveDraft());
  }

  async function saveDocumentAsWithDialog() {
    await draftWorkflow.mutate(() => saveDraft(true));
  }

  const autosaveDocument = guardDocumentMutation(async () => {
    await waitForEditorSync();
    await invoke<RecoveryDocumentSummary>('autosave_document');
    await refreshFileState();
    status = tr('autosaveUpdated');
  });

  const insertImageWithDialog = guardDocumentMutation(async () => {
    if (!editorEditable) {
      status = tr('editorReadOnly');
      return;
    }
    const blockIndex = editorTopLevelInsertionIndex(view, lastEditorSelection);
    if (blockIndex === undefined) {
      status = tr('reviewBoundaryLimit');
      return;
    }
    const selected = await openDialog({
      multiple: false,
      filters: imageFileFilters
    });
    if (typeof selected !== 'string') {
      return;
    }
    await waitForEditorSync();
    if (!editorEditable) {
      status = tr('editorReadOnly');
      return;
    }
    try {
      const document = await invoke<DocumentState>('import_image', {
        path: selected,
        sectionIndex: 0,
        blockIndex
      });
      await loadDocumentIntoEditor(document, tr('imageInserted'));
      await refreshFileState();
    } catch (error) {
      setStatusFromError(error);
    }
  });

  async function recoverDocument(token: string) {
    await replaceCurrentDocument(async () => {
      const document = await invoke<DocumentState>('recover_document', { token });
      await loadDocumentIntoEditor(document, tr('recoveryOpened'), true);
      await refreshFileState();
      activeView = 'editor';
    }).catch(setStatusFromError);
  }

  const discardRecovery = guardDocumentMutation(async (token: string) => {
    await invoke('discard_recovery', {
      token
    });
    await refreshFileState();
    status = tr('recoveryDiscarded');
  });

  async function loadShellState() {
    settings = await invoke<Settings>('get_settings');
    installDictionaryLanguageTag = normalizeDictionaryLanguageTag(settings.language_tag);
    dictionaries = await invoke<DictionaryInfo[]>('list_dictionaries');
    await refreshPersonalDictionaryWords(false);
    await refreshTemplates();
  }

  async function refreshDictionaries() {
    try {
      dictionaries = await invoke<DictionaryInfo[]>('list_dictionaries');
      await refreshPersonalDictionaryWords(false);
      status = tr('dictionaryListRefreshed');
    } catch (error) {
      setStatusFromError(error);
    }
  }

  async function chooseDictionaryAffFile() {
    const selected = await openDialog({
      multiple: false,
      directory: false,
      filters: [{ name: tr('dictionaryAffFile'), extensions: ['aff'] }]
    });
    if (typeof selected === 'string') {
      installDictionaryAffPath = selected;
    }
  }

  async function chooseDictionaryDicFile() {
    const selected = await openDialog({
      multiple: false,
      directory: false,
      filters: [{ name: tr('dictionaryDicFile'), extensions: ['dic'] }]
    });
    if (typeof selected === 'string') {
      installDictionaryDicPath = selected;
    }
  }

  async function installDictionary() {
    const languageTag = normalizeDictionaryLanguageTag(installDictionaryLanguageTag);
    if (!languageTag || !installDictionaryAffPath || !installDictionaryDicPath) {
      return;
    }
    try {
      const installed = await invoke<DictionaryInfo>('install_user_dictionary', {
        languageTag,
        affPath: installDictionaryAffPath,
        dicPath: installDictionaryDicPath
      });
      dictionaries = await invoke<DictionaryInfo[]>('list_dictionaries');
      settings.language_tag = installed.language_tag;
      installDictionaryLanguageTag = installed.language_tag;
      installDictionaryAffPath = null;
      installDictionaryDicPath = null;
      await refreshPersonalDictionaryWords(false);
      await checkSpelling();
      status = tr('dictionaryInstallSuccess');
    } catch (error) {
      status = dictionaryInstallErrorStatus(error);
    }
  }

  async function refreshPersonalDictionaryWords(announce = true) {
    if (personalDictionaryLanguageTag.trim().length === 0) {
      personalDictionaryWords = [];
      personalDictionaryError = tr('personalDictionaryUnavailable');
      if (announce) {
        status = tr('personalDictionaryUnavailable');
      }
      return;
    }
    try {
      personalDictionaryWords = await invoke<string[]>('list_personal_dictionary_words', {
        languageTag: personalDictionaryLanguageTag
      });
      personalDictionaryError = null;
      if (announce) {
        status = tr('personalDictionaryRefreshed');
      }
    } catch {
      personalDictionaryWords = [];
      personalDictionaryError = tr('personalDictionaryUnavailable');
      if (announce) {
        status = tr('personalDictionaryUnavailable');
      }
    }
  }

  function dictionaryInstallErrorStatus(error: unknown) {
    const message = typeof error === 'string' ? error : '';
    if (message === 'invalid language') {
      return tr('dictionaryInstallInvalidLanguage');
    }
    if (message === 'unsupported file') {
      return tr('dictionaryInstallUnsupportedFile');
    }
    return tr('dictionaryInstallFailed');
  }

  function dictionaryRemovalErrorStatus(error: unknown) {
    const message = typeof error === 'string' ? error : '';
    if (message === 'invalid language') {
      return tr('dictionaryRemoveInvalidLanguage');
    }
    return tr('dictionaryRemoveFailed');
  }

  async function handleDictionarySelectionChanged() {
    await tick();
    await refreshPersonalDictionaryWords(false);
  }

  async function removeInstalledUserDictionary(dictionary: DictionaryInfo) {
    if (!dictionary.user || dictionary.bundled) {
      return;
    }
    removingDictionaryLanguageTag = dictionary.language_tag;
    const removedActiveDictionary = dictionaryMatchesSelectedLanguage(
      dictionary,
      normalizeDictionaryLanguageTag(settings.language_tag)
    );
    try {
      await invoke('remove_user_dictionary', {
        languageTag: dictionary.language_tag
      });
      dictionaries = await invoke<DictionaryInfo[]>('list_dictionaries');
      if (removedActiveDictionary) {
        const fallbackDictionary =
          dictionaries.find((candidate) => candidate.language_tag === 'en-US' && candidate.bundled) ??
          dictionaries[0];
        settings.language_tag = fallbackDictionary?.language_tag ?? 'en-US';
      }
      await refreshPersonalDictionaryWords(false);
      await checkSpelling();
      status = tr('dictionaryRemoveSuccess');
    } catch (error) {
      status = dictionaryRemovalErrorStatus(error);
    } finally {
      removingDictionaryLanguageTag = null;
    }
  }

  async function removePersonalDictionaryWord(word: string) {
    try {
      personalDictionaryWords = await invoke<string[]>('remove_from_personal_dictionary', {
        word,
        languageTag: personalDictionaryLanguageTag
      });
      personalDictionaryError = null;
      ignoredSpellWords.delete(normalizeSpellWord(word));
      await checkSpelling();
      status = tr('personalDictionaryWordRemoved');
    } catch {
      personalDictionaryError = tr('personalDictionaryUnavailable');
      status = tr('personalDictionaryUnavailable');
    }
  }

  async function saveSettings() {
    try {
      settings = await invoke<Settings>('update_settings', {
        settings
      });
      await refreshPersonalDictionaryWords(false);
      status = tr('settingsUpdated');
    } catch (error) {
      setStatusFromError(error);
    }
  }

  async function resetSettings() {
    try {
      settings = await invoke<Settings>('reset_settings');
      await refreshPersonalDictionaryWords(false);
      status = tr('settingsReset');
    } catch (error) {
      setStatusFromError(error);
    }
  }

  async function showSharingDialog(content: SharingDialogContent) {
    sharingDialogContent = content;
    await tick();
    sharingDialog.returnValue = 'cancel';
    const closed = new Promise<boolean>((resolve) => {
      sharingDialog.addEventListener('close', () => resolve(sharingDialog.returnValue === 'continue'), { once: true });
    });
    sharingDialog.showModal();
    sharingDialog.querySelector('button')?.focus();
    return closed;
  }

  function pdfExportOptions(): PdfExportOptions | null {
    return buildPdfExportOptions(pdfPageRangeMode, pdfPageStartInput, pdfPageEndInput);
  }

  const exportSuccess: Record<ExportFormat, UiStringKey> = {
    txt: 'exportTxtSaved', html: 'exportHtmlSaved', docx: 'exportDocxSaved', pdf: 'exportPdfSaved'
  };

  async function shareDocument(format: ExportFormat | 'print') {
    try {
      await draftWorkflow.mutate(async () => {
        const options = format === 'pdf' ? pdfExportOptions() : {};
        if (!options) {
          status = tr('exportPdfInvalidRange');
          return;
        }
        await waitForEditorSync();
        const warning = exportReviewWarning(documentState, format);
        if (warning && !await showSharingDialog({ kind: 'confirmation', warning })) {
          return;
        }
        if (format === 'print') {
          const html = await invoke<string | null>('print_document');
          if (html !== null) await printIsolatedHtml(printHost, html, tr('printFrame'));
          status = tr('printPrepared');
          return;
        }
        const path = await chooseExportPath(format);
        if (!path) return;
        const result = await invoke<ExportFileResult>(`export_${format}_to_path`,
          format === 'pdf' ? { path, options } : { path });
        status = tr(exportSuccess[format], { bytes: result.byte_len });
        if (format === 'pdf' && result.encoding_replacement_count > 0) {
          const { examples } = substitutionSummary(result.warnings);
          await showSharingDialog({ kind: 'pdf', warning: tr('pdfReplacements', { count: result.encoding_replacement_count, examples }) });
        }
      });
    } catch (error) {
      if (String(error) === 'print preview already open') status = tr('closePrintPreview');
      else if ((error instanceof Error && error.message === 'print unavailable') || error === 'print unavailable') {
        status = tr('printUnavailable');
      } else setStatusFromError(error);
    }
  }

  const exportText = () => shareDocument('txt');
  const exportHtml = () => shareDocument('html');
  const exportPdf = () => shareDocument('pdf');
  const exportDocx = () => shareDocument('docx');
  const printDocument = () => shareDocument('print');

  async function checkSpelling() {
    const activeEditor = view;
    if (!activeEditor) {
      return false;
    }
    const editorDocument = activeEditor.state.doc;
    const text = editorDocSpellText(editorDocument);
    const languageTag = settings.language_tag;
    const requestId = ++spellCheckRequestId;
    const isCurrent = () => requestId === spellCheckRequestId && view === activeEditor &&
      view.state.doc === editorDocument && settings.language_tag === languageTag;
    try {
      const result = await invoke<SpellCheckResult>('check_spelling', { text, languageTag });
      if (!isCurrent()) {
        return false;
      }
      lastSpellCheckDictionary = result.dictionary_display_name;
      lastSpellCheckWarnings = result.warnings;
      spellIssues = result.issues.filter((issue) => !spellIssueIgnored(issue));
      spellIssueRanges = setEditorSpellIssues(activeEditor, spellIssues, text);
      syncActiveSpellIssue(spellIssueRanges);
      spellPopover = null;
      if (result.warnings.length > 0) {
        status = `${tr('offlineDictionaryFallback')}: ${result.dictionary_display_name}`;
      } else {
        status =
          spellIssues.length === 0
            ? tr('statusNoSpellingIssues')
            : tr('spellIssueCount', { count: spellIssues.length });
      }
      return true;
    } catch (error) {
      if (isCurrent()) {
        setStatusFromError(error);
      }
      return false;
    }
  }

  async function runSpellingPanelCheck() {
    spellingPanelOpen = true;
    activeView = 'editor';
    if (await checkSpelling() && activeSpellIssue) {
      jumpToSpellIssue(activeSpellIssue);
    }
  }

  function clearSpellDecorations() {
    spellCheckRequestId += 1;
    spellIssues = [];
    spellIssueRanges = setEditorSpellIssues(view, [], '');
    spellPopover = null;
    activeSpellIssueKey = null;
    lastSpellCheckDictionary = '';
    lastSpellCheckWarnings = [];
    ignoredSpellInstances = new Set();
  }

  function clearSpellingPanel() {
    clearSpellDecorations();
    status = tr('spellingCleared');
  }

  function toggleSpellingPanel() {
    spellingPanelOpen = !spellingPanelOpen;
    if (spellingPanelOpen) {
      activeView = 'editor';
    }
  }

  function handleEditorContextMenu(event: MouseEvent) {
    if (!view || spellIssueRanges.length === 0) {
      return;
    }
    const pos = view.posAtCoords({ left: event.clientX, top: event.clientY })?.pos;
    if (pos === undefined) {
      return;
    }
    const issue = spellIssueRanges.find((candidate) => pos >= candidate.from && pos <= candidate.to);
    if (!issue) {
      spellPopover = null;
      return;
    }
    event.preventDefault();
    activeSpellIssueKey = spellInstanceKey(issue);
    spellPopover = {
      issue,
      x: Math.min(event.clientX, window.innerWidth - 240),
      y: Math.min(event.clientY, window.innerHeight - 220)
    };
  }

  async function replaceSpellIssue(suggestion: string, issue = spellPopover?.issue ?? activeSpellIssue) {
    if (!issue || !editorEditable) {
      return;
    }
    if (replaceEditorSpellIssue(view, issue, suggestion)) {
      spellPopover = null;
      status = tr('spellingSuggestionApplied');
      try {
        await waitForEditorSync();
        await checkSpelling();
      } catch (error) {
        setStatusFromError(error);
      }
    }
  }

  function ignoreSpellIssueOnce(issue = spellPopover?.issue ?? activeSpellIssue) {
    if (!issue) {
      return;
    }
    ignoredSpellInstances.add(spellInstanceKey(issue));
    refreshVisibleSpellIssues();
    status = tr('spellIgnoredOnce');
  }

  function ignoreSpellIssueAll(issue = spellPopover?.issue ?? activeSpellIssue) {
    if (!issue) {
      return;
    }
    ignoredSpellWords.add(normalizeSpellWord(issue.word));
    refreshVisibleSpellIssues();
    status = tr('spellIgnoredAll');
  }

  async function addSpellIssueToPersonalDictionary(issue = spellPopover?.issue ?? activeSpellIssue) {
    if (!issue) {
      return;
    }
    const word = issue.word;
    try {
      await invoke('add_to_personal_dictionary', {
        word,
        languageTag: personalDictionaryLanguageTag
      });
      ignoredSpellWords.add(normalizeSpellWord(word));
      refreshVisibleSpellIssues();
      dictionaries = await invoke<DictionaryInfo[]>('list_dictionaries');
      await refreshPersonalDictionaryWords(false);
      status = tr('spellAddedToDictionary');
    } catch (error) {
      setStatusFromError(error);
    }
  }

  function refreshVisibleSpellIssues() {
    spellIssues = spellIssues.filter((issue) => !spellIssueIgnored(issue));
    spellIssueRanges = view ? setEditorSpellIssues(view, spellIssues, editorDocSpellText(view.state.doc)) : [];
    syncActiveSpellIssue(spellIssueRanges);
    spellPopover = null;
  }

  function syncActiveSpellIssue(ranges: EditorSpellIssueRange[]) {
    if (ranges.length === 0) {
      activeSpellIssueKey = null;
      return;
    }
    const activeStillVisible = ranges.some((issue) => spellInstanceKey(issue) === activeSpellIssueKey);
    if (!activeStillVisible) {
      activeSpellIssueKey = spellInstanceKey(ranges[0]);
    }
  }

  function jumpToSpellIssue(issue: EditorSpellIssueRange) {
    activeView = 'editor';
    spellingPanelOpen = true;
    activeSpellIssueKey = spellInstanceKey(issue);
    spellPopover = null;
    status = selectEditorTextRange(view, issue.from, issue.to) ? tr('spellingIssueSelected') : tr('noMatches');
  }

  function navigateSpellIssue(delta: number) {
    if (spellIssueRanges.length === 0) {
      status = tr('statusNoSpellingIssues');
      return;
    }
    const currentIndex = spellIssueRanges.findIndex((issue) => spellInstanceKey(issue) === activeSpellIssueKey);
    const nextIndex =
      currentIndex === -1 ? (delta < 0 ? spellIssueRanges.length - 1 : 0) : wrapIndex(currentIndex + delta, spellIssueRanges.length);
    jumpToSpellIssue(spellIssueRanges[nextIndex]);
  }

  function spellIssueIgnored(issue: SpellIssue) {
    return ignoredSpellWords.has(normalizeSpellWord(issue.word)) || ignoredSpellInstances.has(spellInstanceKey(issue));
  }

  function spellInstanceKey(issue: Pick<SpellIssue, 'word' | 'byte_start' | 'byte_end'>) {
    return `${normalizeSpellWord(issue.word)}:${issue.byte_start}:${issue.byte_end}`;
  }

  function normalizeSpellWord(word: string) {
    return word.trim().replace(/^'+|'+$/g, '').toLocaleLowerCase();
  }

  function normalizeDictionaryLanguageTag(languageTag: string) {
    return languageTag.trim().replaceAll('_', '-');
  }

  function dictionaryMatchesSelectedLanguage(dictionary: DictionaryInfo, normalizedLanguageTag: string) {
    return (
      dictionary.language_tag === normalizedLanguageTag ||
      (normalizedLanguageTag === 'en' && dictionary.language_tag === 'en-US')
    );
  }

  function dictionarySourceTypeLabel(dictionary: DictionaryInfo) {
    if (dictionary.bundled && dictionary.user) {
      return tr('dictionarySourceBundledUser');
    }
    if (dictionary.user) {
      return tr('dictionarySourceUser');
    }
    if (dictionary.bundled) {
      return tr('dictionarySourceBundled');
    }
    return tr('dictionarySourceLocal');
  }

  function dictionarySourceLabel(dictionary: DictionaryInfo) {
    if (dictionary.bundled && dictionary.user) {
      return tr('dictionarySourceLocal');
    }
    if (dictionary.user) {
      return tr('dictionarySourceUserFolder');
    }
    if (dictionary.bundled) {
      return tr('dictionarySourceAppBundle');
    }
    return tr('dictionarySourceLocal');
  }

  function applyInlineMark(mark: SupportedMarkName, label: string) {
    if (!editorEditable) {
      status = tr('editorReadOnly');
      return;
    }
    status = toggleEditorMark(view, mark, lastEditorSelection)
      ? tr('markToggled', { label })
      : tr('markUnavailable', { label });
  }

  function runToolbarPointerCommand(event: PointerEvent, command: () => void) {
    if (handleToolbarPointerActivation(event, toolbarActivationState, (callback) => window.setTimeout(callback, 0))) {
      runToolbarCommand(command);
    }
  }

  function runToolbarMouseCommand(event: MouseEvent, command: () => void) {
    if (handleToolbarMouseActivation(event, toolbarActivationState)) {
      runToolbarCommand(command);
    }
  }

  function runToolbarKeyboardCommand(event: MouseEvent, command: () => void) {
    if (handleToolbarClickActivation(event)) {
      runToolbarCommand(command);
    }
  }

  function runToolbarCommand(command: () => void) {
    captureToolbarSelection(true);
    restoreEditorSelection(view, lastEditorSelection);
    command();
  }

  function captureToolbarSelection(includeEmpty = false) {
    const selection = snapshotEditorDomSelection(view) ?? (view ? snapshotEditorSelection(view) : undefined);
    if (selection && (includeEmpty || !selection.empty)) {
      lastEditorSelection = selection;
    }
  }

  function refreshSelectionFormatting(selection = lastEditorSelection) {
    activeFormatting = snapshotEditorFormatting(view, selection);
    selectedStyleId = paragraphStyles.some((style) => style.id === activeFormatting.styleId)
      ? activeFormatting.styleId
      : 'body';
    selectedFontFamily = activeFormatting.textStyle.fontFamily ?? 'system-ui';
    selectedFontSize = activeFormatting.textStyle.fontSizePt ?? 12;
    selectedTextColor = activeFormatting.textStyle.textColor ?? '#20242c';
    selectedHighlightColor = activeFormatting.textStyle.highlightColor ?? '#fff3bf';
    selectedLineSpacing = activeFormatting.paragraphFormat.lineSpacing ?? 1150;
    spacingBefore = activeFormatting.paragraphFormat.spacingBefore ?? 0;
    spacingAfter = activeFormatting.paragraphFormat.spacingAfter ?? 3;
    firstLineIndent = activeFormatting.paragraphFormat.firstLineIndent ?? 0;
    imageAltText = activeFormatting.image?.altText ?? 'Image';
    imageCaption = activeFormatting.image?.caption ?? '';
    imageAlignment = activeFormatting.image?.alignment ?? 'inline';
    imageScalePercent = activeFormatting.image?.scalePercent ?? 100;
    tableCellBackground = activeFormatting.table?.cell.backgroundColor ?? 'none';
    tableCellAlignment = activeFormatting.table?.cell.align ?? 'inherit';
    tableCellBorder = activeFormatting.table?.cell.border ?? 'visible';
    tableColumnWidthPercent = activeFormatting.table?.column.widthPercent ?? 50;
    selectedCommentText = selectedEditorText(view, selection).trim();
  }

  function emptyFormattingSnapshot(): EditorFormattingSnapshot {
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

  function contextInspectorLabel() {
    if (activeFormatting.image) {
      return tr('imageControls');
    }
    if (activeFormatting.table) {
      return tr('tables');
    }
    if (activeFormatting.selectionWordCount > 0) {
      return tr('selectionWords');
    }
    if (activeFormatting.blockType === 'heading') {
      return tr('blockFormatting');
    }
    return tr('paragraphControls');
  }

  function applyImageAttrs(attrs: SupportedImageAttrs) {
    if (!editorEditable) {
      status = tr('editorReadOnly');
      return;
    }
    const changed = setSelectedImageAttrs(view, attrs, lastEditorSelection);
    refreshSelectionFormatting();
    status = changed ? tr('imageUpdated') : tr('paragraphUnchanged');
  }

  function setImageScale(value: number) {
    imageScalePercent = Math.min(200, Math.max(25, Math.round(value)));
    applyImageAttrs({ scalePercent: imageScalePercent });
  }

  function setImageAlignment(value: string) {
    if (value === 'inline' || value === 'left' || value === 'center' || value === 'right') {
      imageAlignment = value;
      applyImageAttrs({ alignment: value });
    }
  }

  function applyTableCellAttrs(attrs: SupportedTableCellAttrs) {
    if (!editorEditable) {
      status = tr('editorReadOnly');
      return;
    }
    const changed = setSelectedTableCellAttrs(view, attrs, lastEditorSelection);
    refreshSelectionFormatting();
    status = changed ? tr('tableCellUpdated') : tr('paragraphUnchanged');
  }

  function setTableCellBackground(value: string) {
    if (
      value === 'none' ||
      value === '#f1f5f9' ||
      value === '#fff3bf' ||
      value === '#dbeafe' ||
      value === '#dcfce7'
    ) {
      tableCellBackground = value;
      applyTableCellAttrs({ backgroundColor: value === 'none' ? null : value });
    }
  }

  function setTableCellAlignment(value: string) {
    if (value === 'inherit' || value === 'left' || value === 'center' || value === 'right' || value === 'justify') {
      tableCellAlignment = value;
      applyTableCellAttrs({ align: value === 'inherit' ? null : value });
    }
  }

  function setTableCellBorder(value: string) {
    if (value === 'visible' || value === 'hidden') {
      tableCellBorder = value;
      applyTableCellAttrs({ border: value });
    }
  }

  function setTableColumnWidth(value: number) {
    if (!editorEditable || !activeFormatting.table) {
      return;
    }
    const column = activeFormatting.table.column;
    const width = Math.min(column.maxPercent, Math.max(column.minPercent, Math.round(value)));
    tableColumnWidthPercent = width;
    const changed = setSelectedTableColumnWidth(view, width, lastEditorSelection);
    status = changed ? tr('tableUpdated') : tr('paragraphUnchanged');
  }

  const updateStyleFromSelection = guardDocumentMutation(async () => {
    if (!editorEditable || !documentState) {
      status = tr('editorReadOnly');
      return;
    }

    captureToolbarSelection(true);
    refreshSelectionFormatting();
    if (activeFormatting.blockType !== 'paragraph') {
      status = tr('styleUpdateNeedsParagraph');
      return;
    }

    try {
      await waitForEditorSync();
      const styleId = activeFormatting.styleId || 'body';
      const existing = documentState.styles?.[styleId];
      const style: DocumentStyle = {
        id: styleId,
        name: existing?.name ?? styleLabel(styleId),
        kind: 'Paragraph',
        parent: existing?.parent ?? null,
        properties: {
          ...(existing?.properties ?? {}),
          paragraph: paragraphAttrsToWordCoreFormat(activeFormatting.paragraphFormat)
        }
      };
      const document = await invoke<DocumentState>('apply_document_command', {
        command: {
          type: 'update_style',
          style
        }
      });
      await loadDocumentIntoEditor(document, tr('styleUpdated', { style: style.name }));
      await refreshFileState();
    } catch (error) {
      setStatusFromError(error);
    }
  });

  function paragraphAttrsToWordCoreFormat(attrs: SupportedParagraphAttrs) {
    const format: Record<string, string | number | null> = {};
    if (attrs.align !== undefined && attrs.align !== null) format.alignment = attrs.align;
    if (attrs.lineSpacing !== undefined && attrs.lineSpacing !== null) {
      format.line_spacing_per_mille = attrs.lineSpacing;
    }
    if (attrs.spacingBefore !== undefined && attrs.spacingBefore !== null) {
      format.spacing_before_mm = attrs.spacingBefore;
    }
    if (attrs.spacingAfter !== undefined && attrs.spacingAfter !== null) {
      format.spacing_after_mm = attrs.spacingAfter;
    }
    if (attrs.indentStart !== undefined && attrs.indentStart !== null) {
      format.indent_start_mm = attrs.indentStart;
    }
    if (attrs.indentEnd !== undefined && attrs.indentEnd !== null) {
      format.indent_end_mm = attrs.indentEnd;
    }
    if (attrs.firstLineIndent !== undefined && attrs.firstLineIndent !== null) {
      format.first_line_indent_mm = attrs.firstLineIndent;
    }
    return Object.keys(format).length > 0 ? format : null;
  }

  function styleLabel(styleId: string) {
    return paragraphStyles.find((style) => style.id === styleId)?.label ?? styleId;
  }

  function applyParagraph() {
    if (!editorEditable) {
      status = tr('editorReadOnly');
      return;
    }
    status = setEditorBlockType(view, 'paragraph', { style: 'body' }, lastEditorSelection)
      ? tr('paragraphApplied')
      : tr('paragraphUnchanged');
  }

  function applyParagraphStyle(styleId: string) {
    if (!editorEditable) {
      status = tr('editorReadOnly');
      return;
    }
    selectedStyleId = styleId;
    if (styleId === 'heading-1' || styleId === 'heading-2' || styleId === 'heading-3') {
      applyHeading(Number(styleId.slice(-1)));
      return;
    }
    status = setEditorBlockType(view, 'paragraph', { style: styleId }, lastEditorSelection)
      ? tr('styleApplied', { style: paragraphStyles.find((style) => style.id === styleId)?.label ?? styleId })
      : tr('styleUnchanged');
  }

  function applyHeading(level: number) {
    if (!editorEditable) {
      status = tr('editorReadOnly');
      return;
    }
    status = setEditorBlockType(view, 'heading', { level }, lastEditorSelection)
      ? tr('headingApplied', { level })
      : tr('headingUnchanged', { level });
  }

  function applyTextStyle(attrs: SupportedTextStyleAttrs, label: string) {
    if (!editorEditable) {
      status = tr('editorReadOnly');
      return;
    }
    status = setEditorTextStyle(view, attrs, lastEditorSelection)
      ? tr('styleApplied', { style: label })
      : tr('styleUnchanged');
  }

  function applyParagraphFormat(attrs: SupportedParagraphAttrs, label: string) {
    if (!editorEditable) {
      status = tr('editorReadOnly');
      return;
    }
    status = setEditorParagraphFormat(view, attrs, lastEditorSelection)
      ? tr('paragraphFormatApplied', { label })
      : tr('paragraphUnchanged');
  }

  function clearFormatting() {
    if (!editorEditable) {
      status = tr('editorReadOnly');
      return;
    }
    status = clearEditorDirectFormatting(view, lastEditorSelection)
      ? tr('formattingCleared')
      : tr('paragraphUnchanged');
  }

  function applyList(listName: SupportedListName) {
    if (!editorEditable) {
      status = tr('editorReadOnly');
      return;
    }
    status = toggleEditorList(view, listName, lastEditorSelection)
      ? listName === 'ordered_list'
        ? tr('numberedListApplied')
        : tr('bulletListApplied')
      : tr('paragraphUnchanged');
  }

  function adjustListLevel(delta: number) {
    if (!editorEditable) {
      status = tr('editorReadOnly');
      return;
    }
    status = adjustSelectedListLevel(view, delta, lastEditorSelection)
      ? tr('listLevelChanged')
      : tr('paragraphUnchanged');
  }

  function addPageBreak() {
    status = insertPageBreak(view, lastEditorSelection) ? tr('breakInserted') : tr('breakUnavailable');
  }

  function insertTable() {
    if (!editorEditable) {
      status = tr('editorReadOnly');
      return;
    }
    status = insertEditorTable(view, tableRows, tableColumns, lastEditorSelection)
      ? tr('tableInserted')
      : tr('paragraphUnchanged');
  }

  const manageContents = guardDocumentMutation(async (refresh: boolean) => {
    if (!documentState || !editorEditable) return;
    focusEditorAfterAction = true;
    await waitForEditorSync();
    const blocks = documentState.sections[0].blocks;
    const index = tableOfContentsBlockIndex(documentState);
    const location = { section_index: 0, block_index: index };
    let command: DocumentCommand;
    let message: UiStringKey = 'contentsEdited';
    if (index < 0) {
      const blockIndex = editorTopLevelInsertionIndex(view, lastEditorSelection);
      if (blockIndex === undefined) {
        status = tr('reviewBoundaryLimit');
        return;
      }
      command = {
        type: 'insert_or_update_table_of_contents',
        section_index: 0, block_index: blockIndex
      };
      if (!contentsHeadings(blocks).length) message = 'contentsEmpty';
    } else {
      const block = blocks[index];
      if (!isTableOfContentsBlock(block)) return;
      const decision = await contentsDialog.request(block, contentsHeadings(blocks), refresh);
      if (!decision) return;
      if (decision.kind === 'remove') {
        command = { type: 'remove_table_of_contents', ...location };
        message = 'contentsRemoved';
      } else {
        command = { type: 'update_table_of_contents', ...location, title: decision.title, entries: decision.entries };
      }
    }
    const document = await invoke<DocumentState>('apply_document_command', { command });
    await loadDocumentIntoEditor(document, tr(message));
    await refreshFileState();
  });

  function insertOrUpdateTableOfContents() {
    return manageContents(false);
  }

  const pastePlainText = guardDocumentMutation(async () => {
    if (!view || !editorEditable) return;
    focusEditorAfterAction = true;
    await waitForEditorSync();
    await pasteDialog.request(trackChangesRecording, (text) => {
      if (!view || !editorEditable) return false;
      const before = view.state.doc;
      view.pasteText(text);
      return view.state.doc !== before;
    });
    await waitForEditorSync();
  });

  const showHistory = guardDocumentMutation(async () => {
    if (!documentState || !editorEditable) return;
    focusEditorAfterAction = true;
    await waitForEditorSync();
    const token = await historyDialog.request(await invoke<HistoryEntry[]>('list_document_history'));
    if (!token) return;
    const document = await invoke<DocumentState>('restore_document_history', { token });
    activeTrackedChangeId = null;
    await loadDocumentIntoEditor(document, tr('historyRestored'));
    await refreshFileState();
  });

  function contentsNavigation(host: HTMLElement) {
    function activate(event: MouseEvent | KeyboardEvent) {
      if (event instanceof KeyboardEvent && event.key !== 'Enter') return;
      const anchor = event.target instanceof Element && event.target.closest('.toc-block a');
      if (!anchor) return;
      event.preventDefault();
      const id = anchor.getAttribute('href')?.slice(1);
      const target = linkTargets.find(item => item.id === id);
      if (target) jumpToLinkTarget(target);
      else status = tr('missingTarget');
    }
    host.addEventListener('click', activate, true);
    host.addEventListener('keydown', activate, true);
    return { destroy() {
      host.removeEventListener('click', activate, true);
      host.removeEventListener('keydown', activate, true);
    } };
  }

  function tableOfContentsBlockIndex(document: DocumentState): number {
    return document.sections[0]?.blocks.findIndex((block) => block.type === 'TableOfContents') ?? -1;
  }

  function editTable(action: SupportedTableEditAction) {
    if (!editorEditable) {
      status = tr('editorReadOnly');
      return;
    }
    const changed = editTableStructure(view, action, lastEditorSelection);
    refreshSelectionFormatting();
    status = changed ? tr(action === 'delete_table' ? 'tableDeleted' : 'tableUpdated') : tr('paragraphUnchanged');
  }

  async function openLinkPanel() {
    if (!editorEditable) {
      status = tr('editorReadOnly');
      return;
    }
    captureToolbarSelection(true);
    restoreEditorSelection(view, lastEditorSelection);
    refreshSelectionFormatting();
    linkHrefInput = activeFormatting.linkHref ?? '';
    selectedLinkTargetId = linkHrefInput.startsWith('#') ? linkHrefInput.slice(1) : '';
    activeView = 'editor';
    activeRibbonTab = 'insert';
    findPanelOpen = false;
    linkPanelOpen = true;
    await tick();
    linkInput?.focus();
    linkInput?.select();
  }

  function applyLinkFromPanel() {
    if (!editorEditable) {
      status = tr('editorReadOnly');
      return;
    }
    if (linkHrefInput.trim().startsWith('#') && !linkTargets.some((target) => `#${target.id}` === linkHrefInput.trim())) {
      status = tr('linkInvalid');
      return;
    }
    const changed = setEditorLink(view, linkHrefInput, lastEditorSelection);
    if (changed) {
      linkPanelOpen = false;
      refreshSelectionFormatting();
      status = tr('linkApplied');
    } else {
      status = tr('linkInvalid');
    }
  }

  function applyLinkTarget(targetId: string) {
    selectedLinkTargetId = targetId;
    linkHrefInput = targetId ? `#${targetId}` : '';
  }

  function addBookmarkToSelection() {
    if (!editorEditable) {
      status = tr('editorReadOnly');
      return;
    }
    const bookmarkId = activeFormatting.blockBookmarkId ?? createEditorBookmarkId();
    const changed = setEditorBlockBookmark(view, bookmarkId, lastEditorSelection);
    refreshSelectionFormatting();
    status = changed ? tr('bookmarkAdded') : tr('paragraphUnchanged');
  }

  function removeBookmarkFromSelection() {
    if (!editorEditable) {
      status = tr('editorReadOnly');
      return;
    }
    const changed = removeEditorBlockBookmark(view, lastEditorSelection);
    refreshSelectionFormatting();
    status = changed ? tr('bookmarkRemoved') : tr('paragraphUnchanged');
  }

  function removeLinkFromSelection() {
    if (!editorEditable) {
      status = tr('editorReadOnly');
      return;
    }
    const changed = removeEditorLink(view, lastEditorSelection);
    linkPanelOpen = false;
    refreshSelectionFormatting();
    status = changed ? tr('linkRemoved') : tr('linkUnchanged');
  }

  const insertNote = guardDocumentMutation(async (kind: NoteKind) => {
    if (!editorEditable) {
      status = tr('editorReadOnly');
      return;
    }
    captureToolbarSelection(false);
    const body = await noteDialog.request(kind);
    focusEditorAfterAction = true;
    if (body === undefined) {
      return;
    }
    const id = createEditorNoteId();
    const label = nextNoteLabel(kind);
    if (!applyEditorEditWithCommand(
      { type: 'add_note', id, kind, body },
      () => insertEditorNoteReference(view, id, kind, label, lastEditorSelection)
    )) {
      status = tr('noteInsertionUnavailable');
      return;
    }

    try {
      await waitForEditorSync();
      status = kind === 'footnote' ? tr('footnoteInserted') : tr('endnoteInserted');
      if (!settings.low_resource) {
        notesPanelOpen = true;
      }
    } catch (error) {
      if (removeEditorNoteReferenceFromDocument(view, id)) {
        await waitForEditorSync().catch(() => undefined);
      }
      setStatusFromError(error);
    }
  });

  const editNote = guardDocumentMutation(async (note: NoteSummary) => {
    if (!editorEditable) return;
    await waitForEditorSync();
    const body = await noteDialog.request(note.kind, note.body);
    if (body === undefined || body === note.body) return;
    // The inline anchor and its selection do not change when the note text changes.
    documentState = await invoke<DocumentState>('apply_document_command', {
      command: { type: 'update_note', id: note.id, body }
    });
    status = tr('noteUpdated');
    await refreshFileState();
    await refreshDocumentStats();
  });

  function nextNoteLabel(kind: NoteKind) {
    return nextNoteLabelInDocument(documentState, kind);
  }

  function noteKindLabel(note: NoteSummary) {
    return note.kind === 'footnote' ? tr('insertFootnote') : tr('insertEndnote');
  }

  const addCommentToSelection = guardDocumentMutation(async () => {
    if (!editorEditable) {
      status = tr('editorReadOnly');
      return;
    }
    captureToolbarSelection(false);
    const selectedText = selectedEditorText(view, lastEditorSelection).trim();
    const body = newCommentBody.trim();
    if (selectedText.length === 0) {
      status = tr('commentSelectionRequired');
      return;
    }
    if (body.length === 0) {
      status = tr('commentBodyRequired');
      return;
    }
    if (Array.from(body).length > maxCommentBodyChars) {
      status = tr('commentBodyTooLong', { max: maxCommentBodyChars });
      return;
    }

    const id = createEditorCommentId();
    if (!applyEditorEditWithCommand(
      { type: 'add_comment', id, author: localCommentAuthor, body },
      () => addEditorCommentToSelection(view, id, lastEditorSelection)
    )) {
      status = tr('commentSelectionRequired');
      return;
    }

    try {
      await waitForEditorSync();
      newCommentBody = '';
      activeCommentId = id;
      commentsPanelOpen = true;
      status = tr('commentAdded');
    } catch (error) {
      removeEditorCommentFromDocument(view, id);
      await waitForEditorSync().catch(() => undefined);
      setStatusFromError(error);
    }
  });

  async function openCommentsPanelForShortcut() {
    if (!editorEditable && commentThreads.length === 0) {
      status = tr('editorReadOnly');
      return;
    }
    activeView = 'editor';
    commentsPanelOpen = true;
    captureToolbarSelection(true);
    refreshSelectionFormatting(lastEditorSelection);
    await tick();
    if (editorEditable) {
      commentBodyInput?.focus();
      if (selectedCommentText.length === 0) {
        status = tr('commentSelectionRequired');
      }
    }
  }

  const setCommentResolved = guardDocumentMutation(async (comment: CommentThread, resolved: boolean) => {
    if (!editorEditable) {
      status = tr('editorReadOnly');
      return;
    }
    try {
      await waitForEditorSync();
      const document = await invoke<DocumentState>('apply_document_command', {
        command: {
          type: 'set_comment_resolved',
          id: comment.id,
          resolved
        }
      });
      activeCommentId = comment.id;
      await loadDocumentIntoEditor(document, resolved ? tr('commentResolved') : tr('commentReopened'));
      await refreshFileState();
    } catch (error) {
      setStatusFromError(error);
    }
  });

  const deleteComment = guardDocumentMutation(async (comment: CommentThread) => {
    if (!editorEditable) {
      status = tr('editorReadOnly');
      return;
    }
    try {
      await waitForEditorSync();
      const document = await invoke<DocumentState>('apply_document_command', {
        command: {
          type: 'delete_comment',
          id: comment.id
        }
      });
      activeCommentId = null;
      await loadDocumentIntoEditor(document, tr('commentDeleted'));
      await refreshFileState();
    } catch (error) {
      setStatusFromError(error);
    }
  });

  function jumpToComment(comment: CommentThread) {
    activeView = 'editor';
    commentsPanelOpen = true;
    activeCommentId = comment.id;
    status = selectEditorCommentRange(view, comment.id) ? tr('commentSelected') : tr('noMatches');
  }

  function navigateComment(delta: number) {
    if (filteredCommentThreads.length === 0) {
      status = tr('noComments');
      return;
    }
    const currentIndex = filteredCommentThreads.findIndex((comment) => comment.id === activeCommentId);
    const nextIndex =
      currentIndex === -1 ? (delta < 0 ? filteredCommentThreads.length - 1 : 0) : wrapIndex(currentIndex + delta, filteredCommentThreads.length);
    jumpToComment(filteredCommentThreads[nextIndex]);
  }

  const setTrackChangesRecording = guardDocumentMutation(async (enabled: boolean) => {
    if (!documentState || !editorEditable) {
      status = tr('editorReadOnly');
      return;
    }
    try {
      focusEditorAfterAction = true;
      await waitForEditorSync();
      const document = await invoke<DocumentState>('apply_document_command', {
        command: {
          type: 'set_track_changes_recording',
          enabled
        }
      });
      reviewPanelOpen = true;
      await loadDocumentIntoEditor(document, enabled ? tr('trackChangesRecordingOn') : tr('trackChangesRecordingOff'));
      await refreshFileState();
    } catch (error) {
      setStatusFromError(error);
    }
  });

  async function acceptTrackedChange(change: TrackedChangeSummary) {
    await resolveTrackedChangeCommand({ type: 'accept_tracked_change', id: change.id }, tr('trackedChangeAccepted'));
  }

  async function rejectTrackedChange(change: TrackedChangeSummary) {
    await resolveTrackedChangeCommand({ type: 'reject_tracked_change', id: change.id }, tr('trackedChangeRejected'));
  }

  async function acceptAllTrackedChanges() {
    await resolveTrackedChangeCommand({ type: 'accept_all_tracked_changes' }, tr('allTrackedChangesAccepted'));
  }

  async function rejectAllTrackedChanges() {
    await resolveTrackedChangeCommand({ type: 'reject_all_tracked_changes' }, tr('allTrackedChangesRejected'));
  }

  const resolveTrackedChangeCommand = guardDocumentMutation(async (command: DocumentCommand, nextStatus: string) => {
    if (!documentState || !editorEditable) {
      status = tr('editorReadOnly');
      return;
    }
    try {
      focusEditorAfterAction = true;
      await waitForEditorSync();
      const document = await invoke<DocumentState>('apply_document_command', { command });
      if (
        command.type === 'accept_all_tracked_changes' ||
        command.type === 'reject_all_tracked_changes' ||
        ('id' in command && command.id === activeTrackedChangeId)
      ) {
        activeTrackedChangeId = null;
      }
      await loadDocumentIntoEditor(document, nextStatus);
      await refreshFileState();
    } catch (error) {
      setStatusFromError(error);
    }
  });

  function jumpToTrackedChange(change: TrackedChangeSummary) {
    activeView = 'editor';
    reviewPanelOpen = true;
    activeTrackedChangeId = change.id;
    status = selectEditorTrackedChangeRange(view, change.id) ? tr('trackedChangeSelected') : tr('noMatches');
  }

  function navigateTrackedChange(delta: number) {
    if (filteredTrackedChanges.length === 0) {
      status = tr('noTrackedChanges');
      return;
    }
    const currentIndex = filteredTrackedChanges.findIndex((change) => change.id === activeTrackedChangeId);
    const nextIndex =
      currentIndex === -1 ? (delta < 0 ? filteredTrackedChanges.length - 1 : 0) : wrapIndex(currentIndex + delta, filteredTrackedChanges.length);
    jumpToTrackedChange(filteredTrackedChanges[nextIndex]);
  }

  function wrapIndex(index: number, length: number) {
    return ((index % length) + length) % length;
  }

  function trackedChangeTimestamp(change: TrackedChangeSummary) {
    const parsed = Date.parse(change.created_at);
    if (!Number.isFinite(parsed)) {
      return '';
    }
    return new Intl.DateTimeFormat(settings.ui_locale, {
      month: 'short',
      day: 'numeric',
      hour: '2-digit',
      minute: '2-digit'
    }).format(parsed);
  }

  function recoveryModifiedLabel(recovery: RecoveryDocumentSummary) {
    const timestamp = recovery.modified_unix_seconds * 1000;
    if (!Number.isFinite(timestamp) || timestamp <= 0) {
      return '';
    }
    return new Intl.DateTimeFormat(settings.ui_locale, {
      month: 'short',
      day: 'numeric',
      hour: '2-digit',
      minute: '2-digit'
    }).format(timestamp);
  }

  function byteCountLabel(byteLen: number) {
    const normalized = Math.max(0, Math.trunc(byteLen));
    if (normalized < 1024) {
      return `${normalized} B`;
    }
    const kib = normalized / 1024;
    if (kib < 1024) {
      return `${kib.toFixed(kib >= 10 ? 0 : 1)} KiB`;
    }
    const mib = kib / 1024;
    return `${mib.toFixed(mib >= 10 ? 0 : 1)} MiB`;
  }

  function trackedChangePreview(change: TrackedChangeSummary) {
    const text = Array.from(change.text.replace(/\r?\n/g, ' ¶ ').replace(/\s+/g, ' ').trim());
    return text.length > 80 ? text.slice(0, 79).join('') + '…' : text.join('') || tr('emptyChangeText');
  }

  function jumpToHeading(entry: DocumentOutlineEntry) {
    activeView = 'editor';
    status = selectEditorTopLevelBlock(view, entry.editorBlockIndex)
      ? tr('headingJumped', { heading: entry.text })
      : tr('noMatches');
  }

  function jumpToLinkTarget(target: DocumentLinkTarget) {
    activeView = 'editor';
    status = selectEditorTopLevelBlock(view, target.editorBlockIndex)
      ? tr('linkTargetJumped', { target: target.label })
      : tr('noMatches');
  }

  function setSpacingField(field: 'spacingBefore' | 'spacingAfter' | 'firstLineIndent', value: number) {
    if (!Number.isFinite(value)) {
      return;
    }
    const normalized = Math.trunc(value);
    if (field === 'spacingBefore') {
      spacingBefore = normalized;
      applyParagraphFormat({ spacingBefore: normalized }, tr('spacingBefore'));
    } else if (field === 'spacingAfter') {
      spacingAfter = normalized;
      applyParagraphFormat({ spacingAfter: normalized }, tr('spacingAfter'));
    } else {
      firstLineIndent = normalized;
      applyParagraphFormat({ firstLineIndent: normalized }, tr('firstLineIndent'));
    }
  }

  const undoDocument = guardDocumentMutation(async () => {
    if (!editorEditable) {
      status = tr('editorReadOnly');
      return;
    }
    try {
      focusEditorAfterAction = true;
      await waitForEditorSync();
      const document = await invoke<DocumentState>('undo');
      await loadDocumentIntoEditor(document, tr('undoApplied'));
      await refreshFileState();
    } catch (error) {
      setStatusFromError(error);
    }
  });

  const redoDocument = guardDocumentMutation(async () => {
    if (!editorEditable) {
      status = tr('editorReadOnly');
      return;
    }
    try {
      focusEditorAfterAction = true;
      await waitForEditorSync();
      const document = await invoke<DocumentState>('redo');
      await loadDocumentIntoEditor(document, tr('redoApplied'));
      await refreshFileState();
    } catch (error) {
      setStatusFromError(error);
    }
  });

  function refreshFindState() {
    findRanges = findEditorTextMatches(view, findQuery, findCaseSensitive);
    if (findRanges.length === 0) {
      activeFindIndex = -1;
    } else if (activeFindIndex < 0 || activeFindIndex >= findRanges.length) {
      activeFindIndex = 0;
    }
  }

  function selectFindMatch(index: number) {
    refreshFindState();
    if (findRanges.length === 0) {
      status = tr('noMatches');
      return;
    }
    activeFindIndex = (index + findRanges.length) % findRanges.length;
    const range = findRanges[activeFindIndex];
    selectEditorTextRange(view, range.from, range.to);
    status = tr('matchCount', { current: activeFindIndex + 1, total: findRanges.length });
  }

  function findNext() {
    selectFindMatch(activeFindIndex + 1);
  }

  function findPrevious() {
    selectFindMatch(activeFindIndex - 1);
  }

  async function openFindPanel(focusTarget: 'find' | 'replace' = 'find') {
    activeView = 'editor';
    navigationPanelOpen = false;
    linkPanelOpen = false;
    findPanelOpen = true;
    await tick();
    const input = focusTarget === 'replace' ? replaceInput : findInput;
    input?.focus();
    input?.select();
  }

  async function openNavigationPanel(focusFind = false) {
    activeView = 'editor';
    navigationPanelOpen = true;
    findPanelOpen = false;
    refreshFindState();
    if (focusFind) {
      await tick();
      findInput?.focus();
      findInput?.select();
    }
  }

  function toggleFindPanel() {
    if (findPanelOpen) {
      findPanelOpen = false;
      view?.focus();
    } else {
      openFindPanel('find');
    }
  }

  function toggleNavigationPanel() {
    if (navigationPanelOpen) {
      navigationPanelOpen = false;
      view?.focus();
    } else {
      void openNavigationPanel(false);
    }
  }

  function handleFindInputKeydown(event: KeyboardEvent) {
    if (event.key !== 'Enter' || isCompositionKeydown(event)) {
      return;
    }
    event.preventDefault();
    if (event.shiftKey) {
      findPrevious();
    } else {
      findNext();
    }
  }

  function closeFileMenu() {
    activeMenu = null;
    exportMenuOpen = false;
  }

  function toggleMainMenu(menuId: MainMenuId) {
    activeMenu = activeMenu === menuId ? null : menuId;
    if (activeMenu !== 'file') {
      exportMenuOpen = false;
    }
  }

  function toggleDocumentInspector() {
    inspectorPanelOpen = !inspectorPanelOpen;
    if (inspectorPanelOpen) {
      statsPanelOpen = false;
    }
  }

  function openDocumentInspector() {
    inspectorPanelOpen = true;
    statsPanelOpen = false;
  }

  function toggleStatsPanel() {
    statsPanelOpen = !statsPanelOpen;
    if (statsPanelOpen) {
      inspectorPanelOpen = false;
    }
  }

  function runFileMenuAction(action: () => void | Promise<void>) {
    closeFileMenu();
    Promise.resolve(action()).catch(setStatusFromError);
  }

  function closeSidebar() {
    commentsPanelOpen = notesPanelOpen = reviewPanelOpen = navigationPanelOpen = false;
    objectsPanelOpen = layoutPanelOpen = spellingPanelOpen = warningsOpen = false;
    view?.focus();
  }

  function selectView(viewId: ViewId) {
    findPanelOpen = false;
    linkPanelOpen = false;
    statsPanelOpen = false;
    inspectorPanelOpen = false;
    activeView = viewId;
    closeFileMenu();
  }

  function inspectorSavedStatusLabel(status: DocumentInspectorSavedStatus) {
    switch (status) {
      case 'saved':
        return tr('inspectorSaved');
      case 'saved_with_unsaved_changes':
        return tr('inspectorSavedWithUnsavedChanges');
      case 'unsaved':
        return tr('inspectorUnsaved');
    }
  }

  function inspectorLocationStatusLabel(status: DocumentInspectorLocationStatus) {
    return status === 'backend_only' ? tr('inspectorBackendOnlyLocation') : tr('inspectorNoSavedLocation');
  }

  function inspectorPrivacyWarningLabel(kind: DocumentInspectorPrivacyWarningKind) {
    switch (kind) {
      case 'comments':
        return tr('inspectorPrivacyComments');
      case 'tracked_changes':
        return tr('inspectorPrivacyTrackedChanges');
      case 'metadata':
        return tr('inspectorPrivacyMetadata');
      case 'recovery':
        return tr('inspectorPrivacyRecovery');
      case 'unsaved':
        return tr('inspectorPrivacyUnsaved');
    }
  }

  function setEditorViewMode(mode: EditorViewMode) {
    editorViewMode = mode;
  }

  function toggleObjectsPanel() {
    objectsPanelOpen = !objectsPanelOpen;
    if (objectsPanelOpen) {
      activeView = 'editor';
    }
  }

  function toggleLayoutPanel() {
    layoutPanelOpen = !layoutPanelOpen;
    if (layoutPanelOpen) {
      activeView = 'editor';
    }
  }

  function setZoomChoice(value: string) {
    if (value === 'fit-width') {
      zoomChoice = 'fit-width';
    } else if (value === '100') {
      customZoomPercent = 100;
      zoomChoice = '100';
    } else {
      zoomChoice = 'custom';
    }
  }

  function setCustomZoom(value: number) {
    if (!Number.isFinite(value)) {
      return;
    }
    customZoomPercent = clampEditorZoom(value);
    zoomChoice = 'custom';
  }

  function handleWindowClick(event: MouseEvent) {
    const target = event.target;
    if (!(target instanceof Node)) {
      return;
    }
    if (activeMenu && !mainMenuRoot?.contains(target)) {
      closeFileMenu();
    }
    if (linkPanelOpen && !linkToolsRoot?.contains(target) && !mainMenuRoot?.contains(target)) {
      linkPanelOpen = false;
    }
    if (spellPopover && target instanceof Element && !target.closest('.spell-popover')) {
      spellPopover = null;
    }
  }

  function replaceCurrentMatch() {
    if (!editorEditable) {
      status = tr('editorReadOnly');
      return;
    }
    refreshFindState();
    if (findRanges.length === 0 || activeFindIndex < 0) {
      status = tr('noMatches');
      return;
    }
    const range = findRanges[activeFindIndex];
    if (replaceEditorTextRange(view, range.from, range.to, replaceText)) {
      refreshFindState();
      status = tr('matchReplaced');
    }
  }

  function replaceAllMatches() {
    if (!editorEditable) {
      status = tr('editorReadOnly');
      return;
    }
    refreshFindState();
    const ranges = [...findRanges];
    if (replaceAllEditorText(view, ranges, replaceText)) {
      refreshFindState();
      status = tr('matchesReplaced', { count: ranges.length });
    } else {
      status = tr('noMatches');
    }
  }

  const applyPageSetup = guardDocumentMutation(async () => {
    if (!editorEditable) {
      status = tr('editorReadOnly');
      return;
    }
    try {
      await waitForEditorSync();
      const document = await invoke<DocumentState>('apply_document_command', {
        command: {
          type: 'update_page_setup',
          section_index: 0,
          page: pageSetup
        }
      });
      await loadDocumentIntoEditor(document, tr('pageSetupUpdated'));
      await refreshFileState();
    } catch (error) {
      setStatusFromError(error);
    }
  });

  const applyPageRegions = guardDocumentMutation(async () => {
    if (!editorEditable) {
      status = tr('editorReadOnly');
      return;
    }
    if (pageRegionsReadOnly()) {
      status = tr('pageRegionsReadOnly');
      return;
    }

    try {
      await waitForEditorSync();
      const commands = buildPageRegionUpdateCommands(pageRegionDraft, 0, documentState?.sections[0]?.page_regions);
      const document = await invoke<DocumentState>('apply_document_commands', { commands });
      await loadDocumentIntoEditor(document, tr('pageRegionsUpdated'));
      await refreshFileState();
    } catch (error) {
      setStatusFromError(error);
    }
  });

  function insertPageFieldToken(region: PageRegionKind, field: PageField) {
    pageRegionDraft.text[region] += pageFieldTokens[field];
  }

  function pageRegionsReadOnly() {
    return pageRegionsHaveReadOnlyContent(documentState?.sections[0]?.page_regions);
  }

  function updatePageSetupField(field: keyof PageSetup, value: number) {
    if (!Number.isFinite(value)) {
      return;
    }
    pageSetup = { ...pageSetup, [field]: Math.trunc(value) };
  }

  function updatePageFormat(formatId: string) {
    const format = pageFormats.find((candidate) => candidate.id === formatId);
    if (!format) {
      return;
    }
    pageSetup = {
      ...pageSetup,
      width_mm: format.width_mm,
      height_mm: format.height_mm
    };
  }

  function updatePageMarginsPreset(presetId: string) {
    const preset = marginPresets.find((candidate) => candidate.id === presetId);
    if (!preset) {
      return;
    }
    pageSetup = {
      ...pageSetup,
      ...preset.margins
    };
  }

  function currentPageFormatId() {
    return (
      pageFormats.find(
        (format) => format.width_mm === pageSetup.width_mm && format.height_mm === pageSetup.height_mm
      )?.id ?? 'custom'
    );
  }

  function currentMarginPresetId() {
    return (
      marginPresets.find((preset) =>
        preset.margins.margin_top_mm === pageSetup.margin_top_mm &&
        preset.margins.margin_right_mm === pageSetup.margin_right_mm &&
        preset.margins.margin_bottom_mm === pageSetup.margin_bottom_mm &&
        preset.margins.margin_left_mm === pageSetup.margin_left_mm
      )?.id ?? 'custom'
    );
  }

  function currentPageFormatBadgeLabel() {
    const format = pageFormats.find((candidate) => candidate.id === currentPageFormatId());
    return format ? pageFormatName(format) : tr('custom');
  }

  function currentMarginPresetLabel() {
    const preset = marginPresets.find((candidate) => candidate.id === currentMarginPresetId());
    return preset ? tr(preset.labelKey) : tr('custom');
  }

  function pageMarginSummaryLabel() {
    return `${pageSetup.margin_top_mm}/${pageSetup.margin_right_mm}/${pageSetup.margin_bottom_mm}/${pageSetup.margin_left_mm} mm`;
  }

  function pageFormatName(format: PageFormat) {
    return format.label.replace(/\s*\(.+\)$/, '');
  }

  function pageFormatDimensions(format: PageFormat) {
    return `${format.width_mm} x ${format.height_mm} mm`;
  }

  function pageFormatPreviewStyle(format: PageFormat) {
    return `--page-preview-ratio: ${format.width_mm} / ${format.height_mm};`;
  }

  function startPagePreviewStyle() {
    const width = Math.max(1, pageSetup.width_mm);
    const height = Math.max(1, pageSetup.height_mm);
    return [
      `--page-preview-ratio: ${width} / ${height}`,
      `--preview-margin-top: ${pageMarginPreviewPercent(pageSetup.margin_top_mm, height)}%`,
      `--preview-margin-right: ${pageMarginPreviewPercent(pageSetup.margin_right_mm, width)}%`,
      `--preview-margin-bottom: ${pageMarginPreviewPercent(pageSetup.margin_bottom_mm, height)}%`,
      `--preview-margin-left: ${pageMarginPreviewPercent(pageSetup.margin_left_mm, width)}%`
    ].join('; ');
  }

  function pageMarginPreviewPercent(marginMm: number, dimensionMm: number) {
    const ratio = Math.round((Math.max(0, marginMm) / Math.max(1, dimensionMm)) * 1000) / 10;
    return Math.max(4, Math.min(42, ratio));
  }

  function countDocumentTables(document: DocumentState | undefined) {
    return document?.sections.reduce((total, section) => total + countTableBlocks(section.blocks), 0) ?? 0;
  }

  function countTableBlocks(blocks: Block[]): number {
    return blocks.reduce((total, block) => {
      if (block.type === 'Table' && isTableBlockValue(block.value)) {
        return (
          total +
          1 +
          block.value.rows.reduce(
            (rowTotal, row) => rowTotal + row.cells.reduce((cellTotal, cell) => cellTotal + countTableBlocks(cell.blocks), 0),
            0
          )
        );
      }
      return total;
    }, 0);
  }

  function isTableBlockValue(value: unknown): value is { rows: Array<{ cells: Array<{ blocks: Block[] }> }> } {
    return (
      typeof value === 'object' &&
      value !== null &&
      'rows' in value &&
      Array.isArray(value.rows)
    );
  }

  function sortedCommentThreads(document: DocumentState | undefined): CommentThread[] {
    return Object.values(document?.comments ?? {}).sort((left, right) => {
      if (left.resolved !== right.resolved) {
        return left.resolved ? 1 : -1;
      }
      return left.created_at.localeCompare(right.created_at);
    });
  }

  function commentTimestamp(comment: CommentThread) {
    const parsed = Date.parse(comment.created_at);
    if (!Number.isFinite(parsed)) {
      return '';
    }
    return new Intl.DateTimeFormat(settings.ui_locale, {
      month: 'short',
      day: 'numeric',
      hour: '2-digit',
      minute: '2-digit'
    }).format(parsed);
  }

  function defaultDocumentFileName() {
    return `${defaultDocumentBaseName()}.odt`;
  }

  function defaultExportFileName(format: ExportFormat) {
    return `${defaultDocumentBaseName()}.${format}`;
  }

  function defaultDocumentBaseName() {
    const cleaned = title
      .replace(/[\\/:*?"<>|]+/g, ' ')
      .replace(/\s+/g, ' ')
      .trim();
    const baseName = cleaned.length > 0 ? cleaned : 'Untitled Document';
    return baseName.replace(/\.(odt|docx|txt|html|pdf)$/i, '') || 'Untitled Document';
  }

  async function chooseExportPath(format: ExportFormat) {
    const selected = await saveDialog({
      defaultPath: defaultExportFileName(format),
      filters: exportFileFilters[format]
    });
    return selected || null;
  }

  function handleMenuKey(event: KeyboardEvent) {
    const target = event.target;
    if (!(target instanceof HTMLButtonElement) || !mainMenuRoot?.contains(target) ||
        event.altKey || event.ctrlKey || event.metaKey || event.shiftKey) return false;
    const menu = target.closest('.file-menu');
    const trigger = menu?.querySelector<HTMLButtonElement>('.menu-button');
    if (!menu || !trigger) return false;
    const key = event.key;
    if (key === 'ArrowLeft' || key === 'ArrowRight') {
      const triggers = Array.from(mainMenuRoot.querySelectorAll<HTMLButtonElement>('.menu-button'));
      const index = tabIndexForKey(key, triggers.indexOf(trigger), triggers.length, uiDirection);
      if (index === undefined) return false;
      const next = triggers[index];
      next.focus();
      if (activeMenu) next.click();
    } else if (key === 'ArrowDown' || key === 'ArrowUp' || key === 'Home' || key === 'End') {
      if (trigger.getAttribute('aria-expanded') !== 'true') trigger.click();
      void tick().then(() => {
        const items = Array.from(menu.querySelectorAll<HTMLElement>(
          '.file-menu-popover :is(button,input,select):enabled'
        )).filter(item => item.getClientRects().length);
        if (!items.length) return;
        const index = items.indexOf(target);
        const first = key === 'Home' || (index < 0 && key === 'ArrowDown');
        const last = key === 'End' || (index < 0 && key === 'ArrowUp');
        const move = key === 'ArrowDown' ? 1 : -1;
        const next = first ? 0 : last ? items.length - 1 : wrapIndex(index + move, items.length);
        items[next]?.focus();
      });
    } else {
      return false;
    }
    event.preventDefault();
    return true;
  }

  function handleGlobalKeydown(event: KeyboardEvent) {
    if (isCompositionKeydown(event)) {
      return;
    }
    if (documentActionBusy || document.querySelector('dialog[open]')) {
      if (identifyGlobalShortcut(event)) {
        event.preventDefault();
      }
      return;
    }
    // ProseMirror suppresses native Enter, even for the application page-break shortcut.
    if (handleMenuKey(event)) return;
    if (event.key === 'Escape' && !activeMenu && (findPanelOpen || statsPanelOpen || inspectorPanelOpen)) {
      event.preventDefault();
      findPanelOpen = statsPanelOpen = inspectorPanelOpen = false;
      view?.focus();
      return;
    }
    if (event.key === 'Escape' && linkPanelOpen) {
      event.preventDefault();
      linkPanelOpen = false;
      view?.focus();
      return;
    }

    if (event.key === 'Escape' && activeMenu) {
      event.preventDefault();
      const menuButton = mainMenuRoot?.querySelector<HTMLButtonElement>('.menu-button[aria-expanded="true"]');
      closeFileMenu();
      menuButton?.focus();
      return;
    }

    const command = identifyGlobalShortcut(event);
    if (!command) {
      return;
    }

    if (activeView !== 'editor' && !['newDocument', 'openDocument', 'saveDocument', 'saveDocumentAs',
      'printDocument', 'exportPdf', 'find', 'replace'].includes(command)) return;

    event.preventDefault();
    closeFileMenu();
    switch (command) {
      case 'newDocument':
        newDocument().catch(setStatusFromError);
        break;
      case 'openDocument':
        openDocumentWithDialog().catch(setStatusFromError);
        break;
      case 'saveDocument':
        saveCurrentDocument().catch(setStatusFromError);
        break;
      case 'saveDocumentAs':
        saveDocumentAsWithDialog().catch(setStatusFromError);
        break;
      case 'printDocument':
        printDocument().catch(setStatusFromError);
        break;
      case 'undo':
        void undoDocument();
        break;
      case 'redo':
        void redoDocument();
        break;
      case 'bold':
        applyInlineMark('bold', tr('bold'));
        break;
      case 'italic':
        applyInlineMark('italic', tr('italic'));
        break;
      case 'underline':
        applyInlineMark('underline', tr('underline'));
        break;
      case 'find':
        activeView = 'editor';
        void openFindPanel('find');
        break;
      case 'replace':
        activeView = 'editor';
        void openFindPanel('replace');
        break;
      case 'heading1':
        applyHeading(1);
        break;
      case 'heading2':
        applyHeading(2);
        break;
      case 'heading3':
        applyHeading(3);
        break;
      case 'pageBreak':
        addPageBreak();
        break;
      case 'insertLink':
        void openLinkPanel();
        break;
      case 'insertComment':
        openCommentsPanelForShortcut().catch(setStatusFromError);
        break;
      case 'bulletList':
        applyList('bullet_list');
        break;
      case 'numberedList':
        applyList('ordered_list');
        break;
      case 'increaseIndent':
        adjustListLevel(1);
        break;
      case 'decreaseIndent':
        adjustListLevel(-1);
        break;
      case 'exportPdf':
        exportPdf().catch(setStatusFromError);
        break;
    }
  }

  function handleViewTabKeydown(event: KeyboardEvent, viewId: ViewId) {
    const next = tabIndexForKey(event.key, viewOrder.indexOf(viewId), viewOrder.length, uiDirection);
    if (next === undefined) {
      return;
    }

    event.preventDefault();
    selectView(viewOrder[next]);
    queueMicrotask(() => document.getElementById(`${activeView}-tab`)?.focus());
  }

  function handleRibbonTabKeydown(event: KeyboardEvent, tabId: RibbonTabId) {
    const next = tabIndexForKey(event.key, ribbonOrder.indexOf(tabId), ribbonOrder.length, uiDirection);
    if (next === undefined) {
      return;
    }

    event.preventDefault();
    activeRibbonTab = ribbonOrder[next];
    queueMicrotask(() => document.getElementById(`ribbon-${activeRibbonTab}-tab`)?.focus());
  }

  function defaultPageSetup(): PageSetup {
    return {
      width_mm: 210,
      height_mm: 297,
      margin_top_mm: 25,
      margin_right_mm: 25,
      margin_bottom_mm: 25,
      margin_left_mm: 25
    };
  }

  function setStatusFromError(error: unknown) {
    const message = error instanceof Error ? error.message : String(error);
    status = message === 'image file is too large' ? tr('imageTooLarge') : message;
  }

  function tr(key: UiStringKey, values: Record<string, string | number> = {}) {
    return translate(settings.ui_locale, key, values);
  }

  function shortcut(command: GlobalShortcutCommand) {
    return shortcutLabel(command, shortcutPlatform);
  }

  function shortcutList(command: GlobalShortcutCommand) {
    return shortcutLabels(command, shortcutPlatform).join(', ');
  }

  function shortcutTitle(label: string, command: GlobalShortcutCommand) {
    return `${label} (${shortcutList(command)})`;
  }

  // With WebView drag events enabled, keep files and links from navigating the shell.
  function preventDropNavigation(event: DragEvent) {
    const target = event.target;
    const transfer = event.dataTransfer;
    if (transfer?.files.length || transfer?.types.includes('Files')) {
      event.preventDefault();
      event.stopPropagation();
      if (transfer) transfer.dropEffect = 'none';
    } else if (!(target instanceof Element && target.closest('.ProseMirror[contenteditable="true"], input, textarea'))) {
      event.preventDefault();
    }
  }

  onMount(() => {
    let active = true;
    let unlistenExit: (() => void) | undefined;
    window.addEventListener('keydown', handleGlobalKeydown);
    window.addEventListener('dragover', preventDropNavigation, true);
    window.addEventListener('drop', preventDropNavigation, true);
    window.addEventListener('click', handleWindowClick);
    void listen<'close' | 'quit'>('document-exit-requested', ({ payload }) => {
      if (active && (payload === 'close' || payload === 'quit')) {
        void requestDocumentExit(payload);
      }
    }, { target: 'main' }).then((unlisten) => {
      if (active) {
        unlistenExit = unlisten;
      } else {
        unlisten();
      }
    }).catch(setStatusFromError);
    Promise.all([draftWorkflow.mutate(() => loadNewDocument(false)), loadShellState()])
      .then(async () => {
        await tick();
        if (active && activeView === 'start' && document.activeElement === document.body) {
          document.querySelector<HTMLButtonElement>('.primary-start-action')?.focus({ preventScroll: true });
        }
      })
      .catch(setStatusFromError);

    return () => {
      active = false;
      unlistenExit?.();
      resolveDraftDecision?.('cancel');
      window.removeEventListener('keydown', handleGlobalKeydown);
      window.removeEventListener('dragover', preventDropNavigation, true);
      window.removeEventListener('drop', preventDropNavigation, true);
      window.removeEventListener('click', handleWindowClick);
      view?.destroy();
    };
  });

  function collectDocumentWarnings(document: DocumentState): string[] {
    return [...(document.warnings ?? []).map((warning) => warning.message), ...documentProjectionWarnings(document)];
  }
</script>

<style>
  .document-status,
  .document-notices p {
    margin: 0.125rem 0 0;
    overflow-wrap: anywhere;
    font-size: 0.8rem;
    color: #e0f7ef;
  }

  .document-status:empty {
    margin: 0;
  }

  .draft-dialog {
    width: min(27rem, calc(100vw - 2rem));
    padding: 1.25rem;
    color: #20242c;
    background: #fff;
    border: 1px solid currentColor;
    border-radius: 0.75rem;
  }

  .draft-dialog::backdrop {
    background: rgb(0 0 0 / 45%);
  }

  .draft-dialog h2 {
    margin: 0;
    font-size: 1.2rem;
  }

  .draft-dialog form {
    display: flex;
    flex-wrap: wrap;
    justify-content: flex-end;
    gap: 0.5rem;
  }

  .app-shell[data-large-toolbar="true"] .draft-dialog button {
    min-height: 44px;
  }

  @media (min-width: 961px) {
    .start-primary {
      grid-row: span 3;
    }
  }
</style>

<main
  class:high-contrast={settings.high_contrast}
  class="app-shell"
  data-active-view={activeView}
  data-large-toolbar={settings.large_toolbar ? 'true' : 'false'}
  data-low-resource={settings.low_resource ? 'true' : 'false'}
  data-reduced-motion={settings.reduced_motion ? 'true' : 'false'}
  dir={uiDirection}
  inert={documentActionBusy}
  lang={settings.ui_locale}
>
  <header class="topbar">
    <div class="brand">
      <span class="brand-mark"><ToolbarIcon name="write" /></span>
      <span>900Word</span>
    </div>
    <div class="title-area">
      <div class="title-line">
        <h1 title={title}>{activeView === 'start' && !fileState.dirty && !fileState.has_current_path ? tr('startCenter') : title}</h1>
        {#if fileState.dirty || (fileState.has_current_path && !fileState.overwrite_protected)}
          <span class="save-state" class:changed={fileState.dirty}>
            {fileState.dirty ? tr('changesPending') : tr('saved')}
          </span>
        {/if}
      </div>
      <div class="document-status" role="status">{status}</div>
      <div class="document-notices" aria-live="polite">
        {#if documentState && !editorEditable}
          <p>{tr('editorReadOnly')}</p>
        {/if}
        {#if fileState.overwrite_protected}
          <p>{tr('sourceOverwriteProtected')}</p>
        {/if}
        {#if fileState.recovery_warning}
          <p>{tr('recoveryListUnavailable')}</p>
        {/if}
      </div>
    </div>
    {#if activeView === 'editor'}
      <div class="quick-files" role="group" aria-label={tr('documentActions')}>
        <button type="button" title={shortcutTitle(tr('newFile'), 'newDocument')} aria-label={tr('newFile')} onclick={newDocument}>
          <ToolbarIcon name="new" />
        </button>
        <button type="button" title={shortcutTitle(tr('open'), 'openDocument')} onclick={openDocumentWithDialog}>
          <ToolbarIcon name="open" />{tr('open')}
        </button>
        <button type="button" class="quick-save" title={shortcutTitle(tr(fileState.overwrite_protected ? 'saveAs' : 'save'), 'saveDocument')} onclick={saveCurrentDocument}>
          <ToolbarIcon name="save" />{tr(fileState.overwrite_protected ? 'saveAs' : 'save')}
        </button>
        <button type="button" title={shortcutTitle(tr('exportPdf'), 'exportPdf')} onclick={exportPdf}>
          <ToolbarIcon name="pdf" />{tr('exportPdf')}
        </button>
      </div>
    {/if}
  </header>

  <nav bind:this={mainMenuRoot} class="menu-strip" aria-label={tr('mainMenu')}>
    <div class="menu-bar" role="menubar">
      <div class="file-menu">
        <button
          aria-expanded={activeMenu === 'file'}
          aria-haspopup="menu"
          class="menu-button"
          type="button"
          onclick={() => toggleMainMenu('file')}
        >
          {tr('file')}
        </button>
        {#if activeMenu === 'file'}
          <div use:fitPopup class="file-menu-popover" aria-label={tr('file')}>
          <div class="menu-popover-header" aria-hidden="true">
            <span>{tr('file')}</span>
          </div>

          <button class="menu-command primary-command" type="button" onclick={() => runFileMenuAction(newDocument)}>
            <span class="menu-glyph glyph-new" aria-hidden="true"></span>
            <span class="menu-command-main">
              <span class="menu-command-label">{tr('new')}</span>
            </span>
            <span class="menu-shortcut">{shortcut('newDocument')}</span>
          </button>

          <button class="menu-command" type="button" onclick={() => runFileMenuAction(openDocumentWithDialog)}>
            <span class="menu-glyph glyph-open" aria-hidden="true"></span>
            <span class="menu-command-main">
              <span class="menu-command-label">{tr('open')}</span>
            </span>
            <span class="menu-shortcut">{shortcut('openDocument')}</span>
          </button>

          <div class="menu-separator" role="separator"></div>

          <button
            class="menu-command"
            disabled={!documentState}
            type="button"
            onclick={() => runFileMenuAction(saveCurrentDocument)}
          >
            <span class="menu-glyph glyph-save" aria-hidden="true"></span>
            <span class="menu-command-main">
              <span class="menu-command-label">{tr('save')}</span>
            </span>
            <span class="menu-shortcut">{shortcut('saveDocument')}</span>
          </button>
          <button class="menu-command" type="button" onclick={() => runFileMenuAction(saveDocumentAsWithDialog)}>
            <span class="menu-glyph glyph-save-as" aria-hidden="true"></span>
            <span class="menu-command-main">
              <span class="menu-command-label">{tr('saveAs')}</span>
            </span>
            <span class="menu-shortcut">{shortcut('saveDocumentAs')}</span>
          </button>
          <button class="menu-command" type="button" onclick={() => runFileMenuAction(autosaveDocument)}>
            <span class="menu-glyph glyph-autosave" aria-hidden="true"></span>
            <span class="menu-command-main">
              <span class="menu-command-label">{tr('autosave')}</span>
            </span>
          </button>
          <button class="menu-command" type="button" onclick={() => runFileMenuAction(openDocumentInspector)}>
            <span class="menu-glyph glyph-inspector" aria-hidden="true"></span>
            <span class="menu-command-main">
              <span class="menu-command-label">{tr('documentInspector')}</span>
            </span>
          </button>

          <div class="menu-separator" role="separator"></div>

          <button
            aria-expanded={exportMenuOpen}
            aria-haspopup="true"
            class="menu-command submenu-trigger"
            type="button"
            onclick={() => (exportMenuOpen = !exportMenuOpen)}
          >
            <span class="menu-glyph glyph-export" aria-hidden="true"></span>
            <span class="menu-command-main">
              <span class="menu-command-label">{tr('export')}</span>
            </span>
          </button>
          {#if exportMenuOpen}
            <div class="file-submenu-panel" aria-label={tr('export')}>
              <p class="menu-panel-note">{tr('chooseExportLocation')}</p>
              <fieldset
                class="menu-field pdf-range-field"
                aria-describedby={pdfPageRangeInvalid ? 'file-menu-pdf-page-help file-menu-pdf-page-error' : 'file-menu-pdf-page-help'}
                aria-label={tr('pdfPageRange')}
              >
                <legend>{tr('pdfPageRange')}</legend>
                <p id="file-menu-pdf-page-help" class="pdf-range-hint">{tr('pdfPageRangeHint')}</p>
                <div class="pdf-range-mode-grid">
                  <label class="pdf-range-choice" data-selected={pdfPageRangeMode === 'all' ? 'true' : undefined}>
                    <input
                      checked={pdfPageRangeMode === 'all'}
                      name="pdf-page-range-mode"
                      type="radio"
                      value="all"
                      onchange={() => (pdfPageRangeMode = 'all')}
                    />
                    <span>{tr('pdfAllPages')}</span>
                  </label>
                  <label class="pdf-range-choice" data-selected={pdfPageRangeMode === 'range' ? 'true' : undefined}>
                    <input
                      checked={pdfPageRangeMode === 'range'}
                      name="pdf-page-range-mode"
                      type="radio"
                      value="range"
                      onchange={() => (pdfPageRangeMode = 'range')}
                    />
                    <span>{tr('pdfPageRangeModeRange')}</span>
                  </label>
                </div>
                <div class="pdf-range-input-grid">
                  <label class="pdf-range-number" for="file-menu-pdf-page-start">
                    <span>{tr('pdfPageRangeFrom')}</span>
                    <input
                      id="file-menu-pdf-page-start"
                      aria-describedby={pdfPageRangeInvalid ? 'file-menu-pdf-page-help file-menu-pdf-page-error' : 'file-menu-pdf-page-help'}
                      aria-invalid={pdfPageRangeInvalid ? 'true' : undefined}
                      aria-label={tr('pdfPageRangeFrom')}
                      bind:value={pdfPageStartInput}
                      disabled={pdfPageRangeMode !== 'range'}
                      inputmode="numeric"
                      min="1"
                      onchange={(event) => (pdfPageStartInput = event.currentTarget.value)}
                      oninput={(event) => (pdfPageStartInput = event.currentTarget.value)}
                      type="number"
                    />
                  </label>
                  <label class="pdf-range-number" for="file-menu-pdf-page-end">
                    <span>{tr('pdfPageRangeTo')}</span>
                    <input
                      id="file-menu-pdf-page-end"
                      aria-describedby={pdfPageRangeInvalid ? 'file-menu-pdf-page-help file-menu-pdf-page-error' : 'file-menu-pdf-page-help'}
                      aria-invalid={pdfPageRangeInvalid ? 'true' : undefined}
                      aria-label={tr('pdfPageRangeTo')}
                      bind:value={pdfPageEndInput}
                      disabled={pdfPageRangeMode !== 'range'}
                      inputmode="numeric"
                      min="1"
                      onchange={(event) => (pdfPageEndInput = event.currentTarget.value)}
                      oninput={(event) => (pdfPageEndInput = event.currentTarget.value)}
                      type="number"
                    />
                  </label>
                </div>
                {#if pdfPageRangeInvalid}
                  <p id="file-menu-pdf-page-error" class="pdf-range-error" role="alert">{tr('exportPdfInvalidRange')}</p>
                {/if}
              </fieldset>
              <div class="export-format-grid">
                <button class="format-option" type="button" onclick={() => runFileMenuAction(exportText)}>
                  <span class="format-option-title">{tr('txt')}</span>
                  <span class="format-option-detail">{tr('exportTxtDescription')}</span>
                </button>
                <button class="format-option" type="button" onclick={() => runFileMenuAction(exportHtml)}>
                  <span class="format-option-title">{tr('html')}</span>
                  <span class="format-option-detail">{tr('exportHtmlDescription')}</span>
                </button>
                <button
                  class="format-option"
                  disabled={pdfPageRangeInvalid}
                  title={shortcutTitle(tr('exportPdf'), 'exportPdf')}
                  type="button"
                  onclick={() => runFileMenuAction(exportPdf)}
                >
                  <span class="format-option-title">{tr('pdf')}</span>
                  <span class="format-option-detail">{tr('exportPdfDescription')}</span>
                  <span class="format-shortcut">{shortcut('exportPdf')}</span>
                </button>
                <button class="format-option" type="button" onclick={() => runFileMenuAction(exportDocx)}>
                  <span class="format-option-title">{tr('docx')}</span>
                  <span class="format-option-detail">{tr('exportDocxDescription')}</span>
                </button>
              </div>
            </div>
          {/if}

          <button class="menu-command" type="button" onclick={() => runFileMenuAction(printDocument)}>
            <span class="menu-glyph glyph-print" aria-hidden="true"></span>
            <span class="menu-command-main">
              <span class="menu-command-label">{tr('print')}</span>
              <span class="menu-command-detail">{tr('printDescription')}</span>
            </span>
            <span class="menu-shortcut">{shortcut('printDocument')}</span>
          </button>
          </div>
        {/if}
      </div>

      {#if activeView === 'editor'}
      <div class="file-menu">
        <button
          aria-expanded={activeMenu === 'edit'}
          aria-haspopup="menu"
          class="menu-button"
          type="button"
          onclick={() => toggleMainMenu('edit')}
        >
          {tr('edit')}
        </button>
        {#if activeMenu === 'edit'}
          <div use:fitPopup class="file-menu-popover menu-popover-narrow" aria-label={tr('edit')}>
            <div class="menu-popover-header" aria-hidden="true">
              <span>{tr('edit')}</span>
            </div>
            <button class="menu-command" disabled={!editorEditable} type="button" onclick={() => runFileMenuAction(undoDocument)}>
              <span class="menu-glyph glyph-undo" aria-hidden="true"></span>
              <span class="menu-command-main"><span class="menu-command-label">{tr('undo')}</span></span>
              <span class="menu-shortcut">{shortcut('undo')}</span>
            </button>
            <button class="menu-command" disabled={!editorEditable} type="button" onclick={() => runFileMenuAction(redoDocument)}>
              <span class="menu-glyph glyph-redo" aria-hidden="true"></span>
              <span class="menu-command-main"><span class="menu-command-label">{tr('redo')}</span></span>
              <span class="menu-shortcut">{shortcut('redo')}</span>
            </button>
            <button class="menu-command" disabled={!editorEditable} type="button" onclick={() => runFileMenuAction(pastePlainText)}>
              <span class="menu-glyph"><ToolbarIcon name="paste" /></span>
              <span class="menu-command-main"><span class="menu-command-label">{tr('pastePlainText')}</span></span>
            </button>
            <div class="menu-separator" role="separator"></div>
            <button class="menu-command" type="button" onclick={() => runFileMenuAction(() => openFindPanel('find'))}>
              <span class="menu-glyph glyph-find" aria-hidden="true"></span>
              <span class="menu-command-main"><span class="menu-command-label">{tr('find')}</span></span>
              <span class="menu-shortcut">{shortcut('find')}</span>
            </button>
            <button class="menu-command" type="button" onclick={() => runFileMenuAction(() => openFindPanel('replace'))}>
              <span class="menu-glyph glyph-replace" aria-hidden="true"></span>
              <span class="menu-command-main"><span class="menu-command-label">{tr('findAndReplace')}</span></span>
              <span class="menu-shortcut">{shortcut('replace')}</span>
            </button>
            <div class="menu-separator" role="separator"></div>
            <button
              disabled={!editorEditable || activeFormatting.blockType !== 'paragraph'}
              type="button"
              onclick={() => runFileMenuAction(() => runToolbarCommand(updateStyleFromSelection))}
            >
              {tr('updateStyleFromSelection')}
            </button>
            <button
              class="menu-command"
              disabled={!editorEditable}
              type="button"
              onclick={() => runFileMenuAction(() => runToolbarCommand(clearFormatting))}
            >
              <span class="menu-glyph glyph-clear" aria-hidden="true"></span>
              <span class="menu-command-main"><span class="menu-command-label">{tr('clearFormatting')}</span></span>
            </button>
          </div>
        {/if}
      </div>

      <div class="file-menu">
        <button
          aria-expanded={activeMenu === 'insert'}
          aria-haspopup="menu"
          class="menu-button"
          type="button"
          onclick={() => toggleMainMenu('insert')}
        >
          {tr('insert')}
        </button>
        {#if activeMenu === 'insert'}
          <div use:fitPopup class="file-menu-popover menu-popover-narrow" aria-label={tr('insert')}>
            <div class="menu-popover-header" aria-hidden="true">
              <span>{tr('insert')}</span>
            </div>
            <button
              class="menu-command"
              disabled={!editorEditable}
              type="button"
              onclick={() => runFileMenuAction(insertImageWithDialog)}
            >
              <span class="menu-glyph glyph-image" aria-hidden="true"></span>
              <span class="menu-command-main"><span class="menu-command-label">{tr('insertImage')}</span></span>
            </button>
            <button
              class="menu-command"
              disabled={!editorEditable}
              type="button"
              onclick={() => runFileMenuAction(() => runToolbarCommand(insertTable))}
            >
              <span class="menu-glyph glyph-table" aria-hidden="true"></span>
              <span class="menu-command-main"><span class="menu-command-label">{tr('insertTable')}</span></span>
            </button>
            <button
              class="menu-command"
              type="button"
              disabled={!editorEditable || !canInsertPageBreak(view, lastEditorSelection)}
              onclick={() => runFileMenuAction(() => runToolbarCommand(addPageBreak))}
            >
              <ToolbarIcon name="page" />
              <span class="menu-command-main"><span class="menu-command-label">{tr('pageBreak')}</span></span>
              <span class="menu-shortcut">{shortcut('pageBreak')}</span>
            </button>
            <button class="menu-command" type="button"
              onclick={() => runFileMenuAction(toggleObjectsPanel)}
            >
              <span class="menu-glyph glyph-table" aria-hidden="true"></span>
              <span class="menu-command-main"><span class="menu-command-label">{tr('objectsWorkspace')}</span></span>
              <span class="menu-shortcut">{tableCount + expandedStats.imageCount}</span>
            </button>
            <button
              class="menu-command"
              disabled={!editorEditable}
              title={tr('tableOfContents')}
              type="button"
              onclick={() => runFileMenuAction(insertOrUpdateTableOfContents)}
            >
              <span class="menu-glyph glyph-toc" aria-hidden="true"></span>
              <span class="menu-command-main"><span class="menu-command-label">{tr(hasContents ? 'editContents' : 'tableOfContents')}</span></span>
            </button>
            {#if hasContents}
              <button class="menu-command" disabled={!editorEditable} type="button" onclick={() => runFileMenuAction(() => manageContents(true))}>
                <span class="menu-glyph glyph-toc" aria-hidden="true"></span>
                <span class="menu-command-main"><span class="menu-command-label">{tr('refreshContents')}</span></span>
              </button>
            {/if}
            <div class="menu-separator" role="separator"></div>
            <button
              class="menu-command"
              disabled={!editorEditable}
              type="button"
              onclick={() => runFileMenuAction(() => openLinkPanel())}
            >
              <span class="menu-glyph glyph-link" aria-hidden="true"></span>
              <span class="menu-command-main"><span class="menu-command-label">{tr('link')}</span></span>
              <span class="menu-shortcut">{shortcut('insertLink')}</span>
            </button>
            <button
              class="menu-command"
              disabled={!editorEditable || !activeFormatting.blockType}
              type="button"
              onclick={() => runFileMenuAction(() => runToolbarCommand(addBookmarkToSelection))}
            >
              <span class="menu-glyph glyph-bookmark" aria-hidden="true"></span>
              <span class="menu-command-main"><span class="menu-command-label">{tr('bookmark')}</span></span>
            </button>
            <button
              class="menu-command"
              disabled={!editorEditable}
              type="button"
              onclick={() => runFileMenuAction(() => runToolbarCommand(() => void insertNote('footnote')))}
            >
              <span class="menu-glyph glyph-footnote" aria-hidden="true"></span>
              <span class="menu-command-main"><span class="menu-command-label">{tr('insertFootnote')}</span></span>
            </button>
            <button
              class="menu-command"
              disabled={!editorEditable}
              type="button"
              onclick={() => runFileMenuAction(() => runToolbarCommand(() => void insertNote('endnote')))}
            >
              <span class="menu-glyph glyph-endnote" aria-hidden="true"></span>
              <span class="menu-command-main"><span class="menu-command-label">{tr('insertEndnote')}</span></span>
            </button>
            <button
              class="menu-command"
              disabled={!editorEditable && commentThreads.length === 0}
              type="button"
              onclick={() => runFileMenuAction(openCommentsPanelForShortcut)}
            >
              <span class="menu-glyph glyph-comment" aria-hidden="true"></span>
              <span class="menu-command-main"><span class="menu-command-label">{tr('comments')}</span></span>
              <span class="menu-shortcut">{shortcut('insertComment')}</span>
            </button>
          </div>
        {/if}
      </div>

      <div class="file-menu">
        <button
          aria-expanded={activeMenu === 'format'}
          aria-haspopup="menu"
          class="menu-button"
          type="button"
          onclick={() => toggleMainMenu('format')}
        >
          {tr('format')}
        </button>
        {#if activeMenu === 'format'}
          <div use:fitPopup class="file-menu-popover format-menu-popover" aria-label={tr('format')}>
            <div class="menu-popover-header" aria-hidden="true">
              <span>{tr('format')}</span>
            </div>
            <div class="menu-control-grid">
              <button
                aria-label={tr('bold')}
                aria-pressed={activeFormatting.marks.bold}
                class:active-format={activeFormatting.marks.bold}
                class="format-button strong"
                disabled={!editorEditable}
                title={shortcutTitle(tr('bold'), 'bold')}
                type="button"
                onclick={() => runFileMenuAction(() => runToolbarCommand(() => applyInlineMark('bold', tr('bold'))))}
              >
                B
              </button>
              <button
                aria-label={tr('italic')}
                aria-pressed={activeFormatting.marks.italic}
                class:active-format={activeFormatting.marks.italic}
                class="format-button italic"
                disabled={!editorEditable}
                title={shortcutTitle(tr('italic'), 'italic')}
                type="button"
                onclick={() => runFileMenuAction(() => runToolbarCommand(() => applyInlineMark('italic', tr('italic'))))}
              >
                I
              </button>
              <button
                aria-label={tr('underline')}
                aria-pressed={activeFormatting.marks.underline}
                class:active-format={activeFormatting.marks.underline}
                class="format-button underline"
                disabled={!editorEditable}
                title={shortcutTitle(tr('underline'), 'underline')}
                type="button"
                onclick={() => runFileMenuAction(() => runToolbarCommand(() => applyInlineMark('underline', tr('underline'))))}
              >
                U
              </button>
              <button
                aria-label={tr('strikethrough')}
                aria-pressed={activeFormatting.marks.strikethrough}
                class:active-format={activeFormatting.marks.strikethrough}
                class="format-button strike"
                disabled={!editorEditable}
                title={tr('strikethrough')}
                type="button"
                onclick={() => runFileMenuAction(() => runToolbarCommand(() => applyInlineMark('strikethrough', tr('strikethrough'))))}
              >
                S
              </button>
              <button
                aria-label={tr('superscript')}
                aria-pressed={activeFormatting.marks.superscript}
                class:active-format={activeFormatting.marks.superscript}
                class="format-button script"
                disabled={!editorEditable}
                title={tr('superscript')}
                type="button"
                onclick={() => runFileMenuAction(() => runToolbarCommand(() => applyInlineMark('superscript', tr('superscript'))))}
              >
                x<sup>2</sup>
              </button>
              <button
                aria-label={tr('subscript')}
                aria-pressed={activeFormatting.marks.subscript}
                class:active-format={activeFormatting.marks.subscript}
                class="format-button script"
                disabled={!editorEditable}
                title={tr('subscript')}
                type="button"
                onclick={() => runFileMenuAction(() => runToolbarCommand(() => applyInlineMark('subscript', tr('subscript'))))}
              >
                x<sub>2</sub>
              </button>
            </div>
            <div class="menu-control-grid block-menu-grid">
              <button aria-label={tr('normalParagraph')} disabled={!editorEditable} type="button" onclick={() => runFileMenuAction(() => runToolbarCommand(applyParagraph))}>
                {tr('paragraph')}
              </button>
              <button aria-label={tr('headingLevel', { level: 1 })} disabled={!editorEditable} type="button" onclick={() => runFileMenuAction(() => runToolbarCommand(() => applyHeading(1)))}>
                {tr('heading1')}
              </button>
              <button aria-label={tr('headingLevel', { level: 2 })} disabled={!editorEditable} type="button" onclick={() => runFileMenuAction(() => runToolbarCommand(() => applyHeading(2)))}>
                {tr('heading2')}
              </button>
              <button aria-label={tr('headingLevel', { level: 3 })} disabled={!editorEditable} type="button" onclick={() => runFileMenuAction(() => runToolbarCommand(() => applyHeading(3)))}>
                {tr('heading3')}
              </button>
            </div>
            <select
              aria-label={tr('styles')}
              disabled={!editorEditable}
              bind:value={selectedStyleId}
              onchange={(event) => runFileMenuAction(() => runToolbarCommand(() => applyParagraphStyle(event.currentTarget.value)))}
              title={tr('styles')}
            >
              {#each paragraphStyles as style}
                <option value={style.id}>{style.label}</option>
              {/each}
            </select>
            <button
              class="menu-command"
              disabled={!editorEditable}
              type="button"
              onclick={() => runFileMenuAction(() => runToolbarCommand(clearFormatting))}
            >
              <span class="menu-glyph glyph-clear" aria-hidden="true"></span>
              <span class="menu-command-main"><span class="menu-command-label">{tr('clearFormatting')}</span></span>
            </button>
          </div>
        {/if}
      </div>

      <div class="file-menu">
        <button
          aria-expanded={activeMenu === 'table'}
          aria-haspopup="menu"
          class="menu-button"
          type="button"
          onclick={() => toggleMainMenu('table')}
        >
          {tr('tables')}
        </button>
        {#if activeMenu === 'table'}
          <div use:fitPopup class="file-menu-popover menu-popover-narrow" aria-label={tr('tables')}>
            <div class="menu-popover-header" aria-hidden="true">
              <span>{tr('tables')}</span>
            </div>
            <button class="menu-command" disabled={!editorEditable} type="button" onclick={() => runFileMenuAction(() => runToolbarCommand(insertTable))}>
              <span class="menu-glyph glyph-table" aria-hidden="true"></span>
              <span class="menu-command-main"><span class="menu-command-label">{tr('insertTable')}</span></span>
            </button>
            <button class="menu-command" type="button" onclick={() => runFileMenuAction(toggleObjectsPanel)}>
              <span class="menu-glyph glyph-table" aria-hidden="true"></span>
              <span class="menu-command-main"><span class="menu-command-label">{tr('objectsWorkspace')}</span></span>
              <span class="menu-shortcut">{activeFormatting.table ? tr('selectedTable') : tableCount}</span>
            </button>
            <div class="menu-separator" role="separator"></div>
            <button class="menu-command" disabled={!editorEditable || !activeFormatting.table?.canAddRow} type="button" onclick={() => runFileMenuAction(() => runToolbarCommand(() => editTable('add_row_above')))}>
              <span class="menu-glyph glyph-row-up" aria-hidden="true"></span>
              <span class="menu-command-main"><span class="menu-command-label">{tr('addRowAbove')}</span></span>
            </button>
            <button class="menu-command" disabled={!editorEditable || !activeFormatting.table?.canAddRow} type="button" onclick={() => runFileMenuAction(() => runToolbarCommand(() => editTable('add_row_below')))}>
              <span class="menu-glyph glyph-row-down" aria-hidden="true"></span>
              <span class="menu-command-main"><span class="menu-command-label">{tr('addRowBelow')}</span></span>
            </button>
            <button class="menu-command" disabled={!editorEditable || !activeFormatting.table?.canAddColumn} type="button" onclick={() => runFileMenuAction(() => runToolbarCommand(() => editTable('add_column_left')))}>
              <span class="menu-glyph glyph-column-left" aria-hidden="true"></span>
              <span class="menu-command-main"><span class="menu-command-label">{tr('addColumnLeft')}</span></span>
            </button>
            <button class="menu-command" disabled={!editorEditable || !activeFormatting.table?.canAddColumn} type="button" onclick={() => runFileMenuAction(() => runToolbarCommand(() => editTable('add_column_right')))}>
              <span class="menu-glyph glyph-column-right" aria-hidden="true"></span>
              <span class="menu-command-main"><span class="menu-command-label">{tr('addColumnRight')}</span></span>
            </button>
            <div class="menu-separator" role="separator"></div>
            <button class="menu-command" disabled={!editorEditable || !activeFormatting.table?.canDeleteRow} type="button" onclick={() => runFileMenuAction(() => runToolbarCommand(() => editTable('delete_row')))}>
              <span class="menu-glyph glyph-delete-row" aria-hidden="true"></span>
              <span class="menu-command-main"><span class="menu-command-label">{tr('deleteRow')}</span></span>
            </button>
            <button class="menu-command" disabled={!editorEditable || !activeFormatting.table?.canDeleteColumn} type="button" onclick={() => runFileMenuAction(() => runToolbarCommand(() => editTable('delete_column')))}>
              <span class="menu-glyph glyph-delete-column" aria-hidden="true"></span>
              <span class="menu-command-main"><span class="menu-command-label">{tr('deleteColumn')}</span></span>
            </button>
            <button class="menu-command" disabled={!editorEditable || !activeFormatting.table?.canDeleteTable} type="button" onclick={() => runFileMenuAction(() => runToolbarCommand(() => editTable('delete_table')))}>
              <span class="menu-glyph glyph-delete-table" aria-hidden="true"></span>
              <span class="menu-command-main"><span class="menu-command-label">{tr('deleteTable')}</span></span>
            </button>
          </div>
        {/if}
      </div>

      <div class="file-menu">
        <button
          aria-expanded={activeMenu === 'review'}
          aria-haspopup="menu"
          class="menu-button"
          type="button"
          onclick={() => toggleMainMenu('review')}
        >
          {tr('review')}
        </button>
        {#if activeMenu === 'review'}
          <div use:fitPopup class="file-menu-popover menu-popover-narrow" aria-label={tr('review')}>
            <div class="menu-popover-header" aria-hidden="true">
              <span>{tr('review')}</span>
            </div>
            <button
              class="menu-command"
              disabled={!editorEditable}
              type="button"
              onclick={() => runFileMenuAction(() => setTrackChangesRecording(!trackChangesRecording))}
            >
              <span class="menu-glyph glyph-track" aria-hidden="true"></span>
              <span class="menu-command-main"><span class="menu-command-label">{tr('recordChanges')}</span></span>
              <span class="menu-shortcut">{trackChangesRecording ? tr('recording') : tr('off')}</span>
            </button>
            <button class="menu-command" disabled={!editorEditable} type="button" onclick={() => runFileMenuAction(showHistory)}>
              <ToolbarIcon name="history" />
              <span class="menu-command-main"><span class="menu-command-label">{tr('revisionHistory')}</span></span>
            </button>
            <button class="menu-command" disabled={!editorEditable && trackedChangeCount === 0} type="button" onclick={() => runFileMenuAction(() => { reviewPanelOpen = !reviewPanelOpen; })}>
              <span class="menu-glyph glyph-review" aria-hidden="true"></span>
              <span class="menu-command-main"><span class="menu-command-label">{tr('reviewChanges')}</span></span>
              <span class="menu-shortcut">{trackedChangeCount}</span>
            </button>
            <button class="menu-command" disabled={!editorEditable && commentThreads.length === 0} type="button" onclick={() => runFileMenuAction(openCommentsPanelForShortcut)}>
              <span class="menu-glyph glyph-comment" aria-hidden="true"></span>
              <span class="menu-command-main"><span class="menu-command-label">{tr('comments')}</span></span>
              <span class="menu-shortcut">{unresolvedCommentCount}</span>
            </button>
            <button class="menu-command" disabled={noteSummaries.length === 0} type="button" onclick={() => runFileMenuAction(() => { notesPanelOpen = !notesPanelOpen; })}>
              <span class="menu-glyph glyph-notes" aria-hidden="true"></span>
              <span class="menu-command-main"><span class="menu-command-label">{tr('notes')}</span></span>
              <span class="menu-shortcut">{noteSummaries.length}</span>
            </button>
            <div class="menu-separator" role="separator"></div>
            <button class="menu-command" disabled={!editorEditable || trackedChangeCount === 0} type="button" onclick={() => runFileMenuAction(acceptAllTrackedChanges)}>
              <span class="menu-glyph glyph-accept" aria-hidden="true"></span>
              <span class="menu-command-main"><span class="menu-command-label">{tr('acceptAll')}</span></span>
            </button>
            <button class="menu-command" disabled={!editorEditable || trackedChangeCount === 0} type="button" onclick={() => runFileMenuAction(rejectAllTrackedChanges)}>
              <span class="menu-glyph glyph-reject" aria-hidden="true"></span>
              <span class="menu-command-main"><span class="menu-command-label">{tr('rejectAll')}</span></span>
            </button>
            <div class="menu-separator" role="separator"></div>
            <button class="menu-command" type="button" onclick={() => runFileMenuAction(runSpellingPanelCheck)}>
              <span class="menu-glyph glyph-spell" aria-hidden="true"></span>
              <span class="menu-command-main"><span class="menu-command-label">{tr('checkSpelling')}</span></span>
            </button>
          </div>
        {/if}
      </div>

      <div class="file-menu">
        <button
          aria-expanded={activeMenu === 'view'}
          aria-haspopup="menu"
          class="menu-button"
          type="button"
          onclick={() => toggleMainMenu('view')}
        >
          {tr('view')}
        </button>
        {#if activeMenu === 'view'}
          <div use:fitPopup class="file-menu-popover menu-popover-narrow" aria-label={tr('view')}>
            <div class="menu-popover-header" aria-hidden="true">
              <span>{tr('view')}</span>
            </div>
            <button class="menu-command" type="button" onclick={() => runFileMenuAction(() => selectView('start'))}>
              <span class="menu-glyph glyph-start" aria-hidden="true"></span>
              <span class="menu-command-main"><span class="menu-command-label">{tr('startCenter')}</span></span>
            </button>
            <button class="menu-command" type="button" onclick={() => runFileMenuAction(() => selectView('editor'))}>
              <span class="menu-glyph glyph-editor" aria-hidden="true"></span>
              <span class="menu-command-main"><span class="menu-command-label">{tr('editor')}</span></span>
            </button>
            <button class="menu-command" type="button" onclick={() => runFileMenuAction(() => selectView('settings'))}>
              <span class="menu-glyph glyph-settings" aria-hidden="true"></span>
              <span class="menu-command-main"><span class="menu-command-label">{tr('settings')}</span></span>
            </button>
            <button class="menu-command" type="button" onclick={() => runFileMenuAction(() => selectView('about'))}>
              <span class="menu-glyph glyph-help" aria-hidden="true"></span>
              <span class="menu-command-main"><span class="menu-command-label">{tr('about')}</span></span>
            </button>
            <div class="menu-separator" role="separator"></div>
            <button class="menu-command" type="button" onclick={() => runFileMenuAction(() => setEditorViewMode('draft'))}>
              <span class="menu-glyph glyph-draft" aria-hidden="true"></span>
              <span class="menu-command-main"><span class="menu-command-label">{tr('draftView')}</span></span>
            </button>
            <button class="menu-command" type="button" onclick={() => runFileMenuAction(() => setEditorViewMode('page-layout'))}>
              <span class="menu-glyph glyph-page" aria-hidden="true"></span>
              <span class="menu-command-main"><span class="menu-command-label">{tr('pageLayoutView')}</span></span>
            </button>
            <button class="menu-command" type="button" onclick={() => runFileMenuAction(() => { showRulers = !showRulers; })}>
              <span class="menu-glyph glyph-ruler" aria-hidden="true"></span>
              <span class="menu-command-main"><span class="menu-command-label">{tr('showRulers')}</span></span>
              <span class="menu-shortcut">{showRulers ? tr('yes') : tr('no')}</span>
            </button>
            <button class="menu-command" type="button" onclick={() => runFileMenuAction(toggleNavigationPanel)}>
              <span class="menu-glyph glyph-find" aria-hidden="true"></span>
              <span class="menu-command-main"><span class="menu-command-label">{tr('documentNavigation')}</span></span>
              <span class="menu-shortcut">{navigatorHeadings.length + linkTargets.length}</span>
            </button>
            <button class="menu-command" type="button" onclick={() => runFileMenuAction(toggleLayoutPanel)}>
              <span class="menu-glyph glyph-page" aria-hidden="true"></span>
              <span class="menu-command-main"><span class="menu-command-label">{tr('layoutStructure')}</span></span>
              <span class="menu-shortcut">{navigatorHeadings.length}</span>
            </button>
            <div class="menu-separator" role="separator"></div>
            <button class="menu-command" type="button" onclick={() => runFileMenuAction(toggleStatsPanel)}>
              <span class="menu-glyph glyph-stats" aria-hidden="true"></span>
              <span class="menu-command-main"><span class="menu-command-label">{tr('stats')}</span></span>
            </button>
            <button class="menu-command" type="button" onclick={() => runFileMenuAction(toggleDocumentInspector)}>
              <span class="menu-glyph glyph-inspector" aria-hidden="true"></span>
              <span class="menu-command-main"><span class="menu-command-label">{tr('documentInspector')}</span></span>
            </button>
          </div>
        {/if}
      </div>

      <div class="file-menu">
        <button
          aria-expanded={activeMenu === 'tools'}
          aria-haspopup="menu"
          class="menu-button"
          type="button"
          onclick={() => toggleMainMenu('tools')}
        >
          {tr('tools')}
        </button>
        {#if activeMenu === 'tools'}
          <div use:fitPopup class="file-menu-popover menu-popover-narrow" aria-label={tr('tools')}>
            <div class="menu-popover-header" aria-hidden="true">
              <span>{tr('tools')}</span>
            </div>
            <button class="menu-command" type="button" onclick={() => runFileMenuAction(toggleSpellingPanel)}>
              <span class="menu-glyph glyph-spell" aria-hidden="true"></span>
              <span class="menu-command-main"><span class="menu-command-label">{tr('languageTools')}</span></span>
              <span class="menu-shortcut">{spellIssueRanges.length}</span>
            </button>
            <button class="menu-command" type="button" onclick={() => runFileMenuAction(runSpellingPanelCheck)}>
              <span class="menu-glyph glyph-spell" aria-hidden="true"></span>
              <span class="menu-command-main"><span class="menu-command-label">{tr('checkSpelling')}</span></span>
            </button>
            <button class="menu-command" type="button" onclick={() => runFileMenuAction(() => selectView('settings'))}>
              <span class="menu-glyph glyph-dictionary" aria-hidden="true"></span>
              <span class="menu-command-main"><span class="menu-command-label">{tr('dictionaryManager')}</span></span>
            </button>
            <button class="menu-command" type="button" onclick={() => runFileMenuAction(openDocumentInspector)}>
              <span class="menu-glyph glyph-inspector" aria-hidden="true"></span>
              <span class="menu-command-main"><span class="menu-command-label">{tr('documentInspector')}</span></span>
            </button>
          </div>
        {/if}
      </div>

      {/if}
      <div class="file-menu">
        <button
          aria-expanded={activeMenu === 'help'}
          aria-haspopup="menu"
          class="menu-button"
          type="button"
          onclick={() => toggleMainMenu('help')}
        >
          {tr('help')}
        </button>
        {#if activeMenu === 'help'}
          <div use:fitPopup class="file-menu-popover menu-popover-narrow" aria-label={tr('help')}>
            <div class="menu-popover-header" aria-hidden="true">
              <span>{tr('help')}</span>
            </div>
            <button class="menu-command" type="button" onclick={() => runFileMenuAction(() => selectView('about'))}>
              <span class="menu-glyph glyph-help" aria-hidden="true"></span>
              <span class="menu-command-main"><span class="menu-command-label">{tr('about900Word')}</span></span>
            </button>
          </div>
        {/if}
      </div>
    </div>

    <div class="view-tabs" role="tablist" aria-label={tr('workspaceViews')}>
      <button
        aria-controls="start-view"
        aria-selected={activeView === 'start'}
        id="start-tab"
        onkeydown={(event) => handleViewTabKeydown(event, 'start')}
        role="tab"
        tabindex={activeView === 'start' ? 0 : -1}
        type="button"
        onclick={() => selectView('start')}
      >
        {tr('startCenter')}
      </button>
      <button
        aria-controls="editor-view"
        aria-selected={activeView === 'editor'}
        id="editor-tab"
        onkeydown={(event) => handleViewTabKeydown(event, 'editor')}
        role="tab"
        tabindex={activeView === 'editor' ? 0 : -1}
        type="button"
        onclick={() => selectView('editor')}
      >
        {tr('editor')}
      </button>
      <button
        aria-controls="settings-view"
        aria-selected={activeView === 'settings'}
        id="settings-tab"
        onkeydown={(event) => handleViewTabKeydown(event, 'settings')}
        role="tab"
        tabindex={activeView === 'settings' ? 0 : -1}
        type="button"
        onclick={() => selectView('settings')}
      >
        {tr('settings')}
      </button>
      <button
        aria-controls="about-view"
        aria-selected={activeView === 'about'}
        id="about-tab"
        onkeydown={(event) => handleViewTabKeydown(event, 'about')}
        role="tab"
        tabindex={activeView === 'about' ? 0 : -1}
        type="button"
        onclick={() => selectView('about')}
      >
        {tr('about')}
      </button>
    </div>
  </nav>

  <section class:hidden-view={activeView !== 'editor'} class="command-bar ribbon-bar" aria-label={tr('editingToolbar')}>
    <div class="ribbon-heading">
    <div class="ribbon-tabs" role="tablist" aria-label={tr('ribbonTabs')}>
      {#each ribbonOrder as tabId (tabId)}
        <button
          aria-controls="ribbon-tabpanel"
          aria-selected={activeRibbonTab === tabId}
          id={`ribbon-${tabId}-tab`}
          onkeydown={(event) => handleRibbonTabKeydown(event, tabId)}
          role="tab"
          tabindex={activeRibbonTab === tabId ? 0 : -1}
          type="button"
          onclick={() => (activeRibbonTab = tabId)}
        >
          {tr(tabId)}
        </button>
      {/each}
    </div>

    <div class="tool-group search-tools" role="search" aria-label={tr('findAndReplace')}>
      <button
        aria-controls="find-panel"
        aria-expanded={findPanelOpen}
        aria-label={tr('findAndReplace')}
        class="search-toggle"
        title={`${tr('findAndReplace')} (${shortcut('find')}, ${shortcut('replace')})`}
        type="button"
        onclick={toggleFindPanel}
      >
        <ToolbarIcon name="find" />{tr('find')}
      </button>
      <button
        aria-expanded={navigationPanelOpen}
        aria-label={tr('documentNavigation')}
        class="navigation-toggle"
        title={tr('documentNavigation')}
        type="button"
        onclick={toggleNavigationPanel}
      >
        <span aria-hidden="true" class="navigation-icon"></span>
      </button>
      {#if !settings.low_resource}
        <button class="properties-toggle" type="button" aria-pressed={propertiesOpen} title={tr('properties')}
          onclick={() => (propertiesOpen = !propertiesOpen)}>
          <ToolbarIcon name="panel" />{tr('properties')}
        </button>
      {/if}
      {#if findPanelOpen}
        <div class="find-popover" id="find-panel" use:fitPopup>
          <input
            aria-label={tr('find')}
            bind:this={findInput}
            bind:value={findQuery}
            onkeydown={handleFindInputKeydown}
            oninput={() => queueMicrotask(refreshFindState)}
            placeholder={tr('find')}
            type="search"
          />
          <label class="check-row compact">
            <input bind:checked={findCaseSensitive} onchange={() => queueMicrotask(refreshFindState)} type="checkbox" />
            {tr('case')}
          </label>
          <button disabled={findRanges.length === 0} type="button" onclick={findPrevious}>{tr('previous')}</button>
          <button disabled={findRanges.length === 0} type="button" onclick={findNext}>{tr('next')}</button>
          <span class="match-count">{activeFindLabel}</span>
          <input
            aria-label={tr('replace')}
            bind:this={replaceInput}
            bind:value={replaceText}
            placeholder={tr('replace')}
            type="text"
          />
          <button disabled={!editorEditable || findRanges.length === 0} type="button" onclick={replaceCurrentMatch}>{tr('replace')}</button>
          <button disabled={!editorEditable || findRanges.length === 0} type="button" onclick={replaceAllMatches}>{tr('all')}</button>
          <button type="button" class="icon-action" aria-label={tr('close')} onclick={toggleFindPanel}><ToolbarIcon name="close" /></button>
        </div>
      {/if}
    </div>
    </div>
    <div class="ribbon-groups" id="ribbon-tabpanel" role="tabpanel" aria-labelledby={`ribbon-${activeRibbonTab}-tab`}>
    <div class:hidden-ribbon={activeRibbonTab !== 'home'} class="tool-group history-tools" role="group" aria-label={tr('history')}>
      <button disabled={!editorEditable} title={shortcutTitle(tr('undo'), 'undo')} type="button" aria-label={tr('undo')} onclick={undoDocument}><ToolbarIcon name="undo" /></button>
      <button disabled={!editorEditable} title={shortcutTitle(tr('redo'), 'redo')} type="button" aria-label={tr('redo')} onclick={redoDocument}><ToolbarIcon name="redo" /></button>
      <button disabled={!editorEditable} title={tr('pastePlainText')} type="button" aria-label={tr('pastePlainText')} onclick={pastePlainText}><ToolbarIcon name="paste" /></button>
    </div>

    <div class:hidden-ribbon={activeRibbonTab !== 'view'} class="tool-group view-mode-tools" role="group" aria-label={tr('viewMode')}>
      <button
        aria-pressed={editorViewMode === 'draft'}
        class:active-format={editorViewMode === 'draft'}
        type="button"
        onclick={() => setEditorViewMode('draft')}
      >
        {tr('draftView')}
      </button>
      <button
        aria-pressed={editorViewMode === 'page-layout'}
        class:active-format={editorViewMode === 'page-layout'}
        type="button"
        onclick={() => setEditorViewMode('page-layout')}
      >
        {tr('pageLayoutView')}
      </button>
      <select
        aria-label={tr('zoom')}
        value={zoomChoice}
        onchange={(event) => setZoomChoice(event.currentTarget.value)}
        title={tr('zoom')}
      >
        <option value="fit-width">{tr('fitWidth')}</option>
        <option value="100">100%</option>
        <option value="custom">{tr('custom')}</option>
      </select>
      <label class="compact-number zoom-slider" title={tr('customZoom')}>
        {tr('zoom')}
        <input
          aria-label={tr('customZoom')}
          disabled={zoomChoice === 'fit-width'}
          min={minEditorZoom}
          max={maxEditorZoom}
          step={editorZoomStep}
          type="range"
          value={customZoomPercent}
          oninput={(event) => setCustomZoom(Number(event.currentTarget.value))}
        />
        <span class="zoom-value">{effectiveZoomPercent}%</span>
      </label>
      <label class="check-row compact ruler-toggle" title={tr('showRulers')}>
        <input bind:checked={showRulers} type="checkbox" />
        {tr('showRulers')}
      </label>
      <button
        aria-expanded={layoutPanelOpen}
        class:active-format={layoutPanelOpen}
        type="button"
        onclick={toggleLayoutPanel}
      >
        {tr('layoutStructure')}
      </button>
      <button
        aria-expanded={navigationPanelOpen}
        class:active-format={navigationPanelOpen}
        type="button"
        onclick={toggleNavigationPanel}
      >
        {tr('documentNavigation')}
      </button>
    </div>

    <div class:hidden-ribbon={activeRibbonTab !== 'layout'} class="tool-group page-layout-tools" role="group" aria-label={tr('pageSetup')}>
      <label class="page-format-field">
        {tr('pageSize')}
        <select
          aria-label={tr('pageSize')}
          disabled={!editorEditable}
          value={currentPageFormatId()}
          onchange={(event) => updatePageFormat(event.currentTarget.value)}
        >
          {#each pageFormats as format}
            <option value={format.id}>{format.label}</option>
          {/each}
          <option value="custom">{tr('custom')}</option>
        </select>
      </label>
      <label class="page-format-field">
        {tr('margins')}
        <select
          aria-label={tr('margins')}
          disabled={!editorEditable}
          value={currentMarginPresetId()}
          onchange={(event) => updatePageMarginsPreset(event.currentTarget.value)}
        >
          {#each marginPresets as preset}
            <option value={preset.id}>{tr(preset.labelKey)}</option>
          {/each}
          <option value="custom">{tr('custom')}</option>
        </select>
      </label>
      <button type="button" onclick={toggleLayoutPanel}>{tr('layoutStructure')}</button>
      <button disabled={!editorEditable} type="button" onclick={applyPageSetup}>{tr('applyPage')}</button>
    </div>

    <div class:hidden-ribbon={activeRibbonTab !== 'home'} class="tool-group style-tools" role="group" aria-label={tr('styles')}>
      <select
        aria-label={tr('styles')}
        disabled={!editorEditable}
        bind:value={selectedStyleId}
        onpointerdown={() => captureToolbarSelection(true)}
        onchange={(event) => applyParagraphStyle(event.currentTarget.value)}
        title={tr('styles')}
      >
        {#each paragraphStyles as style}
          <option value={style.id}>{style.label}</option>
        {/each}
      </select>
      <button
        disabled={!editorEditable}
        aria-label={tr('clearFormatting')}
        title={tr('clearFormatting')}
        type="button"
        onpointerdown={(event) => runToolbarPointerCommand(event, clearFormatting)}
        onclick={(event) => runToolbarKeyboardCommand(event, clearFormatting)}
      >
        {tr('clear')}
      </button>
    </div>

    <div class:hidden-ribbon={activeRibbonTab !== 'home'} class="tool-group formatting-tools" role="group" aria-label={tr('textFormatting')}>
      <button
        aria-label={tr('bold')}
        aria-pressed={activeFormatting.marks.bold}
        class:active-format={activeFormatting.marks.bold}
        class="format-button strong"
        disabled={!editorEditable}
        onpointerdown={(event) => runToolbarPointerCommand(event, () => applyInlineMark('bold', tr('bold')))}
        onmousedown={(event) => runToolbarMouseCommand(event, () => applyInlineMark('bold', tr('bold')))}
        title={shortcutTitle(tr('bold'), 'bold')}
        type="button"
        onclick={(event) => runToolbarKeyboardCommand(event, () => applyInlineMark('bold', tr('bold')))}
      >
        B
      </button>
      <button
        aria-label={tr('italic')}
        aria-pressed={activeFormatting.marks.italic}
        class:active-format={activeFormatting.marks.italic}
        class="format-button italic"
        disabled={!editorEditable}
        onpointerdown={(event) => runToolbarPointerCommand(event, () => applyInlineMark('italic', tr('italic')))}
        onmousedown={(event) => runToolbarMouseCommand(event, () => applyInlineMark('italic', tr('italic')))}
        title={shortcutTitle(tr('italic'), 'italic')}
        type="button"
        onclick={(event) => runToolbarKeyboardCommand(event, () => applyInlineMark('italic', tr('italic')))}
      >
        I
      </button>
      <button
        aria-label={tr('underline')}
        aria-pressed={activeFormatting.marks.underline}
        class:active-format={activeFormatting.marks.underline}
        class="format-button underline"
        disabled={!editorEditable}
        onpointerdown={(event) => runToolbarPointerCommand(event, () => applyInlineMark('underline', tr('underline')))}
        onmousedown={(event) => runToolbarMouseCommand(event, () => applyInlineMark('underline', tr('underline')))}
        title={shortcutTitle(tr('underline'), 'underline')}
        type="button"
        onclick={(event) => runToolbarKeyboardCommand(event, () => applyInlineMark('underline', tr('underline')))}
      >
        U
      </button>
      <button
        aria-label={tr('strikethrough')}
        aria-pressed={activeFormatting.marks.strikethrough}
        class:active-format={activeFormatting.marks.strikethrough}
        class="format-button strike"
        disabled={!editorEditable}
        onpointerdown={(event) => runToolbarPointerCommand(event, () => applyInlineMark('strikethrough', tr('strikethrough')))}
        onmousedown={(event) => runToolbarMouseCommand(event, () => applyInlineMark('strikethrough', tr('strikethrough')))}
        title={tr('strikethrough')}
        type="button"
        onclick={(event) => runToolbarKeyboardCommand(event, () => applyInlineMark('strikethrough', tr('strikethrough')))}
      >
        S
      </button>
      <button
        aria-label={tr('superscript')}
        aria-pressed={activeFormatting.marks.superscript}
        class:active-format={activeFormatting.marks.superscript}
        class="format-button script"
        disabled={!editorEditable}
        onpointerdown={(event) => runToolbarPointerCommand(event, () => applyInlineMark('superscript', tr('superscript')))}
        onmousedown={(event) => runToolbarMouseCommand(event, () => applyInlineMark('superscript', tr('superscript')))}
        title={tr('superscript')}
        type="button"
        onclick={(event) => runToolbarKeyboardCommand(event, () => applyInlineMark('superscript', tr('superscript')))}
      >
        x<sup>2</sup>
      </button>
      <button
        aria-label={tr('subscript')}
        aria-pressed={activeFormatting.marks.subscript}
        class:active-format={activeFormatting.marks.subscript}
        class="format-button script"
        disabled={!editorEditable}
        onpointerdown={(event) => runToolbarPointerCommand(event, () => applyInlineMark('subscript', tr('subscript')))}
        onmousedown={(event) => runToolbarMouseCommand(event, () => applyInlineMark('subscript', tr('subscript')))}
        title={tr('subscript')}
        type="button"
        onclick={(event) => runToolbarKeyboardCommand(event, () => applyInlineMark('subscript', tr('subscript')))}
      >
        x<sub>2</sub>
      </button>
    </div>

    <div class:hidden-ribbon={activeRibbonTab !== 'insert'} class="tool-group insert-tools" role="group" aria-label={tr('insert')}>
      <button type="button" disabled={!editorEditable} onclick={insertImageWithDialog}>
        <ToolbarIcon name="image" />{tr('insertImage')}
      </button>
      <button type="button" data-contents={hasContents ? 'edit' : 'insert'} disabled={!editorEditable}
        onpointerdown={() => captureToolbarSelection(true)} onclick={insertOrUpdateTableOfContents}>
        <ToolbarIcon name="contents" />{tr(hasContents ? 'editContents' : 'tableOfContents')}
      </button>
      {#if hasContents}
        <button type="button" data-contents="refresh" disabled={!editorEditable} onclick={() => manageContents(true)}>
          {tr('refreshContents')}
        </button>
      {/if}
      <button type="button" data-insert="page-break" disabled={!editorEditable || !canInsertPageBreak(view, lastEditorSelection)}
        title={shortcutTitle(tr('pageBreak'), 'pageBreak')} onpointerdown={() => captureToolbarSelection(true)}
        onclick={() => runToolbarCommand(addPageBreak)}>
        <ToolbarIcon name="page" />{tr('pageBreak')}
      </button>
      {#each ['footnote', 'endnote'] as kind}
        <button type="button" data-insert={kind} disabled={!editorEditable}
          onpointerdown={() => captureToolbarSelection(true)}
          onclick={() => void insertNote(kind === 'footnote' ? 'footnote' : 'endnote')}>
          {tr(kind === 'footnote' ? 'insertFootnote' : 'insertEndnote')}
        </button>
      {/each}
    </div>

    <div bind:this={linkToolsRoot} class:hidden-ribbon={activeRibbonTab !== 'insert'} class="tool-group link-tools" role="group" aria-label={tr('linkTools')}>
      <button
        aria-expanded={linkPanelOpen}
        aria-label={tr('openLinkPanel')}
        aria-pressed={Boolean(activeFormatting.linkHref)}
        class:active-format={Boolean(activeFormatting.linkHref)}
        disabled={!editorEditable}
        title={shortcutTitle(tr('link'), 'insertLink')}
        type="button"
        onpointerdown={(event) => runToolbarPointerCommand(event, () => void openLinkPanel())}
        onclick={(event) => runToolbarKeyboardCommand(event, () => void openLinkPanel())}
      >
        {tr('link')}
      </button>
      <button
        disabled={!editorEditable || !activeFormatting.linkHref}
        title={tr('removeLink')}
        type="button"
        onpointerdown={(event) => runToolbarPointerCommand(event, removeLinkFromSelection)}
        onclick={(event) => runToolbarKeyboardCommand(event, removeLinkFromSelection)}
      >
        {tr('unlink')}
      </button>
      <button
        aria-pressed={Boolean(activeFormatting.blockBookmarkId)}
        class:active-format={Boolean(activeFormatting.blockBookmarkId)}
        disabled={!editorEditable || !activeFormatting.blockType}
        title={tr('bookmark')}
        type="button"
        onpointerdown={(event) => runToolbarPointerCommand(event, addBookmarkToSelection)}
        onclick={(event) => runToolbarKeyboardCommand(event, addBookmarkToSelection)}
      >
        {tr('bookmark')}
      </button>
      <button
        disabled={!editorEditable || !activeFormatting.blockBookmarkId}
        title={tr('removeBookmark')}
        type="button"
        onpointerdown={(event) => runToolbarPointerCommand(event, removeBookmarkFromSelection)}
        onclick={(event) => runToolbarKeyboardCommand(event, removeBookmarkFromSelection)}
      >
        {tr('removeBookmarkShort')}
      </button>
      {#if linkPanelOpen}
        <div use:fitPopup class="link-popover" role="dialog" aria-label={tr('linkTools')}>
          {#if linkTargets.length > 0}
            <select
              aria-label={tr('linkTarget')}
              bind:value={selectedLinkTargetId}
              onchange={(event) => applyLinkTarget(event.currentTarget.value)}
            >
              <option value="">{tr('externalLink')}</option>
              {#each linkTargets as target}
                <option value={target.id}>
                  {target.kind === 'heading' && target.level ? `H${target.level} ` : ''}{target.label}
                </option>
              {/each}
            </select>
          {/if}
          <input
            aria-label={tr('linkHref')}
            bind:this={linkInput}
            bind:value={linkHrefInput}
            onkeydown={(event) => {
              if (event.key === 'Enter') {
                event.preventDefault();
                applyLinkFromPanel();
              }
            }}
            placeholder="https://example.invalid or #bookmark"
            type="text"
          />
          <button type="button" onpointerdown={(event) => event.preventDefault()} onclick={applyLinkFromPanel}>
            {tr('apply')}
          </button>
          <button type="button" onpointerdown={(event) => event.preventDefault()} onclick={removeLinkFromSelection}>
            {tr('removeLink')}
          </button>
        </div>
      {/if}
    </div>

    <div class:hidden-ribbon={activeRibbonTab !== 'review'} class="tool-group comment-tools" role="group" aria-label={tr('comments')}>
      <label class="check-row compact review-toggle" title={tr('recordChanges')}>
        <input
          checked={trackChangesRecording}
          disabled={!editorEditable}
          type="checkbox"
          onchange={(event) => setTrackChangesRecording(event.currentTarget.checked)}
        />
        {tr('recordChanges')}
      </label>
      <button type="button" data-history="open" disabled={!editorEditable} onclick={showHistory}>
        <ToolbarIcon name="history" />{tr('revisionHistory')}
      </button>
      <button
        aria-expanded={reviewPanelOpen}
        class:active-format={reviewPanelOpen}
        disabled={!editorEditable && trackedChangeCount === 0}
        title={tr('reviewChanges')}
        type="button"
        onclick={() => (reviewPanelOpen = !reviewPanelOpen)}
      >
        {tr('reviewChanges')}{trackedChangeCount > 0 ? ` ${trackedChangeCount}` : ''}
      </button>
      <button
        aria-expanded={commentsPanelOpen}
        class:active-format={commentsPanelOpen}
        disabled={!editorEditable && commentThreads.length === 0}
        title={shortcutTitle(tr('comments'), 'insertComment')}
        type="button"
        onclick={() => (commentsPanelOpen = !commentsPanelOpen)}
      >
        {tr('comments')}{unresolvedCommentCount > 0 ? ` ${unresolvedCommentCount}` : ''}
      </button>
      <button
        aria-expanded={notesPanelOpen}
        class:active-format={notesPanelOpen}
        disabled={noteSummaries.length === 0}
        title={tr('notes')}
        type="button"
        onclick={() => (notesPanelOpen = !notesPanelOpen)}
      >
        {tr('notes')}{noteSummaries.length > 0 ? ` ${noteSummaries.length}` : ''}
      </button>
      <button
        aria-expanded={spellingPanelOpen}
        class:active-format={spellingPanelOpen}
        title={tr('languageTools')}
        type="button"
        onclick={toggleSpellingPanel}
      >
        {tr('spelling')}{spellIssueRanges.length > 0 ? ` ${spellIssueRanges.length}` : ''}
      </button>
      <button
        disabled={!editorEditable}
        title={tr('insertFootnote')}
        type="button"
        onpointerdown={(event) => runToolbarPointerCommand(event, () => void insertNote('footnote'))}
        onclick={(event) => runToolbarKeyboardCommand(event, () => void insertNote('footnote'))}
      >
        {tr('insertFootnote')}
      </button>
      <button
        disabled={!editorEditable}
        title={tr('insertEndnote')}
        type="button"
        onpointerdown={(event) => runToolbarPointerCommand(event, () => void insertNote('endnote'))}
        onclick={(event) => runToolbarKeyboardCommand(event, () => void insertNote('endnote'))}
      >
        {tr('insertEndnote')}
      </button>
    </div>

    <div class:hidden-ribbon={activeRibbonTab !== 'home'} class="tool-group font-tools" role="group" aria-label={tr('fontControls')}>
      <select
        aria-label={tr('fontFamily')}
        disabled={!editorEditable}
        bind:value={selectedFontFamily}
        onpointerdown={() => captureToolbarSelection(true)}
        onchange={(event) => applyTextStyle({ fontFamily: event.currentTarget.value }, tr('fontFamily'))}
        title={tr('fontFamily')}
      >
        {#each fontFamilies as font}
          <option value={font.id}>{font.label}</option>
        {/each}
      </select>
      <select
        aria-label={tr('fontSize')}
        disabled={!editorEditable}
        bind:value={selectedFontSize}
        onpointerdown={() => captureToolbarSelection(true)}
        onchange={(event) => applyTextStyle({ fontSizePt: Number(event.currentTarget.value) }, tr('fontSize'))}
        title={tr('fontSize')}
      >
        {#each fontSizes as size}
          <option value={size}>{size} pt</option>
        {/each}
      </select>
      <input
        aria-label={tr('textColor')}
        disabled={!editorEditable}
        bind:value={selectedTextColor}
        class="color-input"
        onpointerdown={() => captureToolbarSelection(true)}
        onchange={(event) => applyTextStyle({ textColor: event.currentTarget.value }, tr('textColor'))}
        title={tr('textColor')}
        type="color"
      />
      <input
        aria-label={tr('highlightColor')}
        disabled={!editorEditable}
        bind:value={selectedHighlightColor}
        class="color-input"
        onpointerdown={() => captureToolbarSelection(true)}
        onchange={(event) => applyTextStyle({ highlightColor: event.currentTarget.value }, tr('highlightColor'))}
        title={tr('highlightColor')}
        type="color"
      />
    </div>

    <div class:hidden-ribbon={activeRibbonTab !== 'home'} class="tool-group block-tools" role="group" aria-label={tr('blockFormatting')}>
      <button
        disabled={!editorEditable}
        aria-label={tr('normalParagraph')}
        title={tr('normalParagraph')}
        onpointerdown={(event) => runToolbarPointerCommand(event, applyParagraph)}
        onmousedown={(event) => runToolbarMouseCommand(event, applyParagraph)}
        type="button"
        onclick={(event) => runToolbarKeyboardCommand(event, applyParagraph)}
      >
        {tr('paragraph')}
      </button>
      <button
        disabled={!editorEditable}
        onpointerdown={(event) => runToolbarPointerCommand(event, () => applyHeading(1))}
        onmousedown={(event) => runToolbarMouseCommand(event, () => applyHeading(1))}
        aria-label={tr('headingLevel', { level: 1 })}
        title={shortcutTitle(tr('headingLevel', { level: 1 }), 'heading1')}
        type="button"
        onclick={(event) => runToolbarKeyboardCommand(event, () => applyHeading(1))}
      >
        {tr('heading1')}
      </button>
      <button
        disabled={!editorEditable}
        onpointerdown={(event) => runToolbarPointerCommand(event, () => applyHeading(2))}
        onmousedown={(event) => runToolbarMouseCommand(event, () => applyHeading(2))}
        aria-label={tr('headingLevel', { level: 2 })}
        title={shortcutTitle(tr('headingLevel', { level: 2 }), 'heading2')}
        type="button"
        onclick={(event) => runToolbarKeyboardCommand(event, () => applyHeading(2))}
      >
        {tr('heading2')}
      </button>
      <button
        disabled={!editorEditable}
        onpointerdown={(event) => runToolbarPointerCommand(event, () => applyHeading(3))}
        onmousedown={(event) => runToolbarMouseCommand(event, () => applyHeading(3))}
        aria-label={tr('headingLevel', { level: 3 })}
        title={shortcutTitle(tr('headingLevel', { level: 3 }), 'heading3')}
        type="button"
        onclick={(event) => runToolbarKeyboardCommand(event, () => applyHeading(3))}
      >
        {tr('heading3')}
      </button>
    </div>

    <div class:hidden-ribbon={activeRibbonTab !== 'home' && activeRibbonTab !== 'layout'} class="tool-group paragraph-tools" role="group" aria-label={tr('paragraphControls')}>
      <button aria-label={tr('alignLeft')}
        aria-pressed={activeFormatting.paragraphFormat.align === 'left'}
        class:active-format={activeFormatting.paragraphFormat.align === 'left'}
        disabled={!editorEditable}
        title={tr('alignLeft')}
        type="button"
        onpointerdown={(event) => runToolbarPointerCommand(event, () => applyParagraphFormat({ align: 'left' }, tr('alignLeft')))}
        onclick={(event) => runToolbarKeyboardCommand(event, () => applyParagraphFormat({ align: 'left' }, tr('alignLeft')))}
      >
        <ToolbarIcon name="left" />
      </button>
      <button aria-label={tr('alignCenter')}
        aria-pressed={activeFormatting.paragraphFormat.align === 'center'}
        class:active-format={activeFormatting.paragraphFormat.align === 'center'}
        disabled={!editorEditable}
        title={tr('alignCenter')}
        type="button"
        onpointerdown={(event) => runToolbarPointerCommand(event, () => applyParagraphFormat({ align: 'center' }, tr('alignCenter')))}
        onclick={(event) => runToolbarKeyboardCommand(event, () => applyParagraphFormat({ align: 'center' }, tr('alignCenter')))}
      >
        <ToolbarIcon name="center" />
      </button>
      <button aria-label={tr('alignRight')}
        aria-pressed={activeFormatting.paragraphFormat.align === 'right'}
        class:active-format={activeFormatting.paragraphFormat.align === 'right'}
        disabled={!editorEditable}
        title={tr('alignRight')}
        type="button"
        onpointerdown={(event) => runToolbarPointerCommand(event, () => applyParagraphFormat({ align: 'right' }, tr('alignRight')))}
        onclick={(event) => runToolbarKeyboardCommand(event, () => applyParagraphFormat({ align: 'right' }, tr('alignRight')))}
      >
        <ToolbarIcon name="right" />
      </button>
      <button aria-label={tr('alignJustify')}
        aria-pressed={activeFormatting.paragraphFormat.align === 'justify'}
        class:active-format={activeFormatting.paragraphFormat.align === 'justify'}
        disabled={!editorEditable}
        title={tr('alignJustify')}
        type="button"
        onpointerdown={(event) => runToolbarPointerCommand(event, () => applyParagraphFormat({ align: 'justify' }, tr('alignJustify')))}
        onclick={(event) => runToolbarKeyboardCommand(event, () => applyParagraphFormat({ align: 'justify' }, tr('alignJustify')))}
      >
        <ToolbarIcon name="justify" />
      </button>
      {#if activeRibbonTab === 'layout'}
      <select
        aria-label={tr('lineSpacing')}
        disabled={!editorEditable}
        bind:value={selectedLineSpacing}
        onpointerdown={() => captureToolbarSelection(true)}
        onchange={(event) => applyParagraphFormat({ lineSpacing: Number(event.currentTarget.value) }, tr('lineSpacing'))}
        title={tr('lineSpacing')}
      >
        {#each lineSpacings as lineSpacing}
          <option value={lineSpacing.id}>{lineSpacing.label}</option>
        {/each}
      </select>
      <label class="compact-number" title={tr('spacingBefore')}>
        {tr('before')}
        <input
          disabled={!editorEditable}
          min="0"
          max="50"
          type="number"
          value={spacingBefore}
          onpointerdown={() => captureToolbarSelection(true)}
          onchange={(event) => setSpacingField('spacingBefore', event.currentTarget.valueAsNumber)}
        />
      </label>
      <label class="compact-number" title={tr('spacingAfter')}>
        {tr('after')}
        <input
          disabled={!editorEditable}
          min="0"
          max="50"
          type="number"
          value={spacingAfter}
          onpointerdown={() => captureToolbarSelection(true)}
          onchange={(event) => setSpacingField('spacingAfter', event.currentTarget.valueAsNumber)}
        />
      </label>
      <label class="compact-number" title={tr('firstLineIndent')}>
        {tr('firstLine')}
        <input
          disabled={!editorEditable}
          min="-50"
          max="50"
          type="number"
          value={firstLineIndent}
          onpointerdown={() => captureToolbarSelection(true)}
          onchange={(event) => setSpacingField('firstLineIndent', event.currentTarget.valueAsNumber)}
        />
      </label>
      {/if}
    </div>

    <div class:hidden-ribbon={activeRibbonTab !== 'home' && activeRibbonTab !== 'layout'} class="tool-group list-tools" role="group" aria-label={tr('lists')}>
      <button aria-label={tr('bulletList')}
        aria-pressed={activeFormatting.list?.type === 'bullet_list'}
        class:active-format={activeFormatting.list?.type === 'bullet_list'}
        disabled={!editorEditable}
        title={shortcutTitle(tr('bulletList'), 'bulletList')}
        type="button"
        onpointerdown={(event) => runToolbarPointerCommand(event, () => applyList('bullet_list'))}
        onclick={(event) => runToolbarKeyboardCommand(event, () => applyList('bullet_list'))}
      >
        <ToolbarIcon name="bullets" />
      </button>
      <button aria-label={tr('numberedList')}
        aria-pressed={activeFormatting.list?.type === 'ordered_list'}
        class:active-format={activeFormatting.list?.type === 'ordered_list'}
        disabled={!editorEditable}
        title={shortcutTitle(tr('numberedList'), 'numberedList')}
        type="button"
        onpointerdown={(event) => runToolbarPointerCommand(event, () => applyList('ordered_list'))}
        onclick={(event) => runToolbarKeyboardCommand(event, () => applyList('ordered_list'))}
      >
        <ToolbarIcon name="numbers" />
      </button>
      <button aria-label={tr('decreaseIndent')}
        disabled={!editorEditable}
        title={shortcutTitle(tr('decreaseIndent'), 'decreaseIndent')}
        type="button"
        onpointerdown={(event) => runToolbarPointerCommand(event, () => adjustListLevel(-1))}
        onclick={(event) => runToolbarKeyboardCommand(event, () => adjustListLevel(-1))}
      >
        <ToolbarIcon name="outdent" />
      </button>
      <button aria-label={tr('increaseIndent')}
        disabled={!editorEditable}
        title={shortcutTitle(tr('increaseIndent'), 'increaseIndent')}
        type="button"
        onpointerdown={(event) => runToolbarPointerCommand(event, () => adjustListLevel(1))}
        onclick={(event) => runToolbarKeyboardCommand(event, () => adjustListLevel(1))}
      >
        <ToolbarIcon name="indent" />
      </button>
    </div>

    <div class:hidden-ribbon={activeRibbonTab !== 'insert'} class="tool-group table-tools" role="group" aria-label={tr('tables')}>
      <label class="table-size-field" title={tr('tableRows')}>
        {tr('rowsLabel')}
        <select
          aria-label={tr('tableRows')}
          disabled={!editorEditable}
          bind:value={tableRows}
          onpointerdown={() => captureToolbarSelection(true)}
        >
          {#each tableDimensions as size}
            <option value={size}>{size}</option>
          {/each}
        </select>
      </label>
      <label class="table-size-field" title={tr('tableColumns')}>
        {tr('columnsLabel')}
        <select
          aria-label={tr('tableColumns')}
          disabled={!editorEditable}
          bind:value={tableColumns}
          onpointerdown={() => captureToolbarSelection(true)}
        >
          {#each tableDimensions as size}
            <option value={size}>{size}</option>
          {/each}
        </select>
      </label>
      <button
        class="table-insert-button"
        disabled={!editorEditable}
        title={tr('insertTable')}
        type="button"
        onpointerdown={(event) => runToolbarPointerCommand(event, insertTable)}
        onclick={(event) => runToolbarKeyboardCommand(event, insertTable)}
      >
        <ToolbarIcon name="table" />{tr('insertTable')}
      </button>
      <button
        class="table-insert-button"
        aria-expanded={objectsPanelOpen}
        class:active-format={objectsPanelOpen}
        title={tr('objectsWorkspace')}
        type="button"
        onclick={toggleObjectsPanel}
      >
        {tr('objects')}
      </button>
      {#if activeFormatting.table}
      <button
        disabled={!editorEditable || !activeFormatting.table?.canAddRow}
        title={tr('addRowAbove')}
        type="button"
        onpointerdown={(event) => runToolbarPointerCommand(event, () => editTable('add_row_above'))}
        onclick={(event) => runToolbarKeyboardCommand(event, () => editTable('add_row_above'))}
      >
        {tr('addRowAbove')}
      </button>
      <button
        disabled={!editorEditable || !activeFormatting.table?.canAddRow}
        title={tr('addRowBelow')}
        type="button"
        onpointerdown={(event) => runToolbarPointerCommand(event, () => editTable('add_row_below'))}
        onclick={(event) => runToolbarKeyboardCommand(event, () => editTable('add_row_below'))}
      >
        {tr('addRowBelow')}
      </button>
      <button
        disabled={!editorEditable || !activeFormatting.table?.canDeleteRow}
        title={tr('deleteRow')}
        type="button"
        onpointerdown={(event) => runToolbarPointerCommand(event, () => editTable('delete_row'))}
        onclick={(event) => runToolbarKeyboardCommand(event, () => editTable('delete_row'))}
      >
        {tr('deleteRow')}
      </button>
      <button
        disabled={!editorEditable || !activeFormatting.table?.canAddColumn}
        title={tr('addColumnLeft')}
        type="button"
        onpointerdown={(event) => runToolbarPointerCommand(event, () => editTable('add_column_left'))}
        onclick={(event) => runToolbarKeyboardCommand(event, () => editTable('add_column_left'))}
      >
        {tr('addColumnLeft')}
      </button>
      <button
        disabled={!editorEditable || !activeFormatting.table?.canAddColumn}
        title={tr('addColumnRight')}
        type="button"
        onpointerdown={(event) => runToolbarPointerCommand(event, () => editTable('add_column_right'))}
        onclick={(event) => runToolbarKeyboardCommand(event, () => editTable('add_column_right'))}
      >
        {tr('addColumnRight')}
      </button>
      <button
        disabled={!editorEditable || !activeFormatting.table?.canDeleteColumn}
        title={tr('deleteColumn')}
        type="button"
        onpointerdown={(event) => runToolbarPointerCommand(event, () => editTable('delete_column'))}
        onclick={(event) => runToolbarKeyboardCommand(event, () => editTable('delete_column'))}
      >
        {tr('deleteColumn')}
      </button>
      <button
        disabled={!editorEditable || !activeFormatting.table?.canDeleteTable}
        title={tr('deleteTable')}
        type="button"
        onpointerdown={(event) => runToolbarPointerCommand(event, () => editTable('delete_table'))}
        onclick={(event) => runToolbarKeyboardCommand(event, () => editTable('delete_table'))}
      >
        {tr('deleteTable')}
      </button>
        <label class="compact-number table-column-width" title={tr('tableColumnWidth')}>
          {tr('tableColumnWidth')}
          <input
            disabled={!editorEditable || activeFormatting.table.columns <= 1}
            min={activeFormatting.table.column.minPercent}
            max={activeFormatting.table.column.maxPercent}
            step="1"
            type="range"
            bind:value={tableColumnWidthPercent}
            onpointerdown={() => captureToolbarSelection(true)}
            onchange={(event) => setTableColumnWidth(Number(event.currentTarget.value))}
          />
          <input
            disabled={!editorEditable || activeFormatting.table.columns <= 1}
            min={activeFormatting.table.column.minPercent}
            max={activeFormatting.table.column.maxPercent}
            step="1"
            type="number"
            bind:value={tableColumnWidthPercent}
            onpointerdown={() => captureToolbarSelection(true)}
            onchange={(event) => setTableColumnWidth(Number(event.currentTarget.value))}
          />
        </label>
        <label class="table-cell-field" title={tr('tableCellBackground')}>
          {tr('tableCellBackground')}
          <select
            aria-label={tr('tableCellBackground')}
            disabled={!editorEditable}
            bind:value={tableCellBackground}
            onpointerdown={() => captureToolbarSelection(true)}
            onchange={(event) => setTableCellBackground(event.currentTarget.value)}
          >
            {#each tableCellBackgrounds as background}
              <option value={background.id}>{tr(background.labelKey)}</option>
            {/each}
          </select>
        </label>
        <label class="table-cell-field" title={tr('tableCellAlignment')}>
          {tr('tableCellAlignment')}
          <select
            aria-label={tr('tableCellAlignment')}
            disabled={!editorEditable}
            bind:value={tableCellAlignment}
            onpointerdown={() => captureToolbarSelection(true)}
            onchange={(event) => setTableCellAlignment(event.currentTarget.value)}
          >
            {#each tableCellAlignments as alignment}
              <option value={alignment.id}>{tr(alignment.labelKey)}</option>
            {/each}
          </select>
        </label>
        <label class="table-cell-field" title={tr('tableCellBorder')}>
          {tr('tableCellBorder')}
          <select
            aria-label={tr('tableCellBorder')}
            disabled={!editorEditable}
            bind:value={tableCellBorder}
            onpointerdown={() => captureToolbarSelection(true)}
            onchange={(event) => setTableCellBorder(event.currentTarget.value)}
          >
            <option value="visible">{tr('tableCellBorderVisible')}</option>
            <option value="hidden">{tr('tableCellBorderHidden')}</option>
          </select>
        </label>
      {/if}
    </div>

    {#if activeFormatting.image}
      <div class:hidden-ribbon={activeRibbonTab !== 'insert'} class="tool-group image-tools" role="group" aria-label={tr('imageControls')}>
        <label class="image-text-field">
          {tr('imageAltText')}
          <input
            disabled={!editorEditable}
            bind:value={imageAltText}
            onpointerdown={() => captureToolbarSelection(true)}
            onchange={() => applyImageAttrs({ altText: imageAltText })}
            type="text"
          />
        </label>
        <label class="image-text-field">
          {tr('imageCaption')}
          <input
            disabled={!editorEditable}
            bind:value={imageCaption}
            onpointerdown={() => captureToolbarSelection(true)}
            onchange={() => applyImageAttrs({ caption: imageCaption })}
            type="text"
          />
        </label>
        <select
          aria-label={tr('imageAlignment')}
          disabled={!editorEditable}
          bind:value={imageAlignment}
          onpointerdown={() => captureToolbarSelection(true)}
          onchange={(event) => setImageAlignment(event.currentTarget.value)}
          title={tr('imageAlignment')}
        >
          {#each imageAlignments as alignment}
            <option value={alignment.id}>{alignment.label}</option>
          {/each}
        </select>
        <label class="compact-number image-scale" title={tr('imageScale')}>
          {tr('imageScale')}
          <input
            disabled={!editorEditable}
            min="25"
            max="200"
            step="5"
            type="range"
            bind:value={imageScalePercent}
            onpointerdown={() => captureToolbarSelection(true)}
            onchange={(event) => setImageScale(Number(event.currentTarget.value))}
          />
          <input
            disabled={!editorEditable}
            min="25"
            max="200"
            type="number"
            value={imageScalePercent}
            onpointerdown={() => captureToolbarSelection(true)}
            onchange={(event) => setImageScale(event.currentTarget.valueAsNumber)}
          />
        </label>
      </div>
    {/if}

    </div>
  </section>

  <section
    class={`workspace${showWorkspaceSidebar ? ' has-sidebar' : ''}${showContextInspector ? ' has-context-inspector' : ''}`}
    aria-label={tr('documentWorkspace')}
  >
    {#if showWorkspaceSidebar}
      <aside class="sidebar" aria-label={tr('writingTools')}>
        <button type="button" class="icon-action close-sidebar" aria-label={tr('close')} onclick={closeSidebar}>
          <ToolbarIcon name="close" />
        </button>
        {#if navigationPanelOpen}
          <section class="navigation-panel" aria-label={tr('documentNavigation')}>
            <div class="sidebar-section-heading">
              <h2>{tr('documentNavigation')}</h2>
              <span>{activeFindLabel}</span>
            </div>

            <div class="navigation-summary-grid">
              <div>
                <span>{tr('findMatches')}</span>
                <strong>{findRanges.length}</strong>
              </div>
              <div>
                <span>{tr('headings')}</span>
                <strong>{navigatorHeadings.length}</strong>
              </div>
              <div>
                <span>{tr('linkTargets')}</span>
                <strong>{linkTargets.length}</strong>
              </div>
            </div>

            <section class="navigation-card" aria-label={tr('findAndReplace')}>
              <div class="navigation-card-heading">
                <h3>{tr('findAndReplace')}</h3>
                <span>{activeFindLabel}</span>
              </div>
              <div class="navigation-find-grid">
                <input
                  aria-label={tr('find')}
                  bind:this={findInput}
                  bind:value={findQuery}
                  onkeydown={handleFindInputKeydown}
                  oninput={() => queueMicrotask(refreshFindState)}
                  placeholder={tr('find')}
                  type="search"
                />
                <label class="check-row compact">
                  <input bind:checked={findCaseSensitive} onchange={() => queueMicrotask(refreshFindState)} type="checkbox" />
                  {tr('case')}
                </label>
                <button disabled={findRanges.length === 0} type="button" onclick={findPrevious}>{tr('previous')}</button>
                <button disabled={findRanges.length === 0} type="button" onclick={findNext}>{tr('next')}</button>
                <input
                  aria-label={tr('replace')}
                  bind:this={replaceInput}
                  bind:value={replaceText}
                  placeholder={tr('replace')}
                  type="text"
                />
                <button disabled={!editorEditable || findRanges.length === 0} type="button" onclick={replaceCurrentMatch}>
                  {tr('replace')}
                </button>
                <button disabled={!editorEditable || findRanges.length === 0} type="button" onclick={replaceAllMatches}>
                  {tr('all')}
                </button>
              </div>
            </section>

            <section class="navigation-card" aria-label={tr('headings')}>
              <div class="navigation-card-heading">
                <h3>{tr('headings')}</h3>
                <span>H1 {headingLevelCounts.h1} / H2 {headingLevelCounts.h2} / H3 {headingLevelCounts.h3}</span>
              </div>
              {#if navigatorHeadings.length > 0}
                <ul class="navigation-list">
                  {#each navigatorHeadings as heading}
                    <li class={`navigator-level-${heading.level}`}>
                      <button type="button" onclick={() => jumpToHeading(heading)}>
                        <span class="navigator-marker">H{heading.level}</span>
                        <span>{heading.text}</span>
                      </button>
                    </li>
                  {/each}
                </ul>
              {:else}
                <p class="empty-sidebar-note">{tr('noHeadings')}</p>
              {/if}
            </section>

            <section class="navigation-card" aria-label={tr('linksAndBookmarks')}>
              <div class="navigation-card-heading">
                <h3>{tr('linksAndBookmarks')}</h3>
                <span>{linkTargetCounts.headings}/{linkTargetCounts.bookmarks}</span>
              </div>
              {#if linkTargets.length > 0}
                <ul class="navigation-list link-target-list">
                  {#each linkTargets as target}
                    <li class:bookmark-target={target.kind === 'bookmark'}>
                      <button type="button" onclick={() => jumpToLinkTarget(target)}>
                        <span class="navigator-marker">
                          {target.kind === 'heading' && target.level ? `H${target.level}` : 'BM'}
                        </span>
                        <span class="target-label">{target.label}</span>
                        <small>#{target.id}</small>
                      </button>
                    </li>
                  {/each}
                </ul>
              {:else}
                <p class="empty-sidebar-note">{tr('noLinkTargets')}</p>
              {/if}
            </section>

            <section class="navigation-card" aria-label={tr('quickAccess')}>
              <div class="navigation-card-heading">
                <h3>{tr('quickAccess')}</h3>
                <span>{fileState.recent_documents.length + fileState.recovery_documents.length}</span>
              </div>
              {#if fileState.recent_documents.length > 0}
                <h4>{tr('recent')}</h4>
                <ul class="navigation-action-list">
                  {#each fileState.recent_documents as recent}
                    <li>
                      <span>{recent.label}{recent.is_current ? ' *' : ''}</span>
                      <button type="button" onclick={() => openRecentDocument(recent.token)}>{tr('openRecent')}</button>
                    </li>
                  {/each}
                </ul>
              {:else}
                <p class="empty-sidebar-note">{tr('noRecentDocuments')}</p>
              {/if}

              {#if fileState.recovery_documents.length > 0}
                <h4>{tr('recovery')}</h4>
                <ul class="navigation-action-list">
                  {#each fileState.recovery_documents as recovery}
                    <li>
                      <span>{recovery.label}</span>
                      <button type="button" onclick={() => recoverDocument(recovery.token)}>{tr('recover')}</button>
                      <button type="button" onclick={() => discardRecovery(recovery.token)}>{tr('discard')}</button>
                    </li>
                  {/each}
                </ul>
              {/if}
            </section>
          </section>
        {/if}

        {#if !navigationPanelOpen && !settings.low_resource && navigatorHeadings.length > 0}
          <h2>{tr('navigator')}</h2>
          <ul class="navigator-list">
            {#each navigatorHeadings as heading}
              <li class={`navigator-level-${heading.level}`}>
                <button type="button" onclick={() => jumpToHeading(heading)}>
                  <span class="navigator-marker">H{heading.level}</span>
                  <span>{heading.text}</span>
                </button>
              </li>
            {/each}
          </ul>
        {/if}

        {#if layoutPanelOpen}
          <section class="layout-panel" aria-label={tr('layoutStructure')}>
            <div class="sidebar-section-heading">
              <h2>{tr('layoutStructure')}</h2>
              <span>{currentPageFormatLabel}</span>
            </div>
            <div class="layout-summary-grid">
              <div>
                <span>{tr('pageSize')}</span>
                <strong>{currentPageFormatLabel}</strong>
              </div>
              <div>
                <span>{tr('margins')}</span>
                <strong>{marginSummary}</strong>
              </div>
              <div>
                <span>{tr('headings')}</span>
                <strong>{navigatorHeadings.length}</strong>
              </div>
            </div>

            <div class="layout-control-grid">
              <label>
                {tr('pageSize')}
                <select
                  aria-label={tr('pageSize')}
                  disabled={!editorEditable}
                  value={currentPageFormatId()}
                  onchange={(event) => updatePageFormat(event.currentTarget.value)}
                >
                  {#each pageFormats as format}
                    <option value={format.id}>{format.label}</option>
                  {/each}
                  <option value="custom">{tr('custom')}</option>
                </select>
              </label>
              <label>
                {tr('margins')}
                <select
                  aria-label={tr('margins')}
                  disabled={!editorEditable}
                  value={currentMarginPresetId()}
                  onchange={(event) => updatePageMarginsPreset(event.currentTarget.value)}
                >
                  {#each marginPresets as preset}
                    <option value={preset.id}>{tr(preset.labelKey)}</option>
                  {/each}
                  <option value="custom">{tr('custom')}</option>
                </select>
              </label>
            </div>

            <div class="layout-preset-row" role="group" aria-label={tr('marginPresets')}>
              {#each marginPresets as preset}
                <button
                  aria-pressed={currentMarginPresetId() === preset.id}
                  class:active-filter={currentMarginPresetId() === preset.id}
                  type="button"
                  disabled={!editorEditable}
                  onclick={() => updatePageMarginsPreset(preset.id)}
                >
                  {tr(preset.labelKey)}
                </button>
              {/each}
            </div>

            <div class="page-dimension-grid">
              <label>
                {tr('width')}
                <input
                  min="50"
                  max="500"
                  type="number"
                  disabled={!editorEditable}
                  value={pageSetup.width_mm}
                  oninput={(event) => updatePageSetupField('width_mm', event.currentTarget.valueAsNumber)}
                />
              </label>
              <label>
                {tr('height')}
                <input
                  min="50"
                  max="500"
                  type="number"
                  disabled={!editorEditable}
                  value={pageSetup.height_mm}
                  oninput={(event) => updatePageSetupField('height_mm', event.currentTarget.valueAsNumber)}
                />
              </label>
              <label>
                {tr('top')}
                <input
                  min="0"
                  max="100"
                  type="number"
                  disabled={!editorEditable}
                  value={pageSetup.margin_top_mm}
                  oninput={(event) => updatePageSetupField('margin_top_mm', event.currentTarget.valueAsNumber)}
                />
              </label>
              <label>
                {tr('right')}
                <input
                  min="0"
                  max="100"
                  type="number"
                  disabled={!editorEditable}
                  value={pageSetup.margin_right_mm}
                  oninput={(event) => updatePageSetupField('margin_right_mm', event.currentTarget.valueAsNumber)}
                />
              </label>
              <label>
                {tr('bottom')}
                <input
                  min="0"
                  max="100"
                  type="number"
                  disabled={!editorEditable}
                  value={pageSetup.margin_bottom_mm}
                  oninput={(event) => updatePageSetupField('margin_bottom_mm', event.currentTarget.valueAsNumber)}
                />
              </label>
              <label>
                {tr('left')}
                <input
                  min="0"
                  max="100"
                  type="number"
                  disabled={!editorEditable}
                  value={pageSetup.margin_left_mm}
                  oninput={(event) => updatePageSetupField('margin_left_mm', event.currentTarget.valueAsNumber)}
                />
              </label>
            </div>

            <div class="layout-action-row">
              <button disabled={!editorEditable} type="button" onclick={applyPageSetup}>{tr('applyPage')}</button>
              <button
                disabled={!editorEditable}
                type="button"
                onclick={insertOrUpdateTableOfContents}
              >
                {tr(hasContents ? 'editContents' : 'tableOfContents')}
              </button>
            </div>

            <div class="layout-view-row" role="group" aria-label={tr('viewMode')}>
              <button
                aria-pressed={editorViewMode === 'draft'}
                class:active-filter={editorViewMode === 'draft'}
                type="button"
                onclick={() => setEditorViewMode('draft')}
              >
                {tr('draftView')}
              </button>
              <button
                aria-pressed={editorViewMode === 'page-layout'}
                class:active-filter={editorViewMode === 'page-layout'}
                type="button"
                onclick={() => setEditorViewMode('page-layout')}
              >
                {tr('pageLayoutView')}
              </button>
              <label class="check-row compact">
                <input bind:checked={showRulers} type="checkbox" />
                {tr('showRulers')}
              </label>
            </div>

            <section class="layout-structure-section" aria-label={tr('documentStructure')}>
              <div class="layout-structure-heading">
                <h3>{tr('documentStructure')}</h3>
                <span>H1 {headingLevelCounts.h1} / H2 {headingLevelCounts.h2} / H3 {headingLevelCounts.h3}</span>
              </div>
              {#if navigatorHeadings.length > 0}
                <ul class="layout-outline-list">
                  {#each navigatorHeadings as heading}
                    <li class={`navigator-level-${heading.level}`}>
                      <button type="button" onclick={() => jumpToHeading(heading)}>
                        <span class="navigator-marker">H{heading.level}</span>
                        <span>{heading.text}</span>
                      </button>
                    </li>
                  {/each}
                </ul>
              {:else}
                <p class="empty-sidebar-note">{tr('noHeadings')}</p>
              {/if}
            </section>
          </section>
        {/if}

        {#if objectsPanelOpen}
          <section class="objects-panel" aria-label={tr('objectsWorkspace')}>
            <div class="sidebar-section-heading">
              <h2>{tr('objectsWorkspace')}</h2>
              <span>{selectedObjectLabel}</span>
            </div>
            <div class="object-summary-grid">
              <div>
                <span>{tr('activeObject')}</span>
                <strong>{selectedObjectLabel}</strong>
              </div>
              <div>
                <span>{tr('tables')}</span>
                <strong>{tableCount}</strong>
              </div>
              <div>
                <span>{tr('images')}</span>
                <strong>{expandedStats.imageCount}</strong>
              </div>
            </div>

            <section class="object-card" aria-label={tr('insert')}>
              <div class="object-card-heading">
                <h3>{tr('insert')}</h3>
              </div>
              <div class="object-insert-grid">
                <label>
                  {tr('tableRows')}
                  <select
                    aria-label={tr('tableRows')}
                    disabled={!editorEditable}
                    bind:value={tableRows}
                    onpointerdown={() => captureToolbarSelection(true)}
                  >
                    {#each tableDimensions as size}
                      <option value={size}>{size}</option>
                    {/each}
                  </select>
                </label>
                <label>
                  {tr('tableColumns')}
                  <select
                    aria-label={tr('tableColumns')}
                    disabled={!editorEditable}
                    bind:value={tableColumns}
                    onpointerdown={() => captureToolbarSelection(true)}
                  >
                    {#each tableDimensions as size}
                      <option value={size}>{size}</option>
                    {/each}
                  </select>
                </label>
                <button disabled={!editorEditable} type="button" onclick={insertTable}>{tr('insertTable')}</button>
                <button disabled={!editorEditable} type="button" onclick={insertImageWithDialog}>{tr('insertImage')}</button>
              </div>
            </section>

            <section class="object-card" aria-label={tr('selectedTable')}>
              <div class="object-card-heading">
                <h3>{tr('selectedTable')}</h3>
                {#if activeFormatting.table}
                  <span>{activeFormatting.table.rows} x {activeFormatting.table.columns}</span>
                {/if}
              </div>
              {#if activeFormatting.table}
                <div class="object-action-grid">
                  <button disabled={!editorEditable || !activeFormatting.table.canAddRow} type="button" onclick={() => editTable('add_row_above')}>
                    {tr('addRowAbove')}
                  </button>
                  <button disabled={!editorEditable || !activeFormatting.table.canAddRow} type="button" onclick={() => editTable('add_row_below')}>
                    {tr('addRowBelow')}
                  </button>
                  <button disabled={!editorEditable || !activeFormatting.table.canAddColumn} type="button" onclick={() => editTable('add_column_left')}>
                    {tr('addColumnLeft')}
                  </button>
                  <button disabled={!editorEditable || !activeFormatting.table.canAddColumn} type="button" onclick={() => editTable('add_column_right')}>
                    {tr('addColumnRight')}
                  </button>
                  <button disabled={!editorEditable || !activeFormatting.table.canDeleteRow} type="button" onclick={() => editTable('delete_row')}>
                    {tr('deleteRow')}
                  </button>
                  <button disabled={!editorEditable || !activeFormatting.table.canDeleteColumn} type="button" onclick={() => editTable('delete_column')}>
                    {tr('deleteColumn')}
                  </button>
                </div>
                <button class="object-danger-button" disabled={!editorEditable || !activeFormatting.table.canDeleteTable} type="button" onclick={() => editTable('delete_table')}>
                  {tr('deleteTable')}
                </button>
                <label class="object-range-field">
                  <span>{tr('tableColumnWidth')}</span>
                  <input
                    disabled={!editorEditable || activeFormatting.table.columns <= 1}
                    min={activeFormatting.table.column.minPercent}
                    max={activeFormatting.table.column.maxPercent}
                    step="1"
                    type="range"
                    bind:value={tableColumnWidthPercent}
                    onpointerdown={() => captureToolbarSelection(true)}
                    onchange={(event) => setTableColumnWidth(Number(event.currentTarget.value))}
                  />
                  <input
                    disabled={!editorEditable || activeFormatting.table.columns <= 1}
                    min={activeFormatting.table.column.minPercent}
                    max={activeFormatting.table.column.maxPercent}
                    step="1"
                    type="number"
                    bind:value={tableColumnWidthPercent}
                    onpointerdown={() => captureToolbarSelection(true)}
                    onchange={(event) => setTableColumnWidth(Number(event.currentTarget.value))}
                  />
                </label>
                <div class="object-field-group">
                  <span>{tr('tableCellBackground')}</span>
                  <div class="object-swatch-row" role="group" aria-label={tr('tableCellBackground')}>
                    {#each tableCellBackgrounds as background}
                      <button
                        aria-label={tr(background.labelKey)}
                        aria-pressed={tableCellBackground === background.id}
                        class:active-swatch={tableCellBackground === background.id}
                        type="button"
                        onclick={() => setTableCellBackground(background.id)}
                      >
                        <span
                          class:empty-swatch={background.id === 'none'}
                          style={background.id === 'none' ? '' : `background-color: ${background.id};`}
                        ></span>
                      </button>
                    {/each}
                  </div>
                </div>
                <div class="object-field-group">
                  <span>{tr('tableCellAlignment')}</span>
                  <div class="object-segment-row" role="group" aria-label={tr('tableCellAlignment')}>
                    {#each tableCellAlignments as alignment}
                      <button
                        aria-pressed={tableCellAlignment === alignment.id}
                        class:active-filter={tableCellAlignment === alignment.id}
                        type="button"
                        onclick={() => setTableCellAlignment(alignment.id)}
                      >
                        {tr(alignment.labelKey)}
                      </button>
                    {/each}
                  </div>
                </div>
                <div class="object-segment-row" role="group" aria-label={tr('tableCellBorder')}>
                  <button
                    aria-pressed={tableCellBorder === 'visible'}
                    class:active-filter={tableCellBorder === 'visible'}
                    type="button"
                    onclick={() => setTableCellBorder('visible')}
                  >
                    {tr('tableCellBorderVisible')}
                  </button>
                  <button
                    aria-pressed={tableCellBorder === 'hidden'}
                    class:active-filter={tableCellBorder === 'hidden'}
                    type="button"
                    onclick={() => setTableCellBorder('hidden')}
                  >
                    {tr('tableCellBorderHidden')}
                  </button>
                </div>
              {:else}
                <p class="empty-sidebar-note">{tr('noTableSelected')}</p>
              {/if}
            </section>

            <section class="object-card" aria-label={tr('selectedImage')}>
              <div class="object-card-heading">
                <h3>{tr('selectedImage')}</h3>
                {#if activeFormatting.image}
                  <span>{imageScalePercent}%</span>
                {/if}
              </div>
              {#if activeFormatting.image}
                <label class="object-text-field">
                  {tr('imageAltText')}
                  <input
                    disabled={!editorEditable}
                    bind:value={imageAltText}
                    onpointerdown={() => captureToolbarSelection(true)}
                    onchange={() => applyImageAttrs({ altText: imageAltText })}
                    type="text"
                  />
                </label>
                <label class="object-text-field">
                  {tr('imageCaption')}
                  <input
                    disabled={!editorEditable}
                    bind:value={imageCaption}
                    onpointerdown={() => captureToolbarSelection(true)}
                    onchange={() => applyImageAttrs({ caption: imageCaption })}
                    type="text"
                  />
                </label>
                <div class="object-field-group">
                  <span>{tr('imageAlignment')}</span>
                  <div class="object-segment-row" role="group" aria-label={tr('imageAlignment')}>
                    {#each imageAlignments as alignment}
                      <button
                        aria-pressed={imageAlignment === alignment.id}
                        class:active-filter={imageAlignment === alignment.id}
                        type="button"
                        onclick={() => setImageAlignment(alignment.id)}
                      >
                        {alignment.label}
                      </button>
                    {/each}
                  </div>
                </div>
                <label class="object-range-field">
                  <span>{tr('imageScale')}</span>
                  <input
                    disabled={!editorEditable}
                    min="25"
                    max="200"
                    step="5"
                    type="range"
                    bind:value={imageScalePercent}
                    onpointerdown={() => captureToolbarSelection(true)}
                    onchange={(event) => setImageScale(Number(event.currentTarget.value))}
                  />
                  <input
                    disabled={!editorEditable}
                    min="25"
                    max="200"
                    type="number"
                    value={imageScalePercent}
                    onpointerdown={() => captureToolbarSelection(true)}
                    onchange={(event) => setImageScale(event.currentTarget.valueAsNumber)}
                  />
                </label>
              {:else}
                <p class="empty-sidebar-note">{tr('noImageSelected')}</p>
              {/if}
            </section>
          </section>
        {/if}

        {#if reviewPanelOpen || commentsPanelOpen || notesPanelOpen}
          <section class="review-dashboard" aria-label={tr('reviewSummary')}>
            <div class="review-summary-grid">
              <button
                class:active-review-summary={reviewPanelOpen}
                type="button"
                onclick={() => (reviewPanelOpen = !reviewPanelOpen)}
              >
                <span>{tr('trackedChanges')}</span>
                <strong>{trackedChangeCount}</strong>
                <small>{trackChangesRecording ? tr('recording') : tr('notRecording')}</small>
              </button>
              <button
                class:active-review-summary={commentsPanelOpen}
                type="button"
                onclick={() => (commentsPanelOpen = !commentsPanelOpen)}
              >
                <span>{tr('comments')}</span>
                <strong>{unresolvedCommentCount}/{commentThreads.length}</strong>
                <small>{tr('unresolvedComments')}</small>
              </button>
              <button
                class:active-review-summary={notesPanelOpen}
                type="button"
                onclick={() => (notesPanelOpen = !notesPanelOpen)}
              >
                <span>{tr('notes')}</span>
                <strong>{noteSummaries.length}</strong>
                <small>{tr('footnotes')} · {tr('endnotes')}</small>
              </button>
            </div>
          </section>
        {/if}

        {#if reviewPanelOpen}
          <section class="review-panel" aria-label={tr('reviewChanges')}>
            <div class="sidebar-section-heading">
              <h2>{tr('reviewChanges')}</h2>
              <span>{filteredTrackedChanges.length}/{trackedChangeCount}</span>
            </div>
            <p class="privacy-note">{tr('trackChangesPrivacyWarning')}</p>
            <div class="review-filter-row" role="group" aria-label={tr('reviewChanges')}>
              <button
                aria-pressed={reviewChangeFilter === 'all'}
                class:active-filter={reviewChangeFilter === 'all'}
                type="button"
                onclick={() => (reviewChangeFilter = 'all')}
              >
                {tr('all')}
              </button>
              <button
                aria-pressed={reviewChangeFilter === 'insertions'}
                class:active-filter={reviewChangeFilter === 'insertions'}
                type="button"
                onclick={() => (reviewChangeFilter = 'insertions')}
              >
                {tr('insertion')}
              </button>
              <button
                aria-pressed={reviewChangeFilter === 'deletions'}
                class:active-filter={reviewChangeFilter === 'deletions'}
                type="button"
                onclick={() => (reviewChangeFilter = 'deletions')}
              >
                {tr('deletion')}
              </button>
            </div>
            <div class="review-navigator">
              <button disabled={filteredTrackedChanges.length === 0} type="button" onclick={() => navigateTrackedChange(-1)}>
                {tr('previousChange')}
              </button>
              <button disabled={filteredTrackedChanges.length === 0} type="button" onclick={() => navigateTrackedChange(1)}>
                {tr('nextChange')}
              </button>
            </div>
            <div class="review-bulk-actions">
              <button disabled={!editorEditable || trackedChangeCount === 0} type="button" onclick={acceptAllTrackedChanges}>
                {tr('acceptAll')}
              </button>
              <button disabled={!editorEditable || trackedChangeCount === 0} type="button" onclick={rejectAllTrackedChanges}>
                {tr('rejectAll')}
              </button>
            </div>
            {#if filteredTrackedChanges.length > 0}
              <ul class="changes-list">
                {#each filteredTrackedChanges as change}
                  <li class={`review-${change.kind}`} class:active-change={activeTrackedChangeId === change.id}>
                    <button class="change-jump" type="button" onclick={() => jumpToTrackedChange(change)}>
                      <span class="change-kind">{change.kind === 'insertion' ? tr('insertion') : tr('deletion')}</span>
                      <span class="change-author">{change.author || localTrackedChangeAuthor}</span>
                      {#if trackedChangeTimestamp(change)}
                        <span class="change-time">{trackedChangeTimestamp(change)}</span>
                      {/if}
                      <span class="change-text">{trackedChangePreview(change)}</span>
                    </button>
                    <div class="change-actions">
                      <button disabled={!editorEditable} type="button" onclick={() => acceptTrackedChange(change)}>{tr('accept')}</button>
                      <button disabled={!editorEditable} type="button" onclick={() => rejectTrackedChange(change)}>{tr('reject')}</button>
                    </div>
                  </li>
                {/each}
              </ul>
            {:else}
              <p class="empty-sidebar-note">{tr('noTrackedChanges')}</p>
            {/if}
          </section>
        {/if}

        {#if commentsPanelOpen}
          <section class="comments-panel" aria-label={tr('comments')}>
            <div class="sidebar-section-heading">
              <h2>{tr('comments')}</h2>
              <span>{filteredCommentThreads.length}/{commentThreads.length}</span>
            </div>
            <div class="review-filter-row" role="group" aria-label={tr('comments')}>
              <button
                aria-pressed={commentFilter === 'unresolved'}
                class:active-filter={commentFilter === 'unresolved'}
                type="button"
                onclick={() => (commentFilter = 'unresolved')}
              >
                {tr('unresolved')}
              </button>
              <button
                aria-pressed={commentFilter === 'all'}
                class:active-filter={commentFilter === 'all'}
                type="button"
                onclick={() => (commentFilter = 'all')}
              >
                {tr('all')}
              </button>
              <button
                aria-pressed={commentFilter === 'resolved'}
                class:active-filter={commentFilter === 'resolved'}
                type="button"
                onclick={() => (commentFilter = 'resolved')}
              >
                {tr('resolved')}
              </button>
            </div>
            <div class="review-navigator">
              <button disabled={filteredCommentThreads.length === 0} type="button" onclick={() => navigateComment(-1)}>
                {tr('previousComment')}
              </button>
              <button disabled={filteredCommentThreads.length === 0} type="button" onclick={() => navigateComment(1)}>
                {tr('nextComment')}
              </button>
            </div>
            <div class="comment-add-box">
              <label>
                {tr('commentBody')}
                <textarea
                  bind:this={commentBodyInput}
                  bind:value={newCommentBody}
                  disabled={!editorEditable}
                  maxlength={maxCommentBodyChars}
                  rows="3"
                ></textarea>
              </label>
              <button
                disabled={!editorEditable || selectedCommentText.length === 0 || newCommentBody.trim().length === 0}
                type="button"
                onclick={addCommentToSelection}
              >
                {tr('addComment')}
              </button>
            </div>
            {#if filteredCommentThreads.length > 0}
              <ul class="comments-list">
                {#each filteredCommentThreads as comment}
                  <li class:resolved-comment={comment.resolved} class:active-comment={activeCommentId === comment.id}>
                    <button class="comment-jump" type="button" onclick={() => jumpToComment(comment)}>
                      <span class="comment-author">{comment.author || localCommentAuthor}</span>
                      {#if commentTimestamp(comment)}
                        <span class="comment-time">{commentTimestamp(comment)}</span>
                      {/if}
                      <span class="comment-body">{comment.body}</span>
                    </button>
                    <div class="comment-actions">
                      <button disabled={!editorEditable} type="button" onclick={() => setCommentResolved(comment, !comment.resolved)}>
                        {comment.resolved ? tr('reopen') : tr('resolve')}
                      </button>
                      <button disabled={!editorEditable} type="button" onclick={() => deleteComment(comment)}>{tr('deleteComment')}</button>
                    </div>
                  </li>
                {/each}
              </ul>
            {:else}
              <p class="empty-sidebar-note">{tr('noComments')}</p>
            {/if}
          </section>
        {/if}

        {#if notesPanelOpen}
          <section class="notes-panel" aria-label={tr('notes')}>
            <div class="sidebar-section-heading">
              <h2>{tr('notes')}</h2>
              <span>{noteSummaries.length}</span>
            </div>
            {#if noteSummaries.length > 0}
              <ul class="notes-list">
                {#each noteSummaries as note}
                  <li>
                    <span class="note-heading">
                      <span class="note-kind">{noteKindLabel(note)} <bdi class="note-label">[{note.label}]</bdi></span>
                      <button type="button" class="note-edit" disabled={!editorEditable}
                        aria-label={tr('editNote', { label: note.label })}
                        onclick={() => void editNote(note)}>{tr('edit')}</button>
                    </span>
                    <span class="note-body">{note.body}</span>
                  </li>
                {/each}
              </ul>
            {:else}
              <p class="empty-sidebar-note">{tr('noNotes')}</p>
            {/if}
          </section>
        {/if}

        {#if spellingPanelOpen}
          <section class="spelling-panel" aria-label={tr('languageTools')}>
            <div class="sidebar-section-heading">
              <h2>{tr('languageTools')}</h2>
              <span>{spellIssueRanges.length}</span>
            </div>
            <div class="spelling-summary-grid">
              <div>
                <span>{tr('activeDictionary')}</span>
                <strong>{visibleDictionaryLabel}</strong>
              </div>
              <div>
                <span>{tr('spellingIssues')}</span>
                <strong>{spellIssueRanges.length}</strong>
              </div>
              <div>
                <span>{tr('personalDictionary')}</span>
                <strong>{personalDictionaryWords.length}</strong>
              </div>
            </div>
            {#if lastSpellCheckWarnings.length > 0}
              <p class="privacy-note">{tr('offlineDictionaryFallback')}: {visibleDictionaryLabel}</p>
            {/if}
            <div class="spelling-panel-actions">
              <button type="button" onclick={runSpellingPanelCheck}>{tr('checkSpelling')}</button>
              <button disabled={spellIssueRanges.length === 0} type="button" onclick={clearSpellingPanel}>
                {tr('clearSpelling')}
              </button>
              <button type="button" onclick={() => selectView('settings')}>{tr('openDictionarySettings')}</button>
            </div>

            {#if activeSpellIssue}
              <article class="spell-review-card">
                <div class="spell-review-heading">
                  <span>{tr('spellingIssue')}</span>
                  <strong>{activeSpellIssue.word}</strong>
                  <small>{tr('matchCount', { current: activeSpellIssueIndex + 1, total: spellIssueRanges.length })}</small>
                </div>
                <div class="review-navigator">
                  <button disabled={spellIssueRanges.length === 0} type="button" onclick={() => navigateSpellIssue(-1)}>
                    {tr('previousIssue')}
                  </button>
                  <button disabled={spellIssueRanges.length === 0} type="button" onclick={() => navigateSpellIssue(1)}>
                    {tr('nextIssue')}
                  </button>
                </div>
                <div class="spell-suggestions" aria-label={tr('spellingSuggestions')}>
                  {#if activeSpellIssue.suggestions && activeSpellIssue.suggestions.length > 0}
                    {#each activeSpellIssue.suggestions as suggestion}
                      <button disabled={!editorEditable} type="button" onclick={() => replaceSpellIssue(suggestion, activeSpellIssue)}>
                        {suggestion}
                      </button>
                    {/each}
                  {:else}
                    <span class="spell-muted">{tr('noSuggestions')}</span>
                  {/if}
                </div>
                <div class="spell-panel-actions">
                  <button type="button" onclick={() => ignoreSpellIssueOnce(activeSpellIssue)}>{tr('ignoreOnce')}</button>
                  <button type="button" onclick={() => ignoreSpellIssueAll(activeSpellIssue)}>{tr('ignoreAll')}</button>
                  <button type="button" onclick={() => addSpellIssueToPersonalDictionary(activeSpellIssue)}>
                    {tr('addToDictionary')}
                  </button>
                </div>
              </article>
              <ul class="spell-issues-list">
                {#each spellIssueRanges as issue}
                  <li class:active-spell-issue={spellInstanceKey(issue) === activeSpellIssueKey}>
                    <button type="button" onclick={() => jumpToSpellIssue(issue)}>
                      <span>{issue.word}</span>
                      <small>{issue.suggestions?.[0] ?? tr('noSuggestions')}</small>
                    </button>
                  </li>
                {/each}
              </ul>
            {:else}
              <p class="empty-sidebar-note">{tr('statusNoSpellingIssues')}</p>
            {/if}
          </section>
        {/if}

        {#if warningsOpen && projectionWarnings.length > 0}
          <h2>{tr('projection')}</h2>
          <ul>
            {#each projectionWarnings as warning}
              <li>{warning}</li>
            {/each}
          </ul>
        {/if}
      </aside>
    {/if}

    <div
      aria-label={tr('startCenter')}
      class:hidden-view={activeView !== 'start'}
      class="start-panel"
      id="start-view"
      role="tabpanel"
      tabindex={activeView === 'start' ? 0 : -1}
    >
      <div class="start-surface">
        <section class="start-primary" aria-label={tr('documentActions')}>
          <div class="start-heading">
            <h2>{tr('newFile')}</h2>
          </div>
          <div class="start-action-grid">
            <button class="start-action primary-start-action" type="button" onclick={() => newDocument()}>
              <ToolbarIcon name="new" />
              <span>{tr('blankDocument')}</span>
            </button>
            <button class="start-action" type="button" onclick={openDocumentWithDialog}>
              <ToolbarIcon name="open" />
              <span>{tr('open')}</span>
            </button>
            {#if fileState.has_current_path || fileState.dirty || editorHasStarted}
              <button class="start-action" type="button" onclick={() => { selectView('editor'); void tick().then(() => view?.focus()); }}>
                <ToolbarIcon name="write" />
                <span>{tr('resumeDocument')}</span>
              </button>
            {/if}
          </div>
          <div class="start-document-setup" role="group" aria-label={tr('pageSetup')}>
            <div class="start-section-heading start-setup-heading">
              <h3>{tr('pageSetup')}</h3>
              <span>{currentPageFormatBadgeLabel()}</span>
            </div>
            <div class="start-setup-body">
              <span class="start-page-preview" style={startPagePreviewStyle()} aria-hidden="true">
                <span class="start-page-margin-box"></span>
                <span class="start-page-line start-page-line-title"></span>
                <span class="start-page-line"></span>
                <span class="start-page-line"></span>
              </span>
              <dl class="start-setup-metrics">
                <div>
                  <dt>{tr('pageSize')}</dt>
                  <dd>{currentPageFormatLabel}</dd>
                </div>
                <div>
                  <dt>{tr('margins')}</dt>
                  <dd>{marginSummary}</dd>
                </div>
              </dl>
            </div>
            <button class="start-setup-settings" type="button" onclick={() => selectView('settings')}>{tr('settings')}</button>
          </div>
        </section>

        <section class="start-section" aria-label={tr('recent')}>
          <div class="start-section-heading">
            <h3>{tr('recent')}</h3>
            <span>{fileState.recent_documents.length}</span>
          </div>
          {#if fileState.recent_documents.length > 0}
            <div class="start-list" role="list">
              {#each fileState.recent_documents as recent}
                <article class="start-list-item" role="listitem">
                  <span class="start-item-title">{recent.label}</span>
                  <button type="button" onclick={() => openRecentDocument(recent.token)}>{tr('openRecent')}</button>
                </article>
              {/each}
            </div>
          {:else}
            <p class="start-empty">{tr('noRecentDocuments')}</p>
          {/if}
        </section>

        <section class="start-section" aria-label={tr('recovery')}>
          <div class="start-section-heading">
            <h3>{tr('recovery')}</h3>
            <span>{fileState.recovery_documents.length}</span>
          </div>
          {#if fileState.recovery_documents.length > 0}
            <div class="start-list" role="list">
              {#each fileState.recovery_documents as recovery}
                <article class="start-list-item recovery-item" role="listitem">
                  <span class="start-item-title">{recovery.label}</span>
                  <span class="start-item-meta">
                    {[recoveryModifiedLabel(recovery), byteCountLabel(recovery.byte_len)].filter(Boolean).join(' - ')}
                  </span>
                  <div class="start-item-actions">
                    <button type="button" onclick={() => recoverDocument(recovery.token)}>{tr('recover')}</button>
                    <button type="button" onclick={() => discardRecovery(recovery.token)}>{tr('discard')}</button>
                  </div>
                </article>
              {/each}
            </div>
          {:else}
            <p class="start-empty">{tr('noRecoveryDrafts')}</p>
          {/if}
        </section>

        <section class="start-section start-templates" aria-label={tr('templateGallery')}>
          <div class="start-section-heading">
            <h3>{tr('templateGallery')}</h3>
            <span>{templates.length}</span>
          </div>
          <details class="template-library">
            <summary>{tr('manageTemplates')}</summary>
            <div class="tool-group template-tools" role="group" aria-label={tr('templates')}>
              <select aria-label={tr('templates')} bind:value={selectedTemplateId}>
                {#each templates as template}
                  <option value={template.id}>{template.name}</option>
                {/each}
              </select>
              <button type="button" onclick={() => newDocumentFromTemplate()}>{tr('useTemplate')}</button>
              <input
                aria-label={tr('templateName')}
                bind:value={userTemplateName}
                maxlength="64"
                placeholder={tr('templateName')}
                type="text"
              />
              <button disabled={!canSaveUserTemplate} type="button" onclick={saveCurrentDocumentAsTemplate}>{tr('saveTemplate')}</button>
              <button disabled={!selectedTemplate?.deletable} type="button" onclick={deleteSelectedUserTemplate}>{tr('deleteTemplate')}</button>
              {#if selectedTemplate}
                <span class="template-detail">{selectedTemplate.source} - {selectedTemplate.description}</span>
              {/if}
            </div>
          </details>
          <div class="template-gallery" role="list">
            {#each templateCards as card (card.template.id)}
              <article
                class:active-template-card={selectedTemplateId === card.template.id}
                class={`template-card template-kind-${card.metadata.previewKind} template-tone-${card.metadata.tone}`}
                role="listitem"
              >
                <button type="button" onclick={() => newDocumentFromTemplate(card.template.id)}>
                  <span class="template-preview" aria-hidden="true">
                    <span class="template-preview-paper">
                      <span class="template-preview-title" style={`--line-width: ${card.metadata.titleWidthPercent}%`}></span>
                      <span class="template-preview-lines">
                        {#each card.metadata.lineWidthsPercent as lineWidth}
                          <span style={`--line-width: ${lineWidth}%`}></span>
                        {/each}
                      </span>
                      {#if card.metadata.previewKind === 'invoice' || card.metadata.previewKind === 'table'}
                        <span class="template-preview-table">
                          <span></span>
                          <span></span>
                          <span></span>
                          <span></span>
                        </span>
                      {:else if card.metadata.previewKind === 'resume'}
                        <span class="template-preview-resume">
                          <span></span>
                          <span></span>
                          <span></span>
                        </span>
                      {:else if card.metadata.previewKind === 'flyer'}
                        <span class="template-preview-callout"></span>
                      {:else if card.metadata.previewKind === 'minutes' || card.metadata.previewKind === 'memo'}
                        <span class="template-preview-checks">
                          <span></span>
                          <span></span>
                        </span>
                      {/if}
                    </span>
                  </span>
                  <span class="template-card-body">
                    <strong>{card.template.name}</strong>
                    <span>{card.template.source}</span>
                    <small>{card.template.description}</small>
                  </span>
                </button>
              </article>
            {/each}
          </div>
        </section>
      </div>
    </div>

    <div
      aria-label={tr('editor')}
      class:editor-view-draft={editorViewMode === 'draft'}
      class:editor-view-page-layout={editorViewMode === 'page-layout'}
      class:hidden-view={activeView !== 'editor'}
      class:zoom-fit={zoomChoice === 'fit-width'}
      class:zoom-fixed={zoomChoice !== 'fit-width'}
      class="editor-panel"
      id="editor-view"
      oncontextmenu={handleEditorContextMenu}
      role="tabpanel"
      tabindex={activeView === 'editor' ? 0 : -1}
    >
      <div
        use:observeViewportWidth
        class:rulers-enabled={showRulers}
        class="editor-viewport"
        style={editorSurfaceStyle}
      >
        <div class:rulers-enabled={showRulers} class="editor-surface">
          {#if showRulers}
            <div class="ruler ruler-top" aria-hidden="true"><span></span></div>
            <div class="ruler ruler-left" aria-hidden="true"><span></span></div>
          {/if}
          <div
            bind:this={editorHost}
            use:contentsNavigation
            class:empty-document={editorEditable && !editorHasStarted && editorIsEmpty}
            class="editor-host"
            style:--page-break-label={JSON.stringify(tr('pageBreak'))}
            data-placeholder={tr('startWriting')}
          ></div>
        </div>
      </div>
      {#if spellPopover}
        <div
          aria-label={tr('spelling')}
          class="spell-popover"
          role="dialog"
          style={`left: ${spellPopover.x}px; top: ${spellPopover.y}px;`}
        >
          <div class="spell-popover-title">{spellPopover.issue.word}</div>
          {#if spellPopover.issue.suggestions && spellPopover.issue.suggestions.length > 0}
            {#each spellPopover.issue.suggestions as suggestion}
              <button disabled={!editorEditable} type="button" onclick={() => replaceSpellIssue(suggestion)}>{suggestion}</button>
            {/each}
          {:else}
            <span class="spell-muted">{tr('noSuggestions')}</span>
          {/if}
          <div class="spell-actions">
            <button type="button" onclick={() => ignoreSpellIssueOnce()}>{tr('ignoreOnce')}</button>
            <button type="button" onclick={() => ignoreSpellIssueAll()}>{tr('ignoreAll')}</button>
            <button type="button" onclick={() => addSpellIssueToPersonalDictionary()}>{tr('addToDictionary')}</button>
          </div>
        </div>
      {/if}
    </div>

    {#if showContextInspector}
      <aside class="context-inspector" aria-label={tr('properties')}>
        <header class="context-inspector-header">
          <span>{tr('properties')}</span>
          <h2>{contextInspectorTitle}</h2>
        </header>

        <section class="property-section" aria-label={tr('textFormatting')}>
          <h3>{tr('textFormatting')}</h3>
          <div class="property-button-row" role="group" aria-label={tr('textFormatting')}>
            <button
              aria-label={tr('bold')}
              aria-pressed={activeFormatting.marks.bold}
              class:active-format={activeFormatting.marks.bold}
              class="format-button strong"
              disabled={!editorEditable}
              onpointerdown={(event) => runToolbarPointerCommand(event, () => applyInlineMark('bold', tr('bold')))}
              onmousedown={(event) => runToolbarMouseCommand(event, () => applyInlineMark('bold', tr('bold')))}
              title={shortcutTitle(tr('bold'), 'bold')}
              type="button"
              onclick={(event) => runToolbarKeyboardCommand(event, () => applyInlineMark('bold', tr('bold')))}
            >
              B
            </button>
            <button
              aria-label={tr('italic')}
              aria-pressed={activeFormatting.marks.italic}
              class:active-format={activeFormatting.marks.italic}
              class="format-button italic"
              disabled={!editorEditable}
              onpointerdown={(event) => runToolbarPointerCommand(event, () => applyInlineMark('italic', tr('italic')))}
              onmousedown={(event) => runToolbarMouseCommand(event, () => applyInlineMark('italic', tr('italic')))}
              title={shortcutTitle(tr('italic'), 'italic')}
              type="button"
              onclick={(event) => runToolbarKeyboardCommand(event, () => applyInlineMark('italic', tr('italic')))}
            >
              I
            </button>
            <button
              aria-label={tr('underline')}
              aria-pressed={activeFormatting.marks.underline}
              class:active-format={activeFormatting.marks.underline}
              class="format-button underline"
              disabled={!editorEditable}
              onpointerdown={(event) => runToolbarPointerCommand(event, () => applyInlineMark('underline', tr('underline')))}
              onmousedown={(event) => runToolbarMouseCommand(event, () => applyInlineMark('underline', tr('underline')))}
              title={shortcutTitle(tr('underline'), 'underline')}
              type="button"
              onclick={(event) => runToolbarKeyboardCommand(event, () => applyInlineMark('underline', tr('underline')))}
            >
              U
            </button>
            <button
              aria-label={tr('strikethrough')}
              aria-pressed={activeFormatting.marks.strikethrough}
              class:active-format={activeFormatting.marks.strikethrough}
              class="format-button strike"
              disabled={!editorEditable}
              onpointerdown={(event) => runToolbarPointerCommand(event, () => applyInlineMark('strikethrough', tr('strikethrough')))}
              onmousedown={(event) => runToolbarMouseCommand(event, () => applyInlineMark('strikethrough', tr('strikethrough')))}
              title={tr('strikethrough')}
              type="button"
              onclick={(event) => runToolbarKeyboardCommand(event, () => applyInlineMark('strikethrough', tr('strikethrough')))}
            >
              S
            </button>
            <button
              aria-label={tr('superscript')}
              aria-pressed={activeFormatting.marks.superscript}
              class:active-format={activeFormatting.marks.superscript}
              class="format-button script"
              disabled={!editorEditable}
              onpointerdown={(event) => runToolbarPointerCommand(event, () => applyInlineMark('superscript', tr('superscript')))}
              onmousedown={(event) => runToolbarMouseCommand(event, () => applyInlineMark('superscript', tr('superscript')))}
              title={tr('superscript')}
              type="button"
              onclick={(event) => runToolbarKeyboardCommand(event, () => applyInlineMark('superscript', tr('superscript')))}
            >
              x<sup>2</sup>
            </button>
            <button
              aria-label={tr('subscript')}
              aria-pressed={activeFormatting.marks.subscript}
              class:active-format={activeFormatting.marks.subscript}
              class="format-button script"
              disabled={!editorEditable}
              onpointerdown={(event) => runToolbarPointerCommand(event, () => applyInlineMark('subscript', tr('subscript')))}
              onmousedown={(event) => runToolbarMouseCommand(event, () => applyInlineMark('subscript', tr('subscript')))}
              title={tr('subscript')}
              type="button"
              onclick={(event) => runToolbarKeyboardCommand(event, () => applyInlineMark('subscript', tr('subscript')))}
            >
              x<sub>2</sub>
            </button>
          </div>

          <div class="property-grid">
            <label>
              {tr('styles')}
              <select
                aria-label={tr('styles')}
                disabled={!editorEditable}
                bind:value={selectedStyleId}
                onpointerdown={() => captureToolbarSelection(true)}
                onchange={(event) => applyParagraphStyle(event.currentTarget.value)}
              >
                {#each paragraphStyles as style}
                  <option value={style.id}>{style.label}</option>
                {/each}
              </select>
            </label>
            <label>
              {tr('fontFamily')}
              <select
                aria-label={tr('fontFamily')}
                disabled={!editorEditable}
                bind:value={selectedFontFamily}
                onpointerdown={() => captureToolbarSelection(true)}
                onchange={(event) => applyTextStyle({ fontFamily: event.currentTarget.value }, tr('fontFamily'))}
              >
                {#each fontFamilies as font}
                  <option value={font.id}>{font.label}</option>
                {/each}
              </select>
            </label>
            <label>
              {tr('fontSize')}
              <select
                aria-label={tr('fontSize')}
                disabled={!editorEditable}
                bind:value={selectedFontSize}
                onpointerdown={() => captureToolbarSelection(true)}
                onchange={(event) => applyTextStyle({ fontSizePt: Number(event.currentTarget.value) }, tr('fontSize'))}
              >
                {#each fontSizes as size}
                  <option value={size}>{size} pt</option>
                {/each}
              </select>
            </label>
            <label class="property-color-field">
              {tr('textColor')}
              <input
                aria-label={tr('textColor')}
                disabled={!editorEditable}
                bind:value={selectedTextColor}
                onpointerdown={() => captureToolbarSelection(true)}
                onchange={(event) => applyTextStyle({ textColor: event.currentTarget.value }, tr('textColor'))}
                type="color"
              />
            </label>
            <label class="property-color-field">
              {tr('highlightColor')}
              <input
                aria-label={tr('highlightColor')}
                disabled={!editorEditable}
                bind:value={selectedHighlightColor}
                onpointerdown={() => captureToolbarSelection(true)}
                onchange={(event) => applyTextStyle({ highlightColor: event.currentTarget.value }, tr('highlightColor'))}
                type="color"
              />
            </label>
          </div>
        </section>

        <section class="property-section" aria-label={tr('paragraphControls')}>
          <h3>{tr('paragraphControls')}</h3>
          <div class="property-button-row" role="group" aria-label={tr('blockFormatting')}>
            <button disabled={!editorEditable} type="button" onclick={() => runToolbarCommand(applyParagraph)}>
              {tr('paragraph')}
            </button>
            <button disabled={!editorEditable} type="button" onclick={() => runToolbarCommand(() => applyHeading(1))}>
              {tr('heading1')}
            </button>
            <button disabled={!editorEditable} type="button" onclick={() => runToolbarCommand(() => applyHeading(2))}>
              {tr('heading2')}
            </button>
            <button disabled={!editorEditable} type="button" onclick={() => runToolbarCommand(() => applyHeading(3))}>
              {tr('heading3')}
            </button>
          </div>
          <div class="property-button-row" role="group" aria-label={tr('paragraphControls')}>
            <button
              aria-pressed={activeFormatting.paragraphFormat.align === 'left'}
              class:active-format={activeFormatting.paragraphFormat.align === 'left'}
              disabled={!editorEditable}
              title={tr('alignLeft')}
              type="button"
              onclick={() => runToolbarCommand(() => applyParagraphFormat({ align: 'left' }, tr('alignLeft')))}
            >
              L
            </button>
            <button
              aria-pressed={activeFormatting.paragraphFormat.align === 'center'}
              class:active-format={activeFormatting.paragraphFormat.align === 'center'}
              disabled={!editorEditable}
              title={tr('alignCenter')}
              type="button"
              onclick={() => runToolbarCommand(() => applyParagraphFormat({ align: 'center' }, tr('alignCenter')))}
            >
              C
            </button>
            <button
              aria-pressed={activeFormatting.paragraphFormat.align === 'right'}
              class:active-format={activeFormatting.paragraphFormat.align === 'right'}
              disabled={!editorEditable}
              title={tr('alignRight')}
              type="button"
              onclick={() => runToolbarCommand(() => applyParagraphFormat({ align: 'right' }, tr('alignRight')))}
            >
              R
            </button>
            <button
              aria-pressed={activeFormatting.paragraphFormat.align === 'justify'}
              class:active-format={activeFormatting.paragraphFormat.align === 'justify'}
              disabled={!editorEditable}
              title={tr('alignJustify')}
              type="button"
              onclick={() => runToolbarCommand(() => applyParagraphFormat({ align: 'justify' }, tr('alignJustify')))}
            >
              J
            </button>
          </div>
          <div class="property-grid">
            <label>
              {tr('lineSpacing')}
              <select
                aria-label={tr('lineSpacing')}
                disabled={!editorEditable}
                bind:value={selectedLineSpacing}
                onpointerdown={() => captureToolbarSelection(true)}
                onchange={(event) => applyParagraphFormat({ lineSpacing: Number(event.currentTarget.value) }, tr('lineSpacing'))}
              >
                {#each lineSpacings as lineSpacing}
                  <option value={lineSpacing.id}>{lineSpacing.label}</option>
                {/each}
              </select>
            </label>
            <label>
              {tr('before')}
              <input
                disabled={!editorEditable}
                min="0"
                max="50"
                type="number"
                value={spacingBefore}
                onpointerdown={() => captureToolbarSelection(true)}
                onchange={(event) => setSpacingField('spacingBefore', event.currentTarget.valueAsNumber)}
              />
            </label>
            <label>
              {tr('after')}
              <input
                disabled={!editorEditable}
                min="0"
                max="50"
                type="number"
                value={spacingAfter}
                onpointerdown={() => captureToolbarSelection(true)}
                onchange={(event) => setSpacingField('spacingAfter', event.currentTarget.valueAsNumber)}
              />
            </label>
            <label>
              {tr('firstLine')}
              <input
                disabled={!editorEditable}
                min="-50"
                max="50"
                type="number"
                value={firstLineIndent}
                onpointerdown={() => captureToolbarSelection(true)}
                onchange={(event) => setSpacingField('firstLineIndent', event.currentTarget.valueAsNumber)}
              />
            </label>
          </div>
        </section>

        {#if activeFormatting.table}
          <section class="property-section" aria-label={tr('tables')}>
            <h3>{tr('tables')}</h3>
            <div class="property-grid">
              <label>
                {tr('tableColumnWidth')}
                <input
                  disabled={!editorEditable || activeFormatting.table.columns <= 1}
                  min={activeFormatting.table.column.minPercent}
                  max={activeFormatting.table.column.maxPercent}
                  step="1"
                  type="range"
                  bind:value={tableColumnWidthPercent}
                  onpointerdown={() => captureToolbarSelection(true)}
                  onchange={(event) => setTableColumnWidth(Number(event.currentTarget.value))}
                />
              </label>
              <label>
                {tr('tableCellBackground')}
                <select
                  aria-label={tr('tableCellBackground')}
                  disabled={!editorEditable}
                  bind:value={tableCellBackground}
                  onpointerdown={() => captureToolbarSelection(true)}
                  onchange={(event) => setTableCellBackground(event.currentTarget.value)}
                >
                  {#each tableCellBackgrounds as background}
                    <option value={background.id}>{tr(background.labelKey)}</option>
                  {/each}
                </select>
              </label>
              <label>
                {tr('tableCellAlignment')}
                <select
                  aria-label={tr('tableCellAlignment')}
                  disabled={!editorEditable}
                  bind:value={tableCellAlignment}
                  onpointerdown={() => captureToolbarSelection(true)}
                  onchange={(event) => setTableCellAlignment(event.currentTarget.value)}
                >
                  {#each tableCellAlignments as alignment}
                    <option value={alignment.id}>{tr(alignment.labelKey)}</option>
                  {/each}
                </select>
              </label>
              <label>
                {tr('tableCellBorder')}
                <select
                  aria-label={tr('tableCellBorder')}
                  disabled={!editorEditable}
                  bind:value={tableCellBorder}
                  onpointerdown={() => captureToolbarSelection(true)}
                  onchange={(event) => setTableCellBorder(event.currentTarget.value)}
                >
                  <option value="visible">{tr('tableCellBorderVisible')}</option>
                  <option value="hidden">{tr('tableCellBorderHidden')}</option>
                </select>
              </label>
            </div>
          </section>
        {/if}

        {#if activeFormatting.image}
          <section class="property-section" aria-label={tr('imageControls')}>
            <h3>{tr('imageControls')}</h3>
            <div class="property-grid">
              <label>
                {tr('imageAltText')}
                <input
                  disabled={!editorEditable}
                  bind:value={imageAltText}
                  onpointerdown={() => captureToolbarSelection(true)}
                  onchange={() => applyImageAttrs({ altText: imageAltText })}
                  type="text"
                />
              </label>
              <label>
                {tr('imageCaption')}
                <input
                  disabled={!editorEditable}
                  bind:value={imageCaption}
                  onpointerdown={() => captureToolbarSelection(true)}
                  onchange={() => applyImageAttrs({ caption: imageCaption })}
                  type="text"
                />
              </label>
              <label>
                {tr('imageAlignment')}
                <select
                  aria-label={tr('imageAlignment')}
                  disabled={!editorEditable}
                  bind:value={imageAlignment}
                  onpointerdown={() => captureToolbarSelection(true)}
                  onchange={(event) => setImageAlignment(event.currentTarget.value)}
                >
                  {#each imageAlignments as alignment}
                    <option value={alignment.id}>{alignment.label}</option>
                  {/each}
                </select>
              </label>
              <label>
                {tr('imageScale')}
                <input
                  disabled={!editorEditable}
                  min="25"
                  max="200"
                  step="5"
                  type="range"
                  bind:value={imageScalePercent}
                  onpointerdown={() => captureToolbarSelection(true)}
                  onchange={(event) => setImageScale(Number(event.currentTarget.value))}
                />
              </label>
            </div>
          </section>
        {/if}

        <section class="property-section" aria-label={tr('documentFormat')}>
          <h3>{tr('documentFormat')}</h3>
          <dl class="property-metrics">
            <div>
              <dt>{tr('pageSize')}</dt>
              <dd>{pageFormats.find((format) => format.id === currentPageFormatId())?.label ?? tr('custom')}</dd>
            </div>
            <div>
              <dt>{tr('words')}</dt>
              <dd>{expandedStats.wordCount}</dd>
            </div>
            <div>
              <dt>{tr('estimatedPages')}</dt>
              <dd>{expandedStats.estimatedPageCount}</dd>
            </div>
          </dl>
          <button type="button" onclick={() => selectView('settings')}>{tr('settings')}</button>
        </section>
      </aside>
    {/if}

    <div
      aria-label={tr('settings')}
      class:hidden-view={activeView !== 'settings'}
      class="panel-view"
      id="settings-view"
      role="tabpanel"
    >
      <div class="form-surface">
        <h2>{tr('settings')}</h2>

        <section class="settings-group" aria-labelledby="page-settings-heading">
          <h3 id="page-settings-heading">{tr('page')}</h3>
          <div class="page-setup">
            <div class="settings-preset-section page-format-field">
              <div class="settings-preset-heading">
                <span>{tr('pageSize')}</span>
                <strong>{currentPageFormatLabel}</strong>
              </div>
              <div class="page-format-preset-grid" role="group" aria-label={tr('pageSize')}>
                {#each pageFormats as format}
                  <button
                    aria-pressed={currentPageFormatId() === format.id}
                    class:active-preset={currentPageFormatId() === format.id}
                    class="page-format-preset"
                    type="button"
                    disabled={!editorEditable}
                    onclick={() => updatePageFormat(format.id)}
                  >
                    <span class="preset-page-icon" style={pageFormatPreviewStyle(format)} aria-hidden="true">
                      <span></span>
                    </span>
                    <span class="preset-card-copy">
                      <strong>{pageFormatName(format)}</strong>
                      <small>{pageFormatDimensions(format)}</small>
                    </span>
                  </button>
                {/each}
              </div>
            </div>
            <div class="settings-preset-section page-format-field">
              <div class="settings-preset-heading">
                <span>{tr('marginPresets')}</span>
                <strong>{currentMarginPresetLabel()}</strong>
              </div>
              <div class="margin-preset-grid" role="group" aria-label={tr('marginPresets')}>
                {#each marginPresets as preset}
                  <button
                    aria-pressed={currentMarginPresetId() === preset.id}
                    class:active-preset={currentMarginPresetId() === preset.id}
                    class="margin-preset"
                    type="button"
                    disabled={!editorEditable}
                    onclick={() => updatePageMarginsPreset(preset.id)}
                  >
                    <span class={`margin-preset-icon margin-preset-${preset.id}`} aria-hidden="true">
                      <span></span>
                    </span>
                    <span class="preset-card-copy">
                      <strong>{tr(preset.labelKey)}</strong>
                      <small>
                        {preset.margins.margin_top_mm}/{preset.margins.margin_right_mm}/{preset.margins.margin_bottom_mm}/{preset.margins.margin_left_mm} mm
                      </small>
                    </span>
                  </button>
                {/each}
              </div>
            </div>
            <label>
              {tr('width')}
              <input
                min="50"
                max="500"
                type="number"
                disabled={!editorEditable}
                value={pageSetup.width_mm}
                oninput={(event) => updatePageSetupField('width_mm', event.currentTarget.valueAsNumber)}
              />
            </label>
            <label>
              {tr('height')}
              <input
                min="50"
                max="500"
                type="number"
                disabled={!editorEditable}
                value={pageSetup.height_mm}
                oninput={(event) => updatePageSetupField('height_mm', event.currentTarget.valueAsNumber)}
              />
            </label>
            <label>
              {tr('top')}
              <input
                min="0"
                max="100"
                type="number"
                disabled={!editorEditable}
                value={pageSetup.margin_top_mm}
                oninput={(event) => updatePageSetupField('margin_top_mm', event.currentTarget.valueAsNumber)}
              />
            </label>
            <label>
              {tr('right')}
              <input
                min="0"
                max="100"
                type="number"
                disabled={!editorEditable}
                value={pageSetup.margin_right_mm}
                oninput={(event) => updatePageSetupField('margin_right_mm', event.currentTarget.valueAsNumber)}
              />
            </label>
            <label>
              {tr('bottom')}
              <input
                min="0"
                max="100"
                type="number"
                disabled={!editorEditable}
                value={pageSetup.margin_bottom_mm}
                oninput={(event) => updatePageSetupField('margin_bottom_mm', event.currentTarget.valueAsNumber)}
              />
            </label>
            <label>
              {tr('left')}
              <input
                min="0"
                max="100"
                type="number"
                disabled={!editorEditable}
                value={pageSetup.margin_left_mm}
                oninput={(event) => updatePageSetupField('margin_left_mm', event.currentTarget.valueAsNumber)}
              />
            </label>
            <button disabled={!editorEditable} type="button" onclick={applyPageSetup}>{tr('applyPage')}</button>
          </div>
        </section>

        <section class="settings-group" aria-labelledby="page-regions-heading">
          <h3 id="page-regions-heading">{tr('headersFooters')}</h3>
          <div class="page-region-options">
            <label class="check-row">
              <input bind:checked={pageRegionDraft.differentFirstPage} disabled={!editorEditable || pageRegionsReadOnly()} type="checkbox" />
              {tr('differentFirstPage')}
            </label>
            <label class="check-row">
              <input id="different-even-pages" bind:checked={pageRegionDraft.differentEvenPages} disabled={!editorEditable || pageRegionsReadOnly()} type="checkbox" />
              {tr('differentEvenPages')}
            </label>
            <label class="page-region-date-format">
              {tr('dateFieldFormat')}
              <select id="page-region-date-format" bind:value={datePageField} disabled={!editorEditable || pageRegionsReadOnly()}>
                <option value="date">{tr('dateFieldDefault')}</option>
                {#each formattedDateFields as { field, pattern } (field)}
                  <option value={field} dir="ltr">{pattern}</option>
                {/each}
              </select>
            </label>
          </div>
          <div class="page-regions-grid page-region-editor-grid">
            {#each pageRegionKinds as region (region)}
              {#if (!region.startsWith('first_') || pageRegionDraft.differentFirstPage) &&
                (!region.startsWith('even_') || pageRegionDraft.differentEvenPages)}
                {@const labels = pageRegionLabels[region]}
                <div class="page-region-editor">
                  <label>
                    {tr(labels.text)}
                    <textarea
                      id={labels.id}
                      bind:value={pageRegionDraft.text[region]}
                      disabled={!editorEditable || pageRegionsReadOnly()}
                      rows="2"
                    ></textarea>
                  </label>
                  <div class="field-button-row" role="group" aria-label={tr(labels.fields)}>
                    <button disabled={!editorEditable || pageRegionsReadOnly()} type="button" onclick={() => insertPageFieldToken(region, 'page_number')}>{tr('pageNumber')}</button>
                    <button disabled={!editorEditable || pageRegionsReadOnly()} type="button" onclick={() => insertPageFieldToken(region, 'page_count')}>{tr('pageCount')}</button>
                    <button disabled={!editorEditable || pageRegionsReadOnly()} type="button" onclick={() => insertPageFieldToken(region, datePageField)}>{tr('dateField')}</button>
                  </div>
                </div>
              {/if}
            {/each}
          </div>
          <button disabled={!editorEditable || pageRegionsReadOnly()} type="button" onclick={applyPageRegions}>{tr('applyHeadersFooters')}</button>
        </section>

        <section class="settings-group" aria-labelledby="dictionary-manager-heading">
          <div class="field-button-row">
            <h3 id="dictionary-manager-heading">{tr('dictionaryManager')}</h3>
            <button type="button" onclick={refreshDictionaries}>{tr('dictionaryRefresh')}</button>
          </div>

          <label>
            {tr('activeDictionary')}
            <select bind:value={settings.language_tag} onchange={handleDictionarySelectionChanged}>
              {#if !selectedDictionary && settings.language_tag.trim().length > 0}
                <option value={settings.language_tag}>
                  {tr('dictionaryUnavailableOption', { languageTag: settings.language_tag })}
                </option>
              {/if}
              {#each dictionaries as dictionary}
                <option value={dictionary.language_tag}>
                  {dictionary.display_name}{dictionary.user ? ` (${tr('userDictionarySuffix')})` : ''}
                </option>
              {/each}
            </select>
          </label>

          <p class="compact muted">{tr('dictionaryOfflineState')}</p>

          {#if !selectedDictionary}
            <p class="compact">{tr('dictionaryUnavailable')}</p>
          {/if}

          <div class="personal-dictionary-panel">
            <p class="compact"><strong>{tr('dictionaryInstallLocal')}</strong></p>
            <label>
              {tr('dictionaryLanguageTag')}
              <input bind:value={installDictionaryLanguageTag} autocomplete="off" spellcheck="false" />
            </label>
            <div class="field-button-row" role="group" aria-label={tr('dictionaryInstallLocal')}>
              <button type="button" onclick={chooseDictionaryAffFile}>{tr('dictionaryChooseAff')}</button>
              <span class="compact muted">
                {installDictionaryAffPath ? tr('dictionaryAffSelected') : tr('dictionaryAffNotSelected')}
              </span>
              <button type="button" onclick={chooseDictionaryDicFile}>{tr('dictionaryChooseDic')}</button>
              <span class="compact muted">
                {installDictionaryDicPath ? tr('dictionaryDicSelected') : tr('dictionaryDicNotSelected')}
              </span>
              <button type="button" disabled={!canInstallDictionary} onclick={installDictionary}>
                {tr('dictionaryInstall')}
              </button>
            </div>
          </div>

          <div class="personal-dictionary-panel">
            <div class="field-button-row">
              <p class="compact"><strong>{tr('personalDictionary')}</strong></p>
              <button type="button" onclick={() => refreshPersonalDictionaryWords()}>
                {tr('personalDictionaryRefresh')}
              </button>
            </div>

            {#if personalDictionaryError}
              <p class="compact">{personalDictionaryError}</p>
            {:else if personalDictionaryWords.length === 0}
              <p class="compact muted">{tr('personalDictionaryEmpty')}</p>
            {:else}
              <div class="page-regions-grid" role="list" aria-label={tr('personalDictionaryWords')}>
                {#each personalDictionaryWords as word (word)}
                  <article role="listitem">
                    <p class="compact">
                      <strong>{word}</strong>
                    </p>
                    <button
                      aria-label={`${tr('personalDictionaryRemove')} ${word}`}
                      type="button"
                      onclick={() => removePersonalDictionaryWord(word)}
                    >
                      {tr('personalDictionaryRemove')}
                    </button>
                  </article>
                {/each}
              </div>
            {/if}
          </div>

          <div class="page-regions-grid" role="list" aria-label={tr('installedDictionaries')}>
            {#if dictionaries.length === 0}
              <article role="listitem">
                <p class="compact muted">{tr('dictionaryNoneInstalled')}</p>
              </article>
            {:else}
              {#each dictionaries as dictionary}
                <article
                  aria-current={dictionaryMatchesSelectedLanguage(dictionary, normalizedDictionaryLanguageTag)
                    ? 'true'
                    : undefined}
                  role="listitem"
                >
                  <p class="compact">
                    <strong>{dictionary.display_name}</strong>
                    <span class="muted">{tr('dictionaryLanguageTag')}: {dictionary.language_tag}</span>
                  </p>
                  <dl>
                    <div>
                      <dt>{tr('dictionarySourceType')}</dt>
                      <dd>{dictionarySourceTypeLabel(dictionary)}</dd>
                    </div>
                    <div>
                      <dt>{tr('dictionarySourceLabel')}</dt>
                      <dd>{dictionarySourceLabel(dictionary)}</dd>
                    </div>
                    <div>
                      <dt>{tr('dictionaryLicense')}</dt>
                      <dd>{dictionary.license}</dd>
                    </div>
                  </dl>
                  {#if dictionary.user && !dictionary.bundled}
                    <button
                      aria-label={`${tr('dictionaryRemove')} ${dictionary.display_name}`}
                      disabled={removingDictionaryLanguageTag === dictionary.language_tag}
                      type="button"
                      onclick={() => removeInstalledUserDictionary(dictionary)}
                    >
                      {tr('dictionaryRemove')}
                    </button>
                  {/if}
                </article>
              {/each}
            {/if}
          </div>
        </section>

        <label>
          {tr('uiLocale')}
          <select bind:value={settings.ui_locale}>
            {#each uiLocales as locale}
              <option value={locale.tag}>{locale.display_name}</option>
            {/each}
          </select>
        </label>

        <label class="check-row">
          <input bind:checked={settings.high_contrast} type="checkbox" />
          {tr('highContrast')}
        </label>

        <section class="settings-group" aria-labelledby="accessibility-performance-settings-heading">
          <h3 id="accessibility-performance-settings-heading">{tr('accessibilityAndPerformance')}</h3>
          <label class="check-row">
            <input bind:checked={settings.large_toolbar} type="checkbox" />
            {tr('largeToolbar')}
          </label>
          <label class="check-row">
            <input bind:checked={settings.reduced_motion} type="checkbox" />
            {tr('reducedMotion')}
          </label>
          <label class="check-row">
            <input bind:checked={settings.low_resource} type="checkbox" />
            {tr('lowResourceMode')}
          </label>
        </section>

        <section class="settings-group" aria-labelledby="smart-typing-settings-heading">
          <h3 id="smart-typing-settings-heading">{tr('smartTyping')}</h3>
          <label class="check-row">
            <input bind:checked={settings.smart_typing.capitalize_sentences} type="checkbox" />
            {tr('capitalizeSentences')}
          </label>
          <label class="check-row">
            <input bind:checked={settings.smart_typing.smart_quotes} type="checkbox" />
            {tr('smartQuotes')}
          </label>
          <label class="check-row">
            <input bind:checked={settings.smart_typing.smart_dashes} type="checkbox" />
            {tr('smartDashes')}
          </label>
          <label class="check-row">
            <input bind:checked={settings.smart_typing.typo_replacements} type="checkbox" />
            {tr('typoReplacements')}
          </label>
          <label class="check-row">
            <input bind:checked={settings.smart_typing.list_triggers} type="checkbox" />
            {tr('smartListTriggers')}
          </label>
        </section>

        <label class="check-row muted">
          <input checked={settings.telemetry_enabled} disabled type="checkbox" />
          {tr('telemetry')}
        </label>

        <div class="field-button-row">
          <button type="button" onclick={saveSettings}>{tr('saveSettings')}</button>
          <button type="button" onclick={resetSettings}>{tr('resetSettings')}</button>
        </div>
      </div>
    </div>

    <div
      aria-label={tr('about900Word')}
      class:hidden-view={activeView !== 'about'}
      class="panel-view"
      id="about-view"
      role="tabpanel"
    >
      <div class="form-surface">
        <h2>900Word</h2>
        <dl>
          <div><dt>{tr('version')}</dt><dd>{appVersion}</dd></div>
          <div><dt>{tr('license')}</dt><dd>GPL-3.0-or-later</dd></div>
          <div><dt>{tr('documentFormat')}</dt><dd>OpenDocument Text</dd></div>
          <div><dt>{tr('telemetry')}</dt><dd>{tr('off')}</dd></div>
        </dl>
      </div>
    </div>
  </section>

  <footer class:hidden-view={activeView !== 'editor'} class="bottom-toolbar" aria-label={tr('documentStatistics')}>
    <div class="bottom-group">
      <button
        aria-expanded={statsPanelOpen}
        class="bottom-action"
        type="button"
        onclick={toggleStatsPanel}
      >
        {tr('stats')}
      </button>
      <button
        aria-expanded={inspectorPanelOpen}
        class="bottom-action"
        type="button"
        onclick={toggleDocumentInspector}
      >
        {tr('documentInspector')}
      </button>
      <span>{tr('words')}: <strong>{expandedStats.wordCount}</strong></span>
      {#if expandedStats.selectionWordCount}
        <span>{tr('selectionWords')}: <strong>{expandedStats.selectionWordCount}</strong></span>
      {/if}
      {#if projectionWarnings.length}
        <button class="bottom-action warning-toggle" aria-expanded={warningsOpen} type="button"
          onclick={() => (warningsOpen = !warningsOpen)}>{tr('warningDetails')} ({projectionWarnings.length})</button>
      {/if}
      {#if expandedStats.estimatedPageCount > 0}
        <span class="page-estimate">{tr('estimatedPages')}: <strong>{expandedStats.estimatedPageCount}</strong></span>
      {/if}
      {#if inspectorPanelOpen}
        <div class="status-panel inspector-panel" role="dialog" aria-label={tr('documentInspector')}>
          <div class="status-panel-heading">
            <h2>{tr('documentInspector')}</h2>
            <span>{inspectorSummary.format}</span>
          </div>
          <dl>
            <div><dt>{tr('documentFormat')}</dt><dd>{inspectorSummary.format}</dd></div>
            <div><dt>{tr('savedStatus')}</dt><dd>{inspectorSavedStatusLabel(inspectorSummary.savedStatus)}</dd></div>
            <div><dt>{tr('savedLocation')}</dt><dd>{inspectorLocationStatusLabel(inspectorSummary.locationStatus)}</dd></div>
            <div><dt>{tr('created')}</dt><dd>{inspectorSummary.createdAt || tr('notAvailable')}</dd></div>
            <div><dt>{tr('modified')}</dt><dd>{inspectorSummary.modifiedAt || tr('notAvailable')}</dd></div>
            <div><dt>{tr('pageSize')}</dt><dd>{inspectorSummary.pageSize || tr('notAvailable')}</dd></div>
            <div><dt>{tr('words')}</dt><dd>{inspectorSummary.wordCount}</dd></div>
            <div><dt>{tr('charactersWithSpaces')}</dt><dd>{inspectorSummary.characterCount}</dd></div>
            <div><dt>{tr('charactersNoSpaces')}</dt><dd>{inspectorSummary.characterCountWithoutSpaces}</dd></div>
            <div><dt>{tr('paragraphs')}</dt><dd>{inspectorSummary.paragraphCount}</dd></div>
            <div><dt>{tr('blocks')}</dt><dd>{inspectorSummary.blockCount}</dd></div>
            <div><dt>{tr('estimatedPages')}</dt><dd>{inspectorSummary.estimatedPageCount}</dd></div>
            <div><dt>{tr('selectionWords')}</dt><dd>{inspectorSummary.selectionWordCount}</dd></div>
            <div><dt>{tr('embeddedImages')}</dt><dd>{inspectorSummary.embeddedImageCount}</dd></div>
            <div><dt>{tr('embeddedImageBytes')}</dt><dd>{inspectorSummary.embeddedImageBytesLabel}</dd></div>
            <div><dt>{tr('comments')}</dt><dd>{inspectorSummary.commentCount}</dd></div>
            <div><dt>{tr('unresolvedComments')}</dt><dd>{inspectorSummary.unresolvedCommentCount}</dd></div>
            <div><dt>{tr('trackChangesStatus')}</dt><dd>{inspectorSummary.trackChangesRecording ? tr('recording') : tr('notRecording')}</dd></div>
            <div><dt>{tr('trackedChanges')}</dt><dd>{inspectorSummary.trackedChangeCount}</dd></div>
            <div><dt>{tr('footnotes')}</dt><dd>{inspectorSummary.footnoteCount}</dd></div>
            <div><dt>{tr('endnotes')}</dt><dd>{inspectorSummary.endnoteCount}</dd></div>
          </dl>
          <section class="inspector-warning-section" aria-label={tr('privacyWarnings')}>
            <h3>{tr('privacyWarnings')}</h3>
            {#if inspectorSummary.privacyWarnings.length > 0}
              <ul class="privacy-warning-list">
                {#each inspectorSummary.privacyWarnings as warning}
                  <li>{inspectorPrivacyWarningLabel(warning)}</li>
                {/each}
              </ul>
            {:else}
              <p class="status-panel-note">{tr('noPrivacyWarnings')}</p>
            {/if}
          </section>
        </div>
      {/if}
      {#if statsPanelOpen}
        <div class="status-panel stats-panel" role="dialog" aria-label={tr('documentStatistics')}>
          <p class="status-panel-note">{tr('statsEstimateNote')}</p>
          <dl>
            <div><dt>{tr('words')}</dt><dd>{expandedStats.wordCount}</dd></div>
            <div><dt>{tr('selectionWords')}</dt><dd>{expandedStats.selectionWordCount}</dd></div>
            <div><dt>{tr('charactersWithSpaces')}</dt><dd>{expandedStats.characterCountWithSpaces}</dd></div>
            <div><dt>{tr('charactersNoSpaces')}</dt><dd>{expandedStats.characterCountWithoutSpaces}</dd></div>
            <div><dt>{tr('paragraphs')}</dt><dd>{expandedStats.paragraphCount}</dd></div>
            <div><dt>{tr('blocks')}</dt><dd>{expandedStats.blockCount}</dd></div>
            <div><dt>{tr('estimatedPages')}</dt><dd>{expandedStats.estimatedPageCount}</dd></div>
            <div><dt>{tr('estimatedReadingTime')}</dt><dd>{tr('readingMinutes', { count: expandedStats.estimatedReadingMinutes })}</dd></div>
            <div><dt>{tr('comments')}</dt><dd>{expandedStats.commentCount}</dd></div>
            <div><dt>{tr('unresolvedComments')}</dt><dd>{expandedStats.unresolvedCommentCount}</dd></div>
            <div><dt>{tr('trackChangesStatus')}</dt><dd>{expandedStats.trackChangesRecording ? tr('recording') : tr('notRecording')}</dd></div>
            <div><dt>{tr('trackedChanges')}</dt><dd>{expandedStats.trackedChangeCount}</dd></div>
            <div><dt>{tr('images')}</dt><dd>{expandedStats.imageCount}</dd></div>
            <div><dt>{tr('embeddedAssets')}</dt><dd>{expandedStats.assetCount}</dd></div>
            <div><dt>{tr('footnotes')}</dt><dd>{expandedStats.footnoteCount}</dd></div>
            <div><dt>{tr('endnotes')}</dt><dd>{expandedStats.endnoteCount}</dd></div>
            <div><dt>{tr('pageSize')}</dt><dd>{expandedStats.pageSize}</dd></div>
          </dl>
        </div>
      {/if}
    </div>
    <div class="bottom-group">

      <button
        aria-expanded={spellingPanelOpen}
        class="bottom-action"
        type="button"
        onclick={toggleSpellingPanel}
      >
        {tr('languageTools')}
      </button>
      <button class="bottom-action" type="button" onclick={runSpellingPanelCheck}>{tr('checkSpelling')}</button>
      {#if spellIssueRanges.length > 0}
      <button
        class="bottom-action"
        type="button"
        onclick={clearSpellingPanel}
      >
        {tr('clearSpelling')}
      </button>

        <span>{tr('spellIssueCount', { count: spellIssues.length })}</span>
      {/if}
    </div>
  </footer>

</main>

<ContentsDialog bind:this={contentsDialog} locale={settings.ui_locale}
  large={settings.large_toolbar} contrast={settings.high_contrast} />
<PasteDialog bind:this={pasteDialog} locale={settings.ui_locale} shortcut={pasteShortcut}
  large={settings.large_toolbar} contrast={settings.high_contrast} />
<HistoryDialog bind:this={historyDialog} locale={settings.ui_locale}
  large={settings.large_toolbar} contrast={settings.high_contrast} />
<NoteDialog bind:this={noteDialog} locale={settings.ui_locale} limit={maxNoteBodyChars}
  large={settings.large_toolbar} contrast={settings.high_contrast} />

<div bind:this={printHost} aria-hidden="true"></div>

<dialog lang={settings.ui_locale} dir={uiDirection}
  bind:this={draftDialog}
  class="draft-dialog"
  aria-labelledby="draft-decision-title"
  aria-describedby="draft-decision-description"
  onclose={finishDraftDecision}
  onkeydown={navigateDecision}
>
  <h2 id="draft-decision-title">{tr('draftDecisionTitle')}</h2>
  <p id="draft-decision-description">{tr('draftDecisionDescription')}</p>
  <form method="dialog">
    <button value="cancel">{tr('draftDecisionCancel')}</button>
    <button value="discard">{tr('discard')}</button>
    <button value="save">{tr('save')}</button>
  </form>
</dialog>

<dialog lang={settings.ui_locale} dir={uiDirection} bind:this={sharingDialog} class="sharing-dialog" onkeydown={navigateDecision} aria-labelledby="share-title" aria-describedby="share-note">
  <form method="dialog">
    {#if sharingDialogContent.kind === 'pdf'}
      <h2 id="share-title">{tr('pdfReview')}</h2>
      <p id="share-note">{sharingDialogContent.warning}</p>
      <div><button type="submit" value="cancel">{tr('close')}</button></div>
    {:else}
      {@const onlyDeletions = sharingDialogContent.warning === 'pendingDeletions'}
      <h2 id="share-title">{tr(onlyDeletions ? 'shareReview' : 'docxShareReview')}</h2>
      <p id="share-note">{tr(sharingDialogContent.warning)}</p>
      <div>
        <button type="submit" value="cancel">{tr('cancelShare')}</button>
        <button type="submit" value="continue">{tr(onlyDeletions ? 'shareAnyway' : 'continueDocxExport')}</button>
      </div>
    {/if}
  </form>
</dialog>
