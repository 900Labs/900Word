import { describe, expect, it } from 'vitest';

import { buildPdfExportOptions, exportReviewWarning, parsePositiveIntegerInput } from './exportWorkflow';
import type { DocumentState, Inline, TrackedParagraphBreak } from './documentProjection';
import untitledDocument from './fixtures/untitled-rust.json';

describe('export review warnings', () => {
  const metadata = { id: 'chg-paragraphs', author: 'Local User', created_at: '2026-03-01T10:00:00Z' };
  const boundary = (side: 'before' | 'after'): TrackedParagraphBreak => ({
    ...metadata, kind: { paragraph_break: { ordinal: 0, side } }
  });
  const deletion: Inline = {
    text: 'Old', tracked_change: { ...metadata, id: 'chg-old', kind: 'deletion' }
  };
  const insertion: Inline = { text: 'New', tracked_change: { ...metadata, kind: 'insertion' } };
  const markedBoundary = [{ text: '', tracked_change: boundary('after') }];

  function documentWithParagraphs(...paragraphs: Inline[][]): DocumentState {
    const doc = structuredClone(untitledDocument) as DocumentState;
    doc.sections[0].blocks = paragraphs.map((inlines) => ({ type: 'Paragraph', value: { style: 'body', inlines } }));
    return doc;
  }

  it('warns for a boundary-only DOCX revision and a boundary shared with inserted text', () => {
    const right = { text: '', tracked_change: boundary('before') };
    expect(exportReviewWarning(documentWithParagraphs(markedBoundary, [right]), 'docx'))
      .toBe('pendingDocxParagraphBreaks');
    expect(exportReviewWarning(documentWithParagraphs(markedBoundary, [right, insertion]), 'docx'))
      .toBe('pendingDocxParagraphBreaks');
  });

  it('warns if a preserved page region contains a paragraph break revision', () => {
    const document = documentWithParagraphs([{ text: 'Body' }]);
    document.sections[0].page_regions = { footer: { blocks: [{
      type: 'Paragraph', value: { inlines: markedBoundary }
    }] } };
    expect(exportReviewWarning(document, 'docx')).toBe('pendingDocxParagraphBreaks');
  });

  it('returns one combined DOCX warning when deleted text may also be exposed', () => {
    const after = [{ text: '', tracked_change: boundary('before') }, insertion];
    const document = documentWithParagraphs([deletion, ...markedBoundary], after);
    expect(exportReviewWarning(document, 'docx')).toBe('pendingDocxParagraphBreaksAndDeletions');
    for (const format of ['txt', 'html', 'pdf', 'print'] as const) {
      expect(exportReviewWarning(document, format)).toBe('pendingDeletions');
    }
  });

  it('retains the deletion-only warning and skips ordinary insertions and other formats', () => {
    expect(exportReviewWarning(documentWithParagraphs([deletion]), 'docx')).toBe('pendingDeletions');
    expect(exportReviewWarning(documentWithParagraphs([insertion]), 'docx')).toBeUndefined();
    expect(exportReviewWarning(undefined, 'docx')).toBeUndefined();
    const boundaryOnly = documentWithParagraphs(markedBoundary, [{ text: '', tracked_change: boundary('before') }]);
    for (const format of ['txt', 'html', 'pdf', 'print'] as const) {
      expect(exportReviewWarning(boundaryOnly, format)).toBeUndefined();
    }
  });
});

describe('PDF export workflow helpers', () => {
  it('returns empty options for all pages', () => {
    expect(buildPdfExportOptions('all', '', '')).toEqual({});
    expect(buildPdfExportOptions('all', '0', 'not-a-page')).toEqual({});
  });

  it('builds bounded range options from positive integer inputs', () => {
    expect(buildPdfExportOptions('range', '1', '3')).toEqual({ pageStart: 1, pageEnd: 3 });
    expect(buildPdfExportOptions('range', ' 4 ', '4')).toEqual({ pageStart: 4, pageEnd: 4 });
  });

  it('rejects invalid page range options', () => {
    expect(buildPdfExportOptions('range', '', '2')).toBeNull();
    expect(buildPdfExportOptions('range', '0', '2')).toBeNull();
    expect(buildPdfExportOptions('range', '2', '1')).toBeNull();
    expect(buildPdfExportOptions('range', '1.5', '2')).toBeNull();
    expect(buildPdfExportOptions('range', '1', 'two')).toBeNull();
    expect(buildPdfExportOptions('range', '9007199254740992', '9007199254740992')).toBeNull();
  });

  it('parses positive integers only', () => {
    expect(parsePositiveIntegerInput('12')).toBe(12);
    expect(parsePositiveIntegerInput(' 7 ')).toBe(7);
    expect(parsePositiveIntegerInput('0')).toBeNull();
    expect(parsePositiveIntegerInput('-1')).toBeNull();
    expect(parsePositiveIntegerInput('1.0')).toBeNull();
    expect(parsePositiveIntegerInput('9007199254740992')).toBeNull();
  });
});
