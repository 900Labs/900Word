import { describe, expect, it } from 'vitest';
import { EditorState, TextSelection } from 'prosemirror-state';
import { supportedSchema } from './editorSchema';
import rustUntitled from './fixtures/untitled-rust.json';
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
  documentToEditorDoc,
  documentToText,
  editorDocToWordCoreBlocks,
  formattedDateFields,
  nextNoteLabelInDocument,
  noteSummariesInDocument,
  pageFieldTokens,
  pageRegionTextToBlocks,
  pageRegionToText,
  pageRegionsHaveReadOnlyContent,
  trackedChangesInDocument,
  type DocumentState,
  type Inline,
  type PageRegion,
  type PageRegions
} from './documentProjection';

it('round-trips edits to a Rust-serialized untitled document with omitted style properties', () => {
  const document = rustUntitled as DocumentState;
  expect(document.styles?.body.properties).toBeUndefined();
  const doc = supportedSchema.nodeFromJSON(documentToEditorDoc(document));
  const edited = EditorState.create({ doc }).tr.insertText('Draft').doc;
  const blocks = editorDocToWordCoreBlocks(edited.toJSON(), document.styles);
  expect(buildEditorSyncCommands(document, blocks)).toEqual([{
    type: 'replace_block',
    section_index: 0,
    block_index: 0,
    block: {
      type: 'Paragraph',
      value: { style: 'body', inlines: [{ text: 'Draft', marks: [], link: null }] }
    }
  }]);
});

it('projects invalid model text consistently in either direction', () => {
  const document: DocumentState = {
    meta: { title: 'Control characters' },
    sections: [{ blocks: [{ type: 'Paragraph', value: { inlines: [{ text: 'A\f😀\uFFFFB' }] } }] }]
  };
  const doc = supportedSchema.nodeFromJSON(documentToEditorDoc(document));
  expect(doc.textContent).toBe('A😀B');
  const edited = EditorState.create({ doc }).tr.insertText('\u007FC', 1).doc;
  expect(JSON.stringify(editorDocToWordCoreBlocks(edited.toJSON()))).toContain('CA😀B');
});

const pasteRevision = {
  id: 'chg-multiparagraph-paste',
  author: 'Field Editor',
  created_at: '2026-01-05T10:00:00.123456789Z'
};

function boundary(side: 'before' | 'after', ordinal: number): Inline {
  return {
    text: '',
    marks: [],
    link: null,
    tracked_change: {
      id: pasteRevision.id,
      kind: { paragraph_break: { ordinal, side } },
      author: pasteRevision.author,
      created_at: pasteRevision.created_at
    }
  };
}

it('round-trips paired tracked paragraph seams without adding text or editor positions', () => {
  const insertion = (text: string): Inline => ({
    text,
    marks: ['Bold'],
    link: null,
    tracked_change: {
      id: pasteRevision.id, kind: 'insertion', author: pasteRevision.author, created_at: pasteRevision.created_at
    }
  });
  const paragraph = (inlines: Inline[]) => ({ type: 'Paragraph' as const, value: { style: 'body', inlines } });
  const blocks = [
    paragraph([{ text: 'Start 😀 ', marks: [], link: null }, insertion('alpha'), boundary('after', 0)]),
    paragraph([boundary('before', 0), boundary('after', 1)]),
    paragraph([boundary('before', 1), insertion('omega'), { text: ' tail', marks: [], link: null }])
  ];
  const document: DocumentState = { meta: { title: 'Recorded paste' }, sections: [{ blocks }] };
  expect(documentProjectionWarnings(document)).toEqual([]);

  const doc = supportedSchema.nodeFromJSON(documentToEditorDoc(document));
  expect(doc.childCount).toBe(3);
  expect(doc.child(1).nodeSize).toBe(2);
  expect(doc.child(1).attrs.insertedBreakBefore).toEqual({
    id: pasteRevision.id, author: pasteRevision.author, createdAt: pasteRevision.created_at, ordinal: 0
  });
  expect(doc.child(1).attrs.insertedBreakAfter.ordinal).toBe(1);
  expect(doc.textBetween(0, doc.content.size, '\n')).toBe('Start 😀 alpha\n\nomega tail');
  expect(editorDocToWordCoreBlocks(doc.toJSON())).toEqual(blocks);
  expect(trackedChangesInDocument(document)).toEqual([{
    ...pasteRevision, kind: 'insertion', text: 'alpha\n\nomega'
  }]);

  const caret = doc.child(0).nodeSize + doc.child(1).nodeSize + 1 + 'omega tail'.length;
  const state = EditorState.create({ doc, selection: TextSelection.create(doc, caret) });
  const edited = state.tr.insertText('!');
  const editedBlocks = editorDocToWordCoreBlocks(edited.doc.toJSON());
  expect(buildEditorSyncCommands(document, editedBlocks)).toEqual([{
    type: 'replace_block', section_index: 0, block_index: 2, block: {
      type: 'Paragraph', value: {
        style: 'body', inlines: [boundary('before', 1), insertion('omega'), { text: ' tail!', marks: [], link: null }]
      }
    }
  }]);
  expect(edited.selection.from).toBe(caret + 1);
});

it('includes a boundary-only paste once in review even when the new paragraph is empty', () => {
  const document: DocumentState = { meta: { title: 'Recorded break' }, sections: [{ blocks: [
    { type: 'Paragraph', value: { style: 'body', inlines: [boundary('after', 0)] } },
    { type: 'Paragraph', value: { style: 'body', inlines: [boundary('before', 0)] } }
  ] }] };
  expect(canEditProjectedDocument(document)).toBe(true);
  expect(trackedChangesInDocument(document)).toEqual([{ ...pasteRevision, kind: 'insertion', text: '\n' }]);
});

it('keeps unpaired, misplaced and nested boundary markers read-only', () => {
  const paragraph = { type: 'Paragraph' as const, value: { style: 'body', inlines: [boundary('before', 0)] } };
  const documents: DocumentState[] = [
    { meta: { title: 'Unpaired' }, sections: [{ blocks: [paragraph] }] },
    { meta: { title: 'Heading' }, sections: [{ blocks: [{
      type: 'Heading', value: { level: 1, inlines: [{ text: 'Heading' }, boundary('after', 0)] }
    }] }] },
    { meta: { title: 'List' }, sections: [{ blocks: [{
      type: 'List', value: { definition_id: '900w-ordered', items: [{ level: 1, blocks: [paragraph] }] }
    }] }] }
  ];
  for (const document of documents) {
    expect(documentProjectionWarnings(document)).toEqual([
      'Unsupported tracked paragraph boundaries are preserved but read-only in the editor projection.'
    ]);
    expect(buildEditorSyncCommands(document, [])).toEqual([]);
  }
});

