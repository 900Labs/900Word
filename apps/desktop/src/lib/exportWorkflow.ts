import { documentHasTrackedParagraphBreaks, trackedChangesInDocument, type DocumentState } from './documentProjection';

export type ExportFormat = 'txt' | 'html' | 'pdf' | 'docx';
export type ExportReviewWarning = 'pendingDeletions' | 'pendingDocxParagraphBreaks' | 'pendingDocxParagraphBreaksAndDeletions';

export function exportReviewWarning(
  document: DocumentState | undefined,
  format: ExportFormat | 'print'
): ExportReviewWarning | undefined {
  const pendingDeletions = trackedChangesInDocument(document).some((change) => change.kind === 'deletion');
  if (format === 'docx' && documentHasTrackedParagraphBreaks(document)) {
    return pendingDeletions ? 'pendingDocxParagraphBreaksAndDeletions' : 'pendingDocxParagraphBreaks';
  }
  return pendingDeletions ? 'pendingDeletions' : undefined;
}

export interface PdfExportOptions {
  pageStart?: number;
  pageEnd?: number;
}

export type PdfPageRangeMode = 'all' | 'range';

export function buildPdfExportOptions(
  mode: PdfPageRangeMode,
  startInput: string,
  endInput: string
): PdfExportOptions | null {
  if (mode === 'all') {
    return {};
  }

  const pageStart = parsePositiveIntegerInput(startInput);
  const pageEnd = parsePositiveIntegerInput(endInput);
  if (pageStart === null || pageEnd === null || pageEnd < pageStart) {
    return null;
  }

  return { pageStart, pageEnd };
}

export function parsePositiveIntegerInput(value: string): number | null {
  const trimmed = value.trim();
  if (!/^[1-9]\d*$/.test(trimmed)) {
    return null;
  }

  const parsed = Number.parseInt(trimmed, 10);
  return Number.isSafeInteger(parsed) ? parsed : null;
}
