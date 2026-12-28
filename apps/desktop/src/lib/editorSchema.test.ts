import { describe, expect, it } from 'vitest';
import { Fragment } from 'prosemirror-model';
import { sanitizeEditorHref } from './editorSecurity';
import {
  supportedBlockTypes,
  supportedImageNodeTypes,
  supportedInlineNodeTypes,
  supportedListNodeTypes,
  supportedMarkTypes,
  supportedSchema,
  supportedTableNodeTypes
} from './editorSchema';

describe('supportedSchema', () => {
  it('contains only word-core projected block nodes plus doc and text', () => {
    expect(Object.keys(supportedSchema.nodes).sort()).toEqual([
      'bullet_list',
      'doc',
      'heading',
      'image',
      'list_item',
      'note_reference',
      'ordered_list',
      'page_break',
      'paragraph',
      'table',
      'table_cell',
      'table_of_contents',
      'table_row',
      'text'
    ]);
    expect(supportedBlockTypes).toEqual(['paragraph', 'heading', 'page_break']);
    expect(supportedListNodeTypes).toEqual(['bullet_list', 'ordered_list', 'list_item']);
    expect(supportedTableNodeTypes).toEqual(['table', 'table_row', 'table_cell']);
    expect(supportedImageNodeTypes).toEqual(['image']);
    expect(supportedInlineNodeTypes).toEqual(['note_reference']);
  });

  it('uses a selectable top-level atom for a page break', () => {
    const pageBreak = supportedSchema.node('page_break');
    const paragraph = supportedSchema.node('paragraph');
    const content = Fragment.fromArray([paragraph, pageBreak]);

    expect(pageBreak.isAtom).toBe(true);
    expect(pageBreak.isLeaf).toBe(true);
    expect(pageBreak.type.spec.selectable).toBe(true);
    expect(pageBreak.type.spec.toDOM?.(pageBreak)).toEqual([
      'div', { 'data-page-break': 'true', role: 'separator' }
    ]);
    expect(supportedSchema.nodes.doc.validContent(content)).toBe(true);
    expect(supportedSchema.nodes.list_item.validContent(content)).toBe(false);
    expect(supportedSchema.nodes.table_cell.validContent(content)).toBe(false);
  });

  it('keeps bounded paragraph boundaries in editor JSON and out of clipboard HTML', () => {
    const before = { id: 'chg-paste', author: 'Field Editor', createdAt: '2026-01-05T10:00:00Z', ordinal: 0 };
    const after = { ...before, ordinal: 1 };
    const paragraph = supportedSchema.nodeFromJSON({
      type: 'paragraph', attrs: { insertedBreakBefore: before, insertedBreakAfter: after }
    });
    expect(paragraph.attrs.insertedBreakBefore).toEqual(before);
    expect(paragraph.attrs.insertedBreakAfter).toEqual(after);
    expect(paragraph.nodeSize).toBe(2);
    expect(paragraph.type.spec.toDOM?.(paragraph)).toEqual(['p', { 'data-style': 'body' }, 0]);

    const attrsFromDom = paragraph.type.spec.parseDOM?.[0]?.getAttrs?.({
      getAttribute: (name: string) => name.startsWith('data-inserted-break') ? JSON.stringify(before) : null
    } as HTMLElement);
    expect(supportedSchema.nodes.paragraph.create(attrsFromDom || null).attrs.insertedBreakBefore).toBeNull();
    expect(supportedSchema.nodes.paragraph.create(attrsFromDom || null).attrs.insertedBreakAfter).toBeNull();

    for (const bad of [{ ...before, id: '../unsafe' }, { ...before, ordinal: 65536 }, { ...before, ordinal: 0.5 }]) {
      expect(() => supportedSchema.nodeFromJSON({
        type: 'paragraph', attrs: { insertedBreakBefore: bad }
      })).toThrow('unsupported tracked paragraph boundary');
    }
  });

  it('contains only word-core inline mark projections', () => {
    expect(Object.keys(supportedSchema.marks).sort()).toEqual([
      'bold',
      'comment',
      'italic',
      'link',
      'strikethrough',
      'subscript',
      'superscript',
      'textStyle',
      'trackedChange',
      'underline'
    ]);
    expect(supportedMarkTypes).toEqual([
      'bold',
      'italic',
      'underline',
      'strikethrough',
      'superscript',
      'subscript',
      'textStyle',
      'link',
      'comment',
      'trackedChange'
    ]);
  });

  it('accepts only bounded local comment marks', () => {
    const doc = supportedSchema.nodeFromJSON({
      type: 'doc',
      content: [
        {
          type: 'paragraph',
          attrs: { style: 'body' },
          content: [{ type: 'text', text: 'Commented', marks: [{ type: 'comment', attrs: { id: 'cmt-abc123' } }] }]
        }
      ]
    });

    expect(doc.firstChild?.firstChild?.marks[0].type.name).toBe('comment');

    const overlapping = supportedSchema.nodeFromJSON({
      type: 'doc',
      content: [
        {
          type: 'paragraph',
          attrs: { style: 'body' },
          content: [
            {
              type: 'text',
              text: 'Overlap',
              marks: [
                { type: 'comment', attrs: { id: 'cmt-first' } },
                { type: 'comment', attrs: { id: 'cmt-second' } }
              ]
            }
          ]
        }
      ]
    });
    expect(overlapping.firstChild?.firstChild?.marks.map((mark) => mark.attrs.id)).toEqual([
      'cmt-first',
      'cmt-second'
    ]);

    expect(() =>
      supportedSchema.nodeFromJSON({
        type: 'doc',
        content: [
          {
            type: 'paragraph',
            attrs: { style: 'body' },
            content: [{ type: 'text', text: 'Unsafe', marks: [{ type: 'comment', attrs: { id: '../bad' } }] }]
          }
        ]
      })
    ).toThrow('unsupported comment id');
  });

  it('accepts only bounded local note reference atoms', () => {
    const doc = supportedSchema.nodeFromJSON({
      type: 'doc',
      content: [
        {
          type: 'paragraph',
          attrs: { style: 'body' },
          content: [
            { type: 'text', text: 'Claim' },
            { type: 'note_reference', attrs: { id: 'note-source', kind: 'footnote', label: '1' } }
          ]
        }
      ]
    });

    expect(doc.firstChild?.child(1).type.name).toBe('note_reference');
    expect(doc.textBetween(0, doc.content.size, '\n')).toBe('Claim1');

    expect(() =>
      supportedSchema.nodeFromJSON({
        type: 'doc',
        content: [
          {
            type: 'paragraph',
            attrs: { style: 'body' },
            content: [{ type: 'note_reference', attrs: { id: '../bad', kind: 'footnote', label: '1' } }]
          }
        ]
      })
    ).toThrow('unsupported note id');
  });

  it('preserves list nodes and direct text style attrs', () => {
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
                  attrs: { style: 'body', align: 'center', lineSpacing: 1500 },
                  content: [
                    {
                      type: 'text',
                      text: 'Styled item',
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
            }
          ]
        }
      ]
    });

    expect(doc.firstChild?.type.name).toBe('bullet_list');
    expect(doc.firstChild?.firstChild?.attrs.level).toBe(2);
  });

  it('accepts only embedded data URLs for image nodes', () => {
    expect(() =>
      supportedSchema.nodeFromJSON({
        type: 'doc',
        content: [
          {
            type: 'image',
            attrs: {
              assetId: 'image-1.png',
              altText: 'Image',
              src: 'https://example.invalid/image.png'
            }
          }
        ]
      })
    ).toThrow('unsupported image source');

    const doc = supportedSchema.nodeFromJSON({
      type: 'doc',
      content: [
        {
          type: 'image',
          attrs: {
            assetId: 'image-1.png',
            altText: 'Image',
            alignment: 'center',
            scalePercent: 90,
            caption: 'Caption',
            src: 'data:image/png;base64,iVBORw0KGgo='
          }
        }
      ]
    });
    expect(doc.child(0).type.name).toBe('image');
    expect(doc.child(0).attrs.alignment).toBe('center');
    expect(doc.child(0).attrs.scalePercent).toBe(90);
    expect(doc.child(0).attrs.caption).toBe('Caption');
    const render = doc.child(0).type.spec.toDOM!;
    expect(render(doc.child(0))).toMatchObject([
      'figure',
      expect.objectContaining({
        'data-scale': '90',
        style: expect.stringContaining('--image-extent: calc(0.9in * var(--editor-zoom, 1))')
      }),
      expect.any(Array), expect.any(Array), expect.any(Array)
    ]);

    expect(() =>
      supportedSchema.nodeFromJSON({
        type: 'doc',
        content: [
          {
            type: 'image',
            attrs: {
              assetId: 'image-1.png',
              alignment: 'float',
              scalePercent: 90
            }
          }
        ]
      })
    ).toThrow('unsupported image alignment');

    expect(() =>
      supportedSchema.nodeFromJSON({
        type: 'doc',
        content: [
          {
            type: 'image',
            attrs: {
              assetId: 'image-1.png',
              alignment: 'inline',
              scalePercent: 300
            }
          }
        ]
      })
    ).toThrow('unsupported image scale');
  });

  it('preserves table nodes with editable paragraph cell content', () => {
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
                    {
                      type: 'paragraph',
                      attrs: { style: 'body' },
                      content: [{ type: 'text', text: 'Cell' }]
                    }
                  ]
                }
              ]
            }
          ]
        }
      ]
    });

    expect(doc.firstChild?.type.name).toBe('table');
    expect(doc.firstChild?.firstChild?.firstChild?.attrs.unsupported).toBe(false);
    expect(doc.firstChild?.firstChild?.firstChild?.attrs.sourceEmpty).toBe(false);
  });

  it('accepts bounded table cell presentation attrs', () => {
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
                  attrs: {
                    unsupported: false,
                    sourceEmpty: false,
                    backgroundColor: '#dcfce7',
                    align: 'right',
                    border: 'hidden'
                  },
                  content: [{ type: 'paragraph', attrs: { style: 'body' }, content: [] }]
                }
              ]
            }
          ]
        }
      ]
    });

    const cell = doc.firstChild?.firstChild?.firstChild;
    expect(cell?.attrs.backgroundColor).toBe('#dcfce7');
    expect(cell?.attrs.align).toBe('right');
    expect(cell?.attrs.border).toBe('hidden');
  });

  it('accepts bounded table column width attrs and rejects unsafe values', () => {
    const doc = supportedSchema.nodeFromJSON({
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
                  attrs: { unsupported: false, sourceEmpty: false },
                  content: [{ type: 'paragraph', attrs: { style: 'body' }, content: [] }]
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

    expect(doc.firstChild?.attrs.columnWidths).toEqual([250, 750]);
    expect(() =>
      supportedSchema.nodeFromJSON({
        type: 'doc',
        content: [
          {
            type: 'table',
            attrs: { columnWidths: ['width:100%'] },
            content: [
              {
                type: 'table_row',
                content: [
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
      })
    ).toThrow('unsupported table column widths');
  });

  it('rejects unsupported table cell presentation attrs', () => {
    expect(() =>
      supportedSchema.nodeFromJSON({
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
                    attrs: { unsupported: false, sourceEmpty: false, backgroundColor: '#fff', align: 'float', border: 'thick' },
                    content: [{ type: 'paragraph', attrs: { style: 'body' }, content: [] }]
                  }
                ]
              }
            ]
          }
        ]
      })
    ).toThrow('unsupported table cell background');
  });

  it('rejects table nodes nested inside list items', () => {
    expect(() =>
      supportedSchema.nodeFromJSON({
        type: 'doc',
        content: [
          {
            type: 'bullet_list',
            content: [
              {
                type: 'list_item',
                content: [
                  { type: 'paragraph', attrs: { style: 'body' }, content: [{ type: 'text', text: 'Item' }] },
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
              }
            ]
          }
        ]
      }).check()
    ).toThrow();
  });

  it('rejects unsupported ProseMirror nodes', () => {
    expect(() =>
      supportedSchema.nodeFromJSON({
        type: 'doc',
        content: [{ type: 'blockquote', content: [{ type: 'paragraph' }] }]
      })
    ).toThrow();
  });

  it('preserves paragraph style attrs and rejects blank style attrs', () => {
    const doc = supportedSchema.nodeFromJSON({
      type: 'doc',
      content: [{ type: 'paragraph', attrs: { style: 'caption' }, content: [{ type: 'text', text: 'Styled' }] }]
    });

    expect(doc.firstChild?.attrs.style).toBe('caption');
    expect(() =>
      supportedSchema.nodeFromJSON({
        type: 'doc',
        content: [{ type: 'paragraph', attrs: { style: ' ' }, content: [{ type: 'text', text: 'Bad' }] }]
      })
    ).toThrow();
  });

  it('accepts safe bookmark attrs and fragment links only', () => {
    const doc = supportedSchema.nodeFromJSON({
      type: 'doc',
      content: [
        {
          type: 'heading',
          attrs: { level: 1, bookmarkId: 'bm-heading' },
          content: [{ type: 'text', text: 'Target' }]
        },
        {
          type: 'paragraph',
          attrs: { style: 'body', bookmarkId: 'bm-body' },
          content: [{ type: 'text', text: 'Jump', marks: [{ type: 'link', attrs: { href: '#bm-heading' } }] }]
        }
      ]
    });

    expect(doc.child(0).attrs.bookmarkId).toBe('bm-heading');
    expect(sanitizeEditorHref('#bm-heading')).toBe('#bm-heading');
    expect(sanitizeEditorHref('#../bad')).toBeUndefined();

    expect(() =>
      supportedSchema.nodeFromJSON({
        type: 'doc',
        content: [{ type: 'paragraph', attrs: { style: 'body', bookmarkId: '../bad' }, content: [] }]
      })
    ).toThrow('unsupported paragraph bookmark');
  });

  it('accepts safe table of contents entries and rejects unsafe targets', () => {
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
        }
      ]
    });

    expect(doc.firstChild?.attrs.entries).toEqual([
      { level: 1, text: 'Overview', target_bookmark_id: 'bm-overview' },
      { level: 3, text: 'Details', target_bookmark_id: 'bm-details' }
    ]);
    expect(() =>
      supportedSchema.nodeFromJSON({
        type: 'doc',
        content: [
          {
            type: 'table_of_contents',
            attrs: {
              title: 'Contents',
              entries: [{ level: 1, text: 'Bad', target_bookmark_id: '../bad' }]
            }
          }
        ]
      })
    ).toThrow('unsupported table of contents entries');
  });

  it('rejects unsafe link schemes before schema projection', () => {
    expect(sanitizeEditorHref('javascript:alert(1)')).toBeUndefined();
    expect(sanitizeEditorHref('file://example.invalid/document.odt')).toBeUndefined();
    expect(sanitizeEditorHref('https://example.invalid')).toBe('https://example.invalid');
  });

  it('rejects unsafe link attrs when loading ProseMirror JSON', () => {
    expect(() =>
      supportedSchema.nodeFromJSON({
        type: 'doc',
        content: [
          {
            type: 'paragraph',
            content: [
              {
                type: 'text',
                text: 'Unsafe',
                marks: [{ type: 'link', attrs: { href: 'javascript:alert(1)' } }]
              }
            ]
          }
        ]
      })
    ).toThrow();
  });

  it('accepts bounded paragraph spacing and indent attrs', () => {
    const doc = supportedSchema.nodeFromJSON({
      type: 'doc',
      content: [
        {
          type: 'paragraph',
          attrs: {
            style: 'body',
            spacingBefore: 12,
            spacingAfter: 6,
            indentStart: 20,
            indentEnd: 8,
            firstLineIndent: 10
          },
          content: [{ type: 'text', text: 'Spaced' }]
        }
      ]
    });

    expect(doc.firstChild?.attrs.spacingBefore).toBe(12);
    expect(doc.firstChild?.attrs.spacingAfter).toBe(6);
    expect(doc.firstChild?.attrs.indentStart).toBe(20);
    expect(doc.firstChild?.attrs.indentEnd).toBe(8);
    expect(doc.firstChild?.attrs.firstLineIndent).toBe(10);
  });

  it('rejects out-of-range paragraph spacing and indent attrs', () => {
    expect(() =>
      supportedSchema.nodeFromJSON({
        type: 'doc',
        content: [{ type: 'paragraph', attrs: { style: 'body', spacingBefore: 500 }, content: [] }]
      })
    ).toThrow('unsupported paragraph spacing before');

    expect(() =>
      supportedSchema.nodeFromJSON({
        type: 'doc',
        content: [{ type: 'paragraph', attrs: { style: 'body', indentStart: -4 }, content: [] }]
      })
    ).toThrow('unsupported paragraph indent start');
  });

  it('accepts known list definition ids and rejects unknown ones', () => {
    const doc = supportedSchema.nodeFromJSON({
      type: 'doc',
      content: [
        {
          type: 'bullet_list',
          attrs: { definitionId: '900w-unordered' },
          content: [{ type: 'list_item', content: [{ type: 'paragraph', attrs: { style: 'body' }, content: [] }] }]
        }
      ]
    });

    expect(doc.firstChild?.attrs.definitionId).toBe('900w-unordered');

    expect(() =>
      supportedSchema.nodeFromJSON({
        type: 'doc',
        content: [
          {
            type: 'ordered_list',
            attrs: { definitionId: '900w-evil' },
            content: [{ type: 'list_item', content: [{ type: 'paragraph', attrs: { style: 'body' }, content: [] }] }]
          }
        ]
      })
    ).toThrow('unsupported ordered list definition');
  });
});