it('projects paragraph splits and joins with comment anchors and note references in the moved block', () => {
  const firstText = { text: 'Intro ', marks: [], link: null };
  const commented = { text: 'Claim', marks: [], link: null, comment_ids: ['cmt-audit'] };
  const note = {
    text: '1',
    marks: [],
    link: null,
    note_reference: { id: 'note-audit', kind: 'footnote' as const, label: '1' }
  };
  const combined = { type: 'Paragraph' as const, value: { style: 'body', inlines: [firstText, commented, note] } };
  const document: DocumentState = {
    ...rustUntitled as DocumentState,
    sections: [{ blocks: [combined] }]
  };
  const doc = supportedSchema.nodeFromJSON(documentToEditorDoc(document));
  const boundary = 1 + firstText.text.length;
  const split = EditorState.create({ doc }).tr.split(boundary).doc;
  const splitBlocks = editorDocToWordCoreBlocks(split.toJSON(), document.styles);
  expect(buildEditorSyncCommands(document, splitBlocks)).toEqual([
    { type: 'replace_block', section_index: 0, block_index: 0, block: {
      type: 'Paragraph', value: { style: 'body', inlines: [firstText] }
    } },
    { type: 'insert_block', section_index: 0, block_index: 1, block: {
      type: 'Paragraph', value: { style: 'body', inlines: [commented, note] }
    } }
  ]);

  const splitDocument = { ...document, sections: [{ blocks: splitBlocks }] };
  const joined = EditorState.create({ doc: split }).tr.join(boundary + 1).doc;
  expect(buildEditorSyncCommands(splitDocument, editorDocToWordCoreBlocks(joined.toJSON(), document.styles))).toEqual([
    { type: 'delete_block', section_index: 0, block_index: 1 },
    { type: 'replace_block', section_index: 0, block_index: 0, block: combined }
  ]);
});

describe('documentToText', () => {
  it('projects supported blocks to plain text', () => {
    const document: DocumentState = {
      meta: { title: 'Generated test' },
      sections: [
        {
          blocks: [
            { type: 'Heading', value: { level: 1, inlines: [{ text: 'Title' }] } },
            { type: 'Paragraph', value: { inlines: [{ text: 'Body' }] } }
          ]
        }
      ]
    };

    expect(documentToText(document)).toBe('Title\nBody');
  });

  it('projects table of contents blocks as visible summary text', () => {
    const document: DocumentState = {
      meta: { title: 'Generated test' },
      sections: [
        {
          blocks: [
            {
              type: 'TableOfContents',
              value: {
                title: 'Contents',
                entries: [
                  { level: 1, text: 'Overview', target_bookmark_id: 'bm-overview' },
                  { level: 3, text: 'Details', target_bookmark_id: 'bm-details' }
                ]
              }
            }
          ]
        }
      ]
    };

    expect(documentToText(document)).toBe('Contents\nOverview\n    Details');
    expect(documentProjectionWarnings(document)).toEqual([]);
  });

  it('projects footnotes and endnotes to text without dropping note bodies', () => {
    const document: DocumentState = {
      meta: { title: 'Generated test' },
      notes: {
        'note-foot': { id: 'note-foot', kind: 'footnote', body: 'Footnote body' },
        'note-end': { id: 'note-end', kind: 'endnote', body: 'Endnote body' }
      },
      sections: [
        {
          blocks: [
            {
              type: 'Paragraph',
              value: {
                inlines: [
                  { text: 'Claim' },
                  { text: '1', note_reference: { id: 'note-foot', kind: 'footnote', label: '1' } },
                  { text: ' Appendix' },
                  { text: 'i', note_reference: { id: 'note-end', kind: 'endnote', label: 'i' } }
                ]
              }
            }
          ]
        }
      ]
    };

    expect(documentToText(document)).toBe('Claim1 Appendixi\n\nFootnotes\n[1] Footnote body\n\nEndnotes\n[i] Endnote body');
  });

  it('builds visible note summaries only for matching live references', () => {
    const document: DocumentState = {
      meta: { title: 'Generated test' },
      notes: {
        'note-foot': { id: 'note-foot', kind: 'footnote', body: 'Visible footnote' },
        'note-kind-mismatch': { id: 'note-kind-mismatch', kind: 'endnote', body: 'Hidden mismatch' },
        'note-unreferenced': { id: 'note-unreferenced', kind: 'footnote', body: 'Hidden orphan' }
      },
      sections: [
        {
          blocks: [
            {
              type: 'Paragraph',
              value: {
                inlines: [
                  { text: 'Claim' },
                  { text: '1', note_reference: { id: 'note-foot', kind: 'footnote', label: '1' } },
                  { text: '2', note_reference: { id: 'note-kind-mismatch', kind: 'footnote', label: '2' } }
                ]
              }
            }
          ]
        }
      ]
    };

    expect(noteSummariesInDocument(document)).toEqual([
      { id: 'note-foot', kind: 'footnote', label: '1', body: 'Visible footnote' }
    ]);
  });

  it('chooses the next note label after the highest existing numeric label', () => {
    const document: DocumentState = {
      meta: { title: 'Generated test' },
      notes: {
        'note-two': { id: 'note-two', kind: 'footnote', body: 'Second note' }
      },
      sections: [
        {
          blocks: [
            {
              type: 'Paragraph',
              value: {
                inlines: [
                  { text: 'Claim' },
                  { text: '2', note_reference: { id: 'note-two', kind: 'footnote', label: '2' } }
                ]
              }
            }
          ]
        }
      ]
    };

    expect(nextNoteLabelInDocument(document, 'footnote')).toBe('3');
    expect(nextNoteLabelInDocument(document, 'endnote')).toBe('1');
  });

  it('converts page region tokens to typed field inlines and back', () => {
    const blocks = pageRegionTextToBlocks(`Page ${pageFieldTokens.page_number} of ${pageFieldTokens.page_count}\n${pageFieldTokens.date}`);

    expect(blocks).toEqual([
      {
        type: 'Paragraph',
        value: {
          inlines: [
            { text: 'Page ', marks: [], link: null },
            { text: '1', marks: [], link: null, field: 'page_number' },
            { text: ' of ', marks: [], link: null },
            { text: '1', marks: [], link: null, field: 'page_count' }
          ]
        }
      },
      {
        type: 'Paragraph',
        value: {
          inlines: [{ text: '1970-01-01', marks: [], link: null, field: 'date' }]
        }
      }
    ]);
    expect(pageRegionToText({ blocks })).toBe(`Page ${pageFieldTokens.page_number} of ${pageFieldTokens.page_count}\n${pageFieldTokens.date}`);
  });

  it.each([
    { field: 'date_mdy_short', pattern: 'M/d/yy', fallback: '1/1/70' },
    { field: 'date_mdy', pattern: 'MM/dd/yyyy', fallback: '01/01/1970' },
    { field: 'date_dmy', pattern: 'dd/MM/yyyy', fallback: '01/01/1970' },
    { field: 'date_iso', pattern: 'yyyy-MM-dd', fallback: '1970-01-01' }
  ] as const)('preserves the $pattern field while surrounding header or footer text changes', ({ field, pattern, fallback }) => {
    const region: PageRegion = {
      blocks: [{
        type: 'Paragraph',
        value: { inlines: [{ text: 'Before ' }, { text: 'Imported cached date', field }, { text: ' after' }] }
      }]
    };

    expect(formattedDateFields).toContainEqual({ field, pattern });
    const text = pageRegionToText(region);
    expect(text).toBe(`Before {{${field}}} after`);
    const edited = text.replace('Before', 'New prefix').replace('after', 'new suffix');
    const blocks = pageRegionTextToBlocks(edited);

    expect(blocks).toEqual([{
      type: 'Paragraph',
      value: {
        inlines: [
          { text: 'New prefix ', marks: [], link: null },
          { text: fallback, marks: [], link: null, field },
          { text: ' new suffix', marks: [], link: null }
        ]
      }
    }]);
    expect(pageRegionToText({ blocks })).toBe(edited);
    expect(documentToText({ meta: { title: 'Body date' }, sections: [{ blocks }] })).toBe(edited);
  });

  it('only treats supported date patterns as fields', () => {
    const text = '{{date_long}} {{date:MMM d, yyyy}} {{date}}';
    const blocks = pageRegionTextToBlocks(text);
    expect(blocks[0].value.inlines).toEqual([
      { text: '{{date_long}} {{date:MMM d, yyyy}} ', marks: [], link: null },
      { text: '1970-01-01', field: 'date', marks: [], link: null }
    ]);
    expect(pageRegionToText({ blocks })).toBe(text);
  });

  it('keeps dormant even regions in the same update batch and restores their draft on reopen', () => {
    const saved: PageRegions = {
      different_first_page: true,
      even_header: {
        blocks: [{
          type: 'Paragraph',
          value: { inlines: [{ text: '23/08/2026', field: 'date_dmy', marks: ['Bold'] }] }
        }]
      }
    };
    const draft = createPageRegionDraft(saved);
    expect(draft.differentEvenPages).toBe(false);
    expect(draft.text.even_header).toBe('{{date_dmy}}');

    draft.differentEvenPages = true;
    draft.text.even_footer = 'Even {{page_number}}/{{page_count}} at {{date_mdy_short}}';
    draft.differentEvenPages = false;
    const commands = buildPageRegionUpdateCommands(draft, 0, saved);
    const updates = commands.filter((command) => command.type === 'update_page_region');
    expect(updates.map(({ region }) => region)).toEqual([
      'header', 'footer', 'first_header', 'first_footer', 'even_header', 'even_footer'
    ]);
    expect(updates.find(({ region }) => region === 'even_header')?.blocks).toEqual(saved.even_header?.blocks);
    const evenFooter = updates.find(({ region }) => region === 'even_footer');
    expect(evenFooter?.blocks[0].value.inlines.map(({ field }) => field).filter(Boolean)).toEqual([
      'page_number', 'page_count', 'date_mdy_short'
    ]);
    expect(commands.slice(-2)).toEqual([
      { type: 'set_different_first_page', section_index: 0, enabled: true },
      { type: 'set_different_even_pages', section_index: 0, enabled: false }
    ]);

    const reopened = createPageRegionDraft({
      ...saved,
      different_even_pages: false,
      even_footer: { blocks: evenFooter!.blocks }
    });
    expect(reopened).toEqual(draft);
  });

  it.each(['even_header', 'even_footer'] as const)('protects read-only %s content while even pages are disabled', (region) => {
    const saved = { different_even_pages: false, [region]: { read_only: true } };
    expect(pageRegionsHaveReadOnlyContent(saved)).toBe(true);
    expect(pageRegionsHaveReadOnlyContent({})).toBe(false);
  });

  it('warns when imported page regions are read-only', () => {
    const document: DocumentState = {
      meta: { title: 'Generated test' },
      sections: [
        {
          page_regions: {
            header: { read_only: true, blocks: [{ type: 'Paragraph', value: { inlines: [{ text: 'Header' }] } }] }
          },
          blocks: [{ type: 'Paragraph', value: { inlines: [{ text: 'Body' }] } }]
        }
      ]
    };

    expect(documentProjectionWarnings(document)).toContain(
      'Header/footer content with unsupported ODT structure is preserved read-only.'
    );
  });

  it('warns instead of flattening semantic page fields in body content', () => {
    const document: DocumentState = {
      meta: { title: 'Generated test' },
      sections: [
        {
          blocks: [
            {
              type: 'Paragraph',
              value: {
                inlines: [{ text: '1', field: 'page_number' }]
              }
            }
          ]
        }
      ]
    };

    expect(documentProjectionWarnings(document)).toContain(
      'Page fields in the document body are preserved but read-only in the editor projection.'
    );
    expect(buildEditorSyncCommands(document, [])).toEqual([]);
  });

  it('projects supported word-core blocks to ProseMirror JSON', () => {
    const document: DocumentState = {
      meta: { title: 'Generated test' },
      sections: [
        {
          blocks: [
            { type: 'Heading', value: { level: 2, inlines: [{ text: 'Title', marks: ['Bold'] }] } },
            {
              type: 'Paragraph',
              value: { style: 'caption', inlines: [{ text: 'Body', marks: ['Italic'], link: 'https://example.invalid' }] }
            },
            { type: 'PageBreak' }
          ]
        }
      ]
    };

    expect(documentToEditorDoc(document)).toEqual({
      type: 'doc',
      content: [
        {
          type: 'heading',
          attrs: { level: 2 },
          content: [{ type: 'text', text: 'Title', marks: [{ type: 'bold' }] }]
        },
        {
          type: 'paragraph',
          attrs: { style: 'caption' },
          content: [
            {
              type: 'text',
              text: 'Body',
              marks: [
                { type: 'italic' },
                { type: 'link', attrs: { href: 'https://example.invalid' } }
              ]
            }
          ]
        },
        { type: 'page_break' }
      ]
    });
    expect(documentProjectionWarnings(document)).toEqual([]);
    expect(canEditProjectedDocument(document)).toBe(true);
  });

  it('keeps consecutive top-level page breaks when synchronizing surrounding edits', () => {
    const body = (text: string) => ({
      type: 'Paragraph' as const,
      value: { style: 'body', inlines: [{ text, marks: [], link: null }] }
    });
    const blocks = [
      { type: 'PageBreak' },
      body('First page'),
      { type: 'PageBreak' },
      { type: 'PageBreak' },
      body('Fourth page')
    ];
    const document: DocumentState = { meta: { title: 'Generated test' }, sections: [{ blocks }] };
    const doc = supportedSchema.nodeFromJSON(documentToEditorDoc(document));
    expect(editorDocToWordCoreBlocks(doc.toJSON())).toEqual(blocks);

    const fourthPageStart = doc.content.size - doc.lastChild!.nodeSize + 1;
    const edited = EditorState.create({ doc }).tr.insertText('Edited ', fourthPageStart).doc;
    expect(buildEditorSyncCommands(document, editorDocToWordCoreBlocks(edited.toJSON()))).toEqual([
      { type: 'replace_block', section_index: 0, block_index: 4, block: body('Edited Fourth page') }
    ]);
  });

  it('projects image blocks as atom nodes without making the whole document read-only', () => {
    const document: DocumentState = {
      meta: { title: 'Generated test' },
      assets: {
        'image-1.png': {
          id: 'image-1.png',
          media_type: 'image/png',
          byte_len: 8,
          bytes: [0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a],
          original_name: null
        }
      },
      sections: [
        {
          blocks: [
            { type: 'Paragraph', value: { inlines: [{ text: 'Before' }] } },
            {
              type: 'Image',
              value: {
                asset_id: 'image-1.png',
                presentation: {
                  alignment: 'center',
                  scale_percent: 80,
                  caption: 'Diagram caption'
                },
                alt_text: 'Diagram alt'
              }
            },
            { type: 'Paragraph', value: { inlines: [{ text: 'After' }] } }
          ]
        }
      ]
    };

    expect(documentProjectionWarnings(document)).toEqual([]);
    expect(canEditProjectedDocument(document)).toBe(true);
    expect(documentToEditorDoc(document).content[1]).toEqual({
      type: 'image',
      attrs: {
        assetId: 'image-1.png',
        altText: 'Diagram alt',
        alignment: 'center',
        scalePercent: 80,
        caption: 'Diagram caption',
        src: 'data:image/png;base64,iVBORw0KGgo='
      }
    });
  });

  it('round-trips image atom nodes back to word-core image blocks', () => {
    expect(
      editorDocToWordCoreBlocks({
        type: 'doc',
        content: [
          {
            type: 'image',
            attrs: {
              assetId: 'image-1.png',
              altText: 'Image',
              alignment: 'right',
              scalePercent: 125,
              caption: 'Visible caption',
              src: 'data:image/png;base64,iVBORw0KGgo='
            }
          }
        ]
      })
    ).toEqual([
      {
        type: 'Image',
        value: {
          asset_id: 'image-1.png',
          presentation: {
            alignment: 'right',
            scale_percent: 125,
            caption: 'Visible caption'
          },
          alt_text: 'Image'
        }
      }
    ]);
  });

  it('builds a navigator outline from non-empty Heading 1-3 blocks', () => {
    const document: DocumentState = {
      meta: { title: 'Generated test' },
      sections: [
        {
          blocks: [
            { type: 'Heading', value: { level: 1, inlines: [{ text: 'Overview' }] } },
            { type: 'Paragraph', value: { inlines: [{ text: 'Body' }] } },
            { type: 'Heading', value: { level: 3, inlines: [{ text: 'Details' }] } },
            { type: 'Heading', value: { level: 4, inlines: [{ text: 'Too deep' }] } },
            { type: 'Heading', value: { level: 2, inlines: [{ text: '   ' }] } }
          ]
        }
      ]
    };

    expect(documentOutline(document)).toEqual([
      { sectionIndex: 0, blockIndex: 0, editorBlockIndex: 0, level: 1, text: 'Overview' },
      { sectionIndex: 0, blockIndex: 2, editorBlockIndex: 2, level: 3, text: 'Details' }
    ]);
  });

  it('builds a live navigator outline from editable projection blocks', () => {
    expect(
      documentOutlineFromEditableBlocks([
        { type: 'Paragraph', value: { style: 'body', inlines: [{ text: 'Intro' }] } },
        { type: 'Heading', value: { level: 2, inlines: [{ text: 'Live heading', marks: [], link: null }] } }
      ])
    ).toEqual([{ sectionIndex: 0, blockIndex: 1, editorBlockIndex: 1, level: 2, text: 'Live heading' }]);
  });

  it('drops unsafe link schemes from editor projection', () => {
    const document: DocumentState = {
      meta: { title: 'Generated test' },
      sections: [
        {
          blocks: [
            {
              type: 'Paragraph',
              value: { inlines: [{ text: 'Unsafe link', link: 'javascript:alert(1)' }] }
            }
          ]
        }
      ]
    };

    const firstBlock = documentToEditorDoc(document).content[0];
    expect(firstBlock.type).toBe('paragraph');
    expect(firstBlock.type === 'paragraph' ? firstBlock.content : undefined).toEqual([
      { type: 'text', text: 'Unsafe link' }
    ]);
  });

  it('round-trips safe bookmark ids and internal fragment links through editor projection', () => {
    const document: DocumentState = {
      meta: { title: 'Generated test' },
      sections: [
        {
          blocks: [
            {
              type: 'Heading',
              value: {
                bookmark_id: 'bm-heading',
                level: 2,
                inlines: [{ text: 'Target' }]
              }
            },
            {
              type: 'Paragraph',
              value: {
                bookmark_id: 'bm-body',
                inlines: [{ text: 'Jump', link: '#bm-heading' }]
              }
            }
          ]
        }
      ]
    };

    const editorDoc = documentToEditorDoc(document);
    expect(editorDoc.content[0]).toMatchObject({ type: 'heading', attrs: { bookmarkId: 'bm-heading' } });
    expect(editorDoc.content[1]).toMatchObject({
      type: 'paragraph',
      attrs: { bookmarkId: 'bm-body' },
      content: [{ marks: [{ type: 'link', attrs: { href: '#bm-heading' } }] }]
    });
    expect(editorDocToWordCoreBlocks(editorDoc)).toEqual([
      {
        type: 'Heading',
        value: {
          bookmark_id: 'bm-heading',
          level: 2,
          inlines: [{ text: 'Target', marks: [], link: null }]
        }
      },
      {
        type: 'Paragraph',
        value: {
          bookmark_id: 'bm-body',
          style: 'body',
          inlines: [{ text: 'Jump', marks: [], link: '#bm-heading' }]
        }
      }
    ]);
    expect(documentLinkTargets(document)).toEqual([
      {
        id: 'bm-heading',
        label: 'Target',
        kind: 'heading',
        sectionIndex: 0,
        blockIndex: 0,
        editorBlockIndex: 0,
        level: 2
      },
      {
        id: 'bm-body',
        label: 'Jump',
        kind: 'bookmark',
        sectionIndex: 0,
        blockIndex: 1,
        editorBlockIndex: 1
      }
    ]);
  });

  it('round-trips table of contents blocks through editor projection with safe links', () => {
    const document: DocumentState = {
      meta: { title: 'Generated test' },
      sections: [
        {
          blocks: [
            {
              type: 'TableOfContents',
              value: {
                title: 'Contents',
                entries: [
                  { level: 1, text: 'Overview', target_bookmark_id: 'bm-overview' },
                  { level: 2, text: 'Unsafe', target_bookmark_id: '../bad' }
                ]
              }
            },
            {
              type: 'Heading',
              value: {
                bookmark_id: 'bm-overview',
                level: 1,
                inlines: [{ text: 'Overview' }]
              }
            }
          ]
        }
      ]
    };

    const editorDoc = documentToEditorDoc(document);

    expect(editorDoc.content[0]).toEqual({
      type: 'table_of_contents',
      attrs: {
        title: 'Contents',
        entries: [{ level: 1, text: 'Overview', target_bookmark_id: 'bm-overview' }]
      }
    });
    expect(editorDocToWordCoreBlocks(editorDoc)).toEqual([
      {
        type: 'TableOfContents',
        value: {
          title: 'Contents',
          entries: [{ level: 1, text: 'Overview', target_bookmark_id: 'bm-overview' }]
        }
      },
      {
        type: 'Heading',
        value: {
          bookmark_id: 'bm-overview',
          level: 1,
          inlines: [{ text: 'Overview', marks: [], link: null }]
        }
      }
    ]);
  });

  it('round-trips tracked change marks with comments and links', () => {
    const document: DocumentState = {
      meta: { title: 'Generated test' },
      comments: {
        'cmt-change': {
          id: 'cmt-change',
          author: 'Local User',
          body: 'Review this insertion.',
          created_at: '2026-06-25T12:00:00Z',
          updated_at: '2026-06-25T12:00:00Z'
        }
      },
      sections: [
        {
          blocks: [
            {
              type: 'Paragraph',
              value: {
                inlines: [
                  {
                    text: 'Inserted',
                    marks: ['Bold'],
                    link: 'https://example.invalid/change',
                    comment_ids: ['cmt-change'],
                    tracked_change: {
                      id: 'chg-insert',
                      kind: 'insertion',
                      author: 'Local User',
                      created_at: '2026-06-25T12:00:00Z'
                    }
                  },
                  {
                    text: ' deleted',
                    tracked_change: {
                      id: 'chg-delete',
                      kind: 'deletion',
                      author: 'Local User',
                      created_at: '2026-06-25T12:01:00Z'
                    }
                  }
                ]
              }
            }
          ]
        }
      ]
    };

    const editorDoc = documentToEditorDoc(document);
    expect(editorDoc.content[0]).toMatchObject({
      type: 'paragraph',
      content: [
        {
          text: 'Inserted',
          marks: [
            { type: 'bold' },
            { type: 'link', attrs: { href: 'https://example.invalid/change' } },
            { type: 'comment', attrs: { id: 'cmt-change' } },
            {
              type: 'trackedChange',
              attrs: {
                id: 'chg-insert',
                kind: 'insertion',
                author: 'Local User',
                createdAt: '2026-06-25T12:00:00.000Z'
              }
            }
          ]
        },
        {
          text: ' deleted',
          marks: [
            {
              type: 'trackedChange',
              attrs: {
                id: 'chg-delete',
                kind: 'deletion',
                author: 'Local User',
                createdAt: '2026-06-25T12:01:00.000Z'
              }
            }
          ]
        }
      ]
    });

    expect(editorDocToWordCoreBlocks(editorDoc)).toEqual([
      {
        type: 'Paragraph',
        value: {
          style: 'body',
          inlines: [
            {
              text: 'Inserted',
              marks: ['Bold'],
              link: 'https://example.invalid/change',
              comment_ids: ['cmt-change'],
              tracked_change: {
                id: 'chg-insert',
                kind: 'insertion',
                author: 'Local User',
                created_at: '2026-06-25T12:00:00.000Z'
              }
            },
            {
              text: ' deleted',
              marks: [],
              link: null,
              tracked_change: {
                id: 'chg-delete',
                kind: 'deletion',
                author: 'Local User',
                created_at: '2026-06-25T12:01:00.000Z'
              }
            }
          ]
        }
      }
    ]);
    expect(trackedChangesInDocument(document).map((change) => [change.id, change.kind, change.text])).toEqual([
      ['chg-insert', 'insertion', 'Inserted'],
      ['chg-delete', 'deletion', ' deleted']
    ]);
  });

  it('does not expose unsafe imported bookmark ids as link targets', () => {
    expect(
      documentLinkTargetsFromEditableBlocks([
        { type: 'Paragraph', value: { bookmark_id: '../bad', style: 'body', inlines: [{ text: 'Bad' }] } },
        { type: 'Paragraph', value: { bookmark_id: 'bm-good', style: 'body', inlines: [{ text: 'Good' }] } }
      ])
    ).toEqual([
      {
        id: 'bm-good',
        label: 'Good',
        kind: 'bookmark',
        sectionIndex: 0,
        blockIndex: 1,
        editorBlockIndex: 1
      }
    ]);
  });

  it('projects ProseMirror JSON back to word-core editable blocks', () => {
    expect(
      editorDocToWordCoreBlocks({
        type: 'doc',
        content: [
          {
            type: 'heading',
            attrs: { level: 3 },
            content: [{ type: 'text', text: 'Heading', marks: [{ type: 'underline' }] }]
          },
          {
            type: 'paragraph',
            attrs: { style: 'caption' },
            content: [{ type: 'text', text: 'Body' }]
          }
        ]
      })
    ).toEqual([
      {
        type: 'Heading',
        value: {
          level: 3,
          inlines: [{ text: 'Heading', marks: ['Underline'], link: null }]
        }
      },
      {
        type: 'Paragraph',
        value: {
          style: 'caption',
          inlines: [{ text: 'Body', marks: [], link: null }]
        }
      }
    ]);
  });

  it('round-trips comment marks alongside formatting, links, and text style', () => {
    const document: DocumentState = {
      meta: { title: 'Generated test' },
      comments: {
        'cmt-abc123': {
          id: 'cmt-abc123',
          author: 'Local User',
          body: 'Check this wording.',
          created_at: '2026-06-25T00:00:00Z',
          updated_at: '2026-06-25T00:00:00Z',
          resolved: false
        },
        'cmt-overlap': {
          id: 'cmt-overlap',
          author: 'Local User',
          body: 'Second note on the same range.',
          created_at: '2026-06-25T00:01:00Z',
          updated_at: '2026-06-25T00:01:00Z',
          resolved: false
        }
      },
      sections: [
        {
          blocks: [
            {
              type: 'Paragraph',
              value: {
                style: 'body',
                inlines: [
                  {
                    text: 'Commented link',
                    marks: ['Bold'],
                    link: 'https://example.invalid',
                    comment_ids: ['cmt-abc123', 'cmt-overlap'],
                    style: {
                      font_family: 'serif',
                      font_size_pt: 14,
                      text_color: '#1f2937'
                    }
                  }
                ]
              }
            }
          ]
        }
      ]
    };

    const editorDoc = documentToEditorDoc(document);

    expect(editorDoc.content[0]).toEqual({
      type: 'paragraph',
      attrs: { style: 'body' },
      content: [
        {
          type: 'text',
          text: 'Commented link',
          marks: [
            { type: 'bold' },
            { type: 'link', attrs: { href: 'https://example.invalid' } },
            { type: 'comment', attrs: { id: 'cmt-abc123' } },
            { type: 'comment', attrs: { id: 'cmt-overlap' } },
            {
              type: 'textStyle',
              attrs: {
                fontFamily: 'serif',
                fontSizePt: 14,
                textColor: '#1f2937',
                highlightColor: null
              }
            }
          ]
        }
      ]
    });
    expect(editorDocToWordCoreBlocks(editorDoc)).toEqual(document.sections[0].blocks);
  });

  it('round-trips note reference atoms through editor projection', () => {
    const document: DocumentState = {
      meta: { title: 'Generated test' },
      notes: {
        'note-source': { id: 'note-source', kind: 'footnote', body: 'Source body' }
      },
      sections: [
        {
          blocks: [
            {
              type: 'Paragraph',
              value: {
                style: 'body',
                inlines: [
                  { text: 'Claim' },
                  {
                    text: '1',
                    note_reference: { id: 'note-source', kind: 'footnote', label: '1' }
                  }
                ]
              }
            }
          ]
        }
      ]
    };

    const editorDoc = documentToEditorDoc(document);

    expect(editorDoc.content[0]).toEqual({
      type: 'paragraph',
      attrs: { style: 'body' },
      content: [
        { type: 'text', text: 'Claim' },
        { type: 'note_reference', attrs: { id: 'note-source', kind: 'footnote', label: '1' } }
      ]
    });
    expect(editorDocToWordCoreBlocks(editorDoc)).toEqual([
      {
        type: 'Paragraph',
        value: {
          style: 'body',
          inlines: [
            { text: 'Claim', marks: [], link: null },
            {
              text: '1',
              marks: [],
              link: null,
              note_reference: { id: 'note-source', kind: 'footnote', label: '1' }
            }
          ]
        }
      }
    ]);
  });

  it('projects paragraph direct formatting and inline style to word-core JSON', () => {
    expect(
      editorDocToWordCoreBlocks({
        type: 'doc',
        content: [
          {
            type: 'paragraph',
            attrs: {
              style: 'quote',
              align: 'justify',
              lineSpacing: 1500,
              spacingBefore: 2,
              spacingAfter: 5,
              indentStart: 10,
              firstLineIndent: 4
            },
            content: [
              {
                type: 'text',
                text: 'Formatted',
                marks: [
                  {
                    type: 'textStyle',
                    attrs: {
                      fontFamily: 'serif',
                      fontSizePt: 14,
                      textColor: '#1f2937',
                      highlightColor: '#fff3bf'
                    }
                  }
                ]
              }
            ]
          }
        ]
      })
    ).toEqual([
      {
        type: 'Paragraph',
        value: {
          style: 'quote',
          format: {
            alignment: 'justify',
            line_spacing_per_mille: 1500,
            spacing_before_mm: 2,
            spacing_after_mm: 5,
            indent_start_mm: 10,
            first_line_indent_mm: 4
          },
          inlines: [
            {
              text: 'Formatted',
              marks: [],
              link: null,
              style: {
                font_family: 'serif',
                font_size_pt: 14,
                text_color: '#1f2937',
                highlight_color: '#fff3bf'
              }
            }
          ]
        }
      }
    ]);
  });

  it('applies paragraph style properties to editor paragraphs while direct formatting overrides them', () => {
    const document: DocumentState = {
      meta: { title: 'Generated test' },
      styles: {
        quote: {
          id: 'quote',
          name: 'Quote',
          kind: 'Paragraph',
          parent: null,
          properties: {
            paragraph: {
              alignment: 'center',
              line_spacing_per_mille: 1500,
              spacing_before_mm: 0,
              spacing_after_mm: 4,
              first_line_indent_mm: -3
            }
          }
        }
      },
      sections: [
        {
          blocks: [
            {
              type: 'Paragraph',
              value: {
                style: 'quote',
                format: { alignment: 'right' },
                inlines: [{ text: 'Styled paragraph' }]
              }
            }
          ]
        }
      ]
    };

    expect(documentToEditorDoc(document).content[0]).toEqual({
      type: 'paragraph',
      attrs: {
        style: 'quote',
        align: 'right',
        lineSpacing: 1500,
        spacingBefore: 0,
        spacingAfter: 4,
        firstLineIndent: -3
      },
      content: [{ type: 'text', text: 'Styled paragraph' }]
    });
    expect(editorDocToWordCoreBlocks(documentToEditorDoc(document), document.styles)).toEqual([
      {
        type: 'Paragraph',
        value: {
          style: 'quote',
          format: { alignment: 'right' },
          inlines: [{ text: 'Styled paragraph', marks: [], link: null }]
        }
      }
    ]);
  });

  it('does not write inherited paragraph style properties back as direct formatting', () => {
    const document: DocumentState = {
      meta: { title: 'Generated test' },
      styles: {
        quote: {
          id: 'quote',
          name: 'Quote',
          kind: 'Paragraph',
          parent: null,
          properties: {
            paragraph: {
              alignment: 'justify',
              line_spacing_per_mille: 1500,
              spacing_after_mm: 4
            }
          }
        }
      },
      sections: [
        {
          blocks: [
            {
              type: 'Paragraph',
              value: {
                style: 'quote',
                inlines: [{ text: 'Styled paragraph' }]
              }
            }
          ]
        }
      ]
    };
    const editorDoc = documentToEditorDoc(document);

    expect(editorDoc.content[0]).toMatchObject({
      attrs: {
        style: 'quote',
        align: 'justify',
        lineSpacing: 1500,
        spacingAfter: 4
      }
    });
    expect(editorDocToWordCoreBlocks(editorDoc, document.styles)).toEqual([
      {
        type: 'Paragraph',
        value: {
          style: 'quote',
          inlines: [{ text: 'Styled paragraph', marks: [], link: null }]
        }
      }
    ]);
  });

  it('projects word-core lists to editable list nodes and back', () => {
    const document: DocumentState = {
      meta: { title: 'Generated test' },
      sections: [
        {
          blocks: [
            {
              type: 'List',
              value: {
                definition_id: '900w-ordered',
                items: [
                  {
                    level: 1,
                    blocks: [{ type: 'Paragraph', value: { style: 'body', inlines: [{ text: 'One', marks: [], link: null }] } }]
                  },
                  {
                    level: 2,
                    blocks: [{ type: 'Paragraph', value: { style: 'body', inlines: [{ text: 'Two', marks: [], link: null }] } }]
                  }
                ]
              }
            }
          ]
        }
      ]
    };

    const editorDoc = documentToEditorDoc(document);
    expect(editorDoc.content[0].type).toBe('ordered_list');
    expect(editorDocToWordCoreBlocks(editorDoc)).toEqual(document.sections[0].blocks);
    expect(documentProjectionWarnings(document)).toEqual([]);
  });

  it('projects default unordered lists as bullet lists, not ordered lists', () => {
    const document: DocumentState = {
      meta: { title: 'Generated test' },
      lists: {
        '900w-unordered': { ordered: false }
      },
      sections: [
        {
          blocks: [
            {
              type: 'List',
              value: {
                definition_id: '900w-unordered',
                items: [
                  {
                    level: 1,
                    blocks: [{ type: 'Paragraph', value: { style: 'body', inlines: [{ text: 'Bullet', marks: [], link: null }] } }]
                  }
                ]
              }
            }
          ]
        }
      ]
    };

    expect(documentToEditorDoc(document).content[0].type).toBe('bullet_list');
  });

  it('keeps structurally empty lists read-only', () => {
    const document: DocumentState = {
      meta: { title: 'Generated test' },
      sections: [{ blocks: [{ type: 'List', value: { definition_id: '900w-unordered', items: [] } }] }]
    };

    expect(documentProjectionWarnings(document)).toEqual([
      'List blocks are preserved but read-only in the editor projection.'
    ]);
    expect(documentToEditorDoc(document)).toEqual({
      type: 'doc',
      content: [
        {
          type: 'paragraph',
          content: [{ type: 'text', text: '[List block preserved read-only]' }]
        }
      ]
    });
    expect(canEditProjectedDocument(document)).toBe(false);
    expect(buildEditorSyncCommands(document, [])).toEqual([]);
  });

  it('projects word-core tables to editable table nodes and back', () => {
    const document: DocumentState = {
      meta: { title: 'Generated test' },
      sections: [
        {
          blocks: [
            {
              type: 'Table',
              value: {
                column_widths: [250, 750],
                rows: [
                  {
                    cells: [
                      {
                        presentation: { background_color: '#fff3bf', text_alignment: 'center', border: 'hidden' },
                        blocks: [
                          { type: 'Paragraph', value: { style: 'body', inlines: [{ text: 'A1', marks: [], link: null }] } }
                        ]
                      },
                      {
                        blocks: [
                          { type: 'Heading', value: { level: 2, inlines: [{ text: 'B1', marks: [], link: null }] } }
                        ]
                      }
                    ]
                  },
                  {
                    cells: [
                      {
                        blocks: [
                          {
                            type: 'List',
                            value: {
                              definition_id: '900w-unordered',
                              items: [
                                {
                                  level: 1,
                                  blocks: [
                                    {
                                      type: 'Paragraph',
                                      value: { style: 'body', inlines: [{ text: 'A2', marks: [], link: null }] }
                                    }
                                  ]
                                }
                              ]
                            }
                          }
                        ]
                      },
                      { blocks: [{ type: 'Paragraph', value: { style: 'body', inlines: [] } }] }
                    ]
                  }
                ]
              }
            }
          ]
        }
      ]
    };

    const editorDoc = documentToEditorDoc(document);

    expect(editorDoc).toEqual({
      type: 'doc',
      content: [
        {
          type: 'table',
          attrs: { columnWidths: [250, 750] },
          content: [
            {
              type: 'table_row',
              content: [
                {
                  type: 'table_cell',
                  attrs: {
                    unsupported: false,
                    sourceEmpty: false,
                    backgroundColor: '#fff3bf',
                    align: 'center',
                    border: 'hidden'
                  },
                  content: [
                    {
                      type: 'paragraph',
                      attrs: { style: 'body' },
                      content: [{ type: 'text', text: 'A1' }]
                    }
                  ]
                },
                {
                  type: 'table_cell',
                  attrs: { unsupported: false, sourceEmpty: false },
                  content: [
                    {
                      type: 'heading',
                      attrs: { level: 2 },
                      content: [{ type: 'text', text: 'B1' }]
                    }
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
                    {
                      type: 'bullet_list',
                      attrs: { definitionId: '900w-unordered' },
                      content: [
                        {
                          type: 'list_item',
                          attrs: { level: 1 },
                          content: [
                            {
                              type: 'paragraph',
                              attrs: { style: 'body' },
                              content: [{ type: 'text', text: 'A2' }]
                            }
                          ]
                        }
                      ]
                    }
                  ]
                },
                {
                  type: 'table_cell',
                  attrs: { unsupported: false, sourceEmpty: false },
                  content: [{ type: 'paragraph', attrs: { style: 'body' }, content: [] }]
                }
              ]
            }
          ]
        }
      ]
    });
    expect(editorDocToWordCoreBlocks(editorDoc)).toEqual(document.sections[0].blocks);
    expect(documentProjectionWarnings(document)).toEqual([]);
    expect(canEditProjectedDocument(document)).toBe(true);
  });

  it('ignores invalid table column width metadata during projection sync', () => {
    const document: DocumentState = {
      meta: { title: 'Generated test' },
      sections: [
        {
          blocks: [
            {
              type: 'Table',
              value: {
                column_widths: [900, 900],
                rows: [
                  {
                    cells: [
                      { blocks: [{ type: 'Paragraph', value: { style: 'body', inlines: [{ text: 'A', marks: [], link: null }] } }] },
                      { blocks: [{ type: 'Paragraph', value: { style: 'body', inlines: [{ text: 'B', marks: [], link: null }] } }] }
                    ]
                  }
                ]
              }
            }
          ]
        }
      ]
    };

    const editorDoc = documentToEditorDoc(document);
    const table = editorDoc.content[0];
    if (table.type !== 'table') {
      throw new Error('Expected table projection');
    }

    expect(table.attrs?.columnWidths).toBeUndefined();
    expect(editorDocToWordCoreBlocks(editorDoc)[0]).toEqual({
      type: 'Table',
      value: {
        rows: [
          {
            cells: [
              { blocks: [{ type: 'Paragraph', value: { style: 'body', inlines: [{ text: 'A', marks: [], link: null }] } }] },
              { blocks: [{ type: 'Paragraph', value: { style: 'body', inlines: [{ text: 'B', marks: [], link: null }] } }] }
            ]
          }
        ]
      }
    });
  });

  it('drops table column widths from unsupported table projections', () => {
    const document: DocumentState = {
      meta: { title: 'Generated test' },
      sections: [
        {
          blocks: [
            {
              type: 'Table',
              value: {
                column_widths: [1000],
                rows: [
                  {
                    cells: [{ blocks: [{ type: 'Image', value: { asset_id: 'asset-1', alt_text: 'Diagram' } }] }]
                  }
                ]
              }
            }
          ]
        }
      ]
    };

    const editorDoc = documentToEditorDoc(document);
    const table = editorDoc.content[0];
    if (table.type !== 'table') {
      throw new Error('Expected table projection');
    }

    expect(table.attrs?.columnWidths).toBeUndefined();
    expect(editorDocToWordCoreBlocks(editorDoc)[0]).toEqual({
      type: 'Table',
      value: {
        rows: [
          {
            cells: [{ blocks: [{ type: 'Paragraph', value: { style: 'body', inlines: [] } }] }]
          }
        ]
      }
    });
    expect(canEditProjectedDocument(document)).toBe(false);
    expect(buildEditorSyncCommands(document, editorDocToWordCoreBlocks(editorDoc))).toEqual([]);
  });

  it('syncs edited table cell text back to word-core table blocks', () => {
    const document: DocumentState = {
      meta: { title: 'Generated test' },
      sections: [
        {
          blocks: [
            {
              type: 'Table',
              value: {
                rows: [
                  {
                    cells: [
                      {
                        blocks: [
                          { type: 'Paragraph', value: { style: 'body', inlines: [{ text: 'Old', marks: [], link: null }] } }
                        ]
                      }
                    ]
                  }
                ]
              }
            }
          ]
        }
      ]
    };
    const editorDoc = documentToEditorDoc(document);
    const table = editorDoc.content[0];
    if (table.type !== 'table') {
      throw new Error('Expected table projection');
    }
    const paragraph = table.content[0].content[0].content[0];
    if (paragraph.type !== 'paragraph') {
      throw new Error('Expected paragraph cell content');
    }
    paragraph.content = [{ type: 'text', text: 'New' }];
    const nextBlocks = editorDocToWordCoreBlocks(editorDoc);

    expect(nextBlocks).toEqual([
      {
        type: 'Table',
        value: {
          rows: [
            {
              cells: [
                {
                  blocks: [
                    {
                      type: 'Paragraph',
                      value: { style: 'body', inlines: [{ text: 'New', marks: [], link: null }] }
                    }
                  ]
                }
              ]
            }
          ]
        }
      }
    ]);
    expect(buildEditorSyncCommands(document, nextBlocks)).toEqual([
      {
        type: 'replace_block',
        section_index: 0,
        block_index: 0,
        block: nextBlocks[0]
      }
    ]);
  });

  it('round-trips formatting, links, and text style inside table cells', () => {
    const document: DocumentState = {
      meta: { title: 'Generated test' },
      sections: [
        {
          blocks: [
            {
              type: 'Table',
              value: {
                rows: [
                  {
                    cells: [
                      {
                        blocks: [
                          {
                            type: 'Paragraph',
                            value: {
                              style: 'quote',
                              format: { alignment: 'center', spacing_after_mm: 4 },
                              inlines: [
                                {
                                  text: 'Linked bold',
                                  marks: ['Bold'],
                                  link: 'https://example.invalid',
                                  style: {
                                    font_family: 'serif',
                                    font_size_pt: 14,
                                    text_color: '#1f2937',
                                    highlight_color: '#fff3bf'
                                  }
                                }
                              ]
                            }
                          }
                        ]
                      }
                    ]
                  }
                ]
              }
            }
          ]
        }
      ]
    };

    const editorDoc = documentToEditorDoc(document);
    expect(editorDocToWordCoreBlocks(editorDoc)).toEqual(document.sections[0].blocks);
  });

  it('preserves untouched source-empty table cells during sync command building', () => {
    const document: DocumentState = {
      meta: { title: 'Generated test' },
      sections: [
        {
          blocks: [
            {
              type: 'Table',
              value: {
                rows: [
                  {
                    cells: [{ blocks: [] }]
                  }
                ]
              }
            }
          ]
        }
      ]
    };

    const editorDoc = documentToEditorDoc(document);
    const table = editorDoc.content[0];
    if (table.type !== 'table') {
      throw new Error('Expected table projection');
    }
    expect(table.content[0].content[0].attrs?.sourceEmpty).toBe(true);

    const nextBlocks = editorDocToWordCoreBlocks(editorDoc);

    expect(nextBlocks).toEqual(document.sections[0].blocks);
    expect(buildEditorSyncCommands(document, nextBlocks)).toEqual([]);
  });

  it('keeps newly inserted empty table paragraphs as cell content', () => {
    expect(
      editorDocToWordCoreBlocks({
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
                    attrs: { unsupported: false },
                    content: [{ type: 'paragraph', attrs: { style: 'body' }, content: [] }]
                  }
                ]
              }
            ]
          }
        ]
      })
    ).toEqual([
      {
        type: 'Table',
        value: {
          rows: [
            {
              cells: [
                {
                  blocks: [{ type: 'Paragraph', value: { style: 'body', inlines: [] } }]
                }
              ]
            }
          ]
        }
      }
    ]);
  });

  it('marks unsupported table-cell content read-only instead of enabling sync', () => {
    const document: DocumentState = {
      meta: { title: 'Generated test' },
      sections: [
        {
          blocks: [
            {
              type: 'Table',
              value: {
                rows: [
                  {
                    cells: [
                      {
                        blocks: [{ type: 'Image', value: { asset_id: 'asset-1', alt_text: 'Diagram' } }]
                      }
                    ]
                  }
                ]
              }
            }
          ]
        }
      ]
    };

    expect(documentToEditorDoc(document).content[0]).toEqual({
      type: 'table',
      content: [
        {
          type: 'table_row',
          content: [
            {
              type: 'table_cell',
              attrs: { unsupported: true },
              content: [
                {
                  type: 'paragraph',
                  attrs: { style: 'body' },
                  content: [{ type: 'text', text: '[Unsupported table cell content preserved read-only]' }]
                }
              ]
            }
          ]
        }
      ]
    });
    expect(documentProjectionWarnings(document)).toEqual([
      'Tables with unsupported or structurally empty content are preserved but read-only in the editor projection.'
    ]);
    expect(canEditProjectedDocument(document)).toBe(false);
    expect(buildEditorSyncCommands(document, [])).toEqual([]);
  });

  it('keeps structurally empty table-cell lists read-only', () => {
    const document: DocumentState = {
      meta: { title: 'Generated test' },
      sections: [
        {
          blocks: [
            {
              type: 'Table',
              value: {
                rows: [
                  {
                    cells: [
                      {
                        blocks: [{ type: 'List', value: { definition_id: '900w-unordered', items: [] } }]
                      }
                    ]
                  }
                ]
              }
            }
          ]
        }
      ]
    };

    expect(documentProjectionWarnings(document)).toEqual([
      'Tables with unsupported or structurally empty content are preserved but read-only in the editor projection.'
    ]);
    expect(canEditProjectedDocument(document)).toBe(false);
    expect(documentToEditorDoc(document).content[0]).toEqual({
      type: 'table',
      content: [
        {
          type: 'table_row',
          content: [
            {
              type: 'table_cell',
              attrs: { unsupported: true },
              content: [
                {
                  type: 'paragraph',
                  attrs: { style: 'body' },
                  content: [{ type: 'text', text: '[Unsupported table cell content preserved read-only]' }]
                }
              ]
            }
          ]
        }
      ]
    });
  });

  it('keeps structurally empty source tables read-only', () => {
    const emptyTable: DocumentState = {
      meta: { title: 'Generated test' },
      sections: [{ blocks: [{ type: 'Table', value: { rows: [] } }] }]
    };
    const emptyRow: DocumentState = {
      meta: { title: 'Generated test' },
      sections: [{ blocks: [{ type: 'Table', value: { rows: [{ cells: [] }] } }] }]
    };

    expect(documentProjectionWarnings(emptyTable)).toEqual([
      'Tables with unsupported or structurally empty content are preserved but read-only in the editor projection.'
    ]);
    expect(documentProjectionWarnings(emptyRow)).toEqual([
      'Tables with unsupported or structurally empty content are preserved but read-only in the editor projection.'
    ]);
    expect(canEditProjectedDocument(emptyTable)).toBe(false);
    expect(canEditProjectedDocument(emptyRow)).toBe(false);
    expect(buildEditorSyncCommands(emptyTable, editorDocToWordCoreBlocks(documentToEditorDoc(emptyTable)))).toEqual([]);
  });

  it('builds document commands for editable projection changes', () => {
    const document: DocumentState = {
      meta: { title: 'Generated test' },
      sections: [
        {
          blocks: [{ type: 'Paragraph', value: { inlines: [{ text: 'Old' }] } }]
        }
      ]
    };

    expect(
      buildEditorSyncCommands(document, [
        { type: 'Paragraph', value: { style: 'body', inlines: [{ text: 'New', marks: [], link: null }] } },
        { type: 'Heading', value: { level: 1, inlines: [{ text: 'Next', marks: [], link: null }] } }
      ])
    ).toEqual([
      {
        type: 'replace_block',
        section_index: 0,
        block_index: 0,
        block: { type: 'Paragraph', value: { style: 'body', inlines: [{ text: 'New', marks: [], link: null }] } }
      },
      {
        type: 'insert_block',
        section_index: 0,
        block_index: 1,
        block: { type: 'Heading', value: { level: 1, inlines: [{ text: 'Next', marks: [], link: null }] } }
      }
    ]);
  });

  it('does not build commands for unchanged projected blocks', () => {
    const document: DocumentState = {
      meta: { title: 'Generated test' },
      sections: [
        {
          blocks: [{ type: 'Paragraph', value: { style: 'body', inlines: [{ text: 'Same', marks: [], link: null }] } }]
        }
      ]
    };

    expect(
      buildEditorSyncCommands(document, [
        { type: 'Paragraph', value: { style: 'body', inlines: [{ text: 'Same', marks: [], link: null }] } }
      ])
    ).toEqual([]);
  });

  it.each([
    {
      type: 'List',
      value: { definition_id: '900w-unordered', items: [{ blocks: [{ type: 'PageBreak' }] }] }
    },
    {
      type: 'Table',
      value: { rows: [{ cells: [{ blocks: [{ type: 'PageBreak' }] }] }] }
    }
  ])('blocks sync commands when a page break is nested in $type', (block) => {
    const document: DocumentState = {
      meta: { title: 'Generated test' },
      sections: [{ blocks: [block] }]
    };

    expect(canEditProjectedDocument(document)).toBe(false);
    expect(JSON.stringify(documentToEditorDoc(document))).not.toContain('page_break');
    expect(buildEditorSyncCommands(document, [])).toEqual([]);
  });
});
