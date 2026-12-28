import { describe, expect, it } from 'vitest';
import {
  identifyGlobalShortcut,
  isCompositionKeydown,
  isDialogTab,
  isFormFieldTarget,
  normalizeShortcutLabel,
  shortcutLabel,
  shortcutLabels,
  shortcutPlatformFromNavigator,
  tabIndexForKey
} from './keyboardShortcuts';

describe('keyboard shortcut labels', () => {
  it('normalizes primary shortcuts for macOS and non-mac platforms', () => {
    expect(normalizeShortcutLabel({ primary: true, shift: true, key: 'S' }, 'macos')).toBe(
      'Cmd+Shift+S'
    );
    expect(normalizeShortcutLabel({ primary: true, shift: true, key: 'S' }, 'windows')).toBe(
      'Ctrl+Shift+S'
    );
  });

  it('exposes command labels including alternate redo forms', () => {
    expect(shortcutLabel('exportPdf')).toBe('Cmd+Shift+E');
    expect(shortcutLabels('redo')).toEqual(['Cmd+Shift+Z', 'Cmd+Y']);
    expect(shortcutLabels('replace', 'windows')).toEqual(['Ctrl+H']);
    expect(shortcutLabel('heading1')).toBe('Cmd+Option+1');
    expect(shortcutLabel('heading1', 'windows')).toBe('Ctrl+Alt+1');
    expect(shortcutLabel('insertComment')).toBe('Cmd+Option+M');
    expect(shortcutLabel('insertComment', 'windows')).toBe('Ctrl+Alt+M');
  });

  it('detects the current shortcut label platform from browser metadata', () => {
    expect(shortcutPlatformFromNavigator({ platform: 'MacIntel', userAgent: '' })).toBe('macos');
    expect(shortcutPlatformFromNavigator({ platform: 'Win32', userAgent: '' })).toBe('windows');
    expect(shortcutPlatformFromNavigator({ platform: 'Linux x86_64', userAgent: '' })).toBe('linux');
    expect(shortcutPlatformFromNavigator({ platform: '', userAgent: 'Unknown' })).toBe('other');
  });
});

it('reserves primary Enter for a page break outside forms and composition', () => {
  expect(shortcutLabel('pageBreak', 'macos')).toBe('Cmd+Enter');
  expect(shortcutLabel('pageBreak', 'linux')).toBe('Ctrl+Enter');
  for (const modifier of [{ ctrlKey: true }, { metaKey: true }]) {
    const event = { key: 'Enter', ...modifier };
    expect(identifyGlobalShortcut(event)).toBe('pageBreak');
    expect(identifyGlobalShortcut({ ...event, target: { tagName: 'textarea' } })).toBeNull();
    expect(identifyGlobalShortcut({ ...event, isComposing: true })).toBeNull();
    expect(identifyGlobalShortcut({ ...event, shiftKey: true })).toBeNull();
  }
});

describe('dialog navigation', () => {
  it('recognizes forward Tab and WebKitGTK reverse Tab', () => {
    expect(isDialogTab({ key: 'Tab' })).toBe(true);
    expect(isDialogTab({ key: 'Unidentified', code: 'Tab', shiftKey: true })).toBe(true);
  });

  it('leaves other keys and active input methods alone', () => {
    expect(isDialogTab({ key: 'Unidentified', code: 'Enter' })).toBe(false);
    expect(isDialogTab({ key: 'Escape', code: 'Tab' })).toBe(false);
    expect(isDialogTab({ key: 'Tab', isComposing: true })).toBe(false);
    expect(isDialogTab({ key: 'Unidentified', code: 'Tab', keyCode: 229 })).toBe(false);
  });
});

describe('identifyGlobalShortcut', () => {
  it('leaves shortcut-like keys to the input method through composition and commit', () => {
    expect(identifyGlobalShortcut({ key: 'n', metaKey: true, isComposing: true })).toBeNull();
    expect(identifyGlobalShortcut({ key: 'p', ctrlKey: true, isComposing: false, keyCode: 229 })).toBeNull();
    expect(isCompositionKeydown({ isComposing: true })).toBe(true);
    expect(isCompositionKeydown({ keyCode: 229 })).toBe(true);
    expect(isCompositionKeydown({ isComposing: false, keyCode: 13 })).toBe(false);
  });
  it('matches existing formatting and file commands with Cmd or Ctrl', () => {
    expect(identifyGlobalShortcut({ key: 'b', metaKey: true })).toBe('bold');
    expect(identifyGlobalShortcut({ key: 'B', ctrlKey: true })).toBe('bold');
    expect(identifyGlobalShortcut({ key: 's', metaKey: true, shiftKey: true })).toBe('saveDocumentAs');
    expect(identifyGlobalShortcut({ key: 'p', ctrlKey: true })).toBe('printDocument');
  });

  it('matches redo through Shift+Z and Y', () => {
    expect(identifyGlobalShortcut({ key: 'z', metaKey: true, shiftKey: true })).toBe('redo');
    expect(identifyGlobalShortcut({ key: 'y', ctrlKey: true })).toBe('redo');
  });

  it('uses physical digit keys for headings and list shortcuts', () => {
    expect(identifyGlobalShortcut({ key: 'Unidentified', code: 'Digit1', metaKey: true, altKey: true })).toBe(
      'heading1'
    );
    expect(identifyGlobalShortcut({ key: '1', code: 'Digit1', altKey: true })).toBeNull();
    expect(identifyGlobalShortcut({ key: '&', code: 'Digit7', metaKey: true, shiftKey: true })).toBe(
      'numberedList'
    );
    expect(identifyGlobalShortcut({ key: '*', code: 'Digit8', ctrlKey: true, shiftKey: true })).toBe(
      'bulletList'
    );
  });

  it('matches replace and export PDF shortcuts', () => {
    expect(identifyGlobalShortcut({ key: 'Unidentified', code: 'KeyF', metaKey: true, altKey: true })).toBe(
      'replace'
    );
    expect(identifyGlobalShortcut({ key: 'h', ctrlKey: true })).toBe('replace');
    expect(identifyGlobalShortcut({ key: 'm', metaKey: true, altKey: true })).toBe('insertComment');
    expect(identifyGlobalShortcut({ key: 'Unidentified', code: 'KeyM', ctrlKey: true, altKey: true })).toBe(
      'insertComment'
    );
    expect(identifyGlobalShortcut({ key: 'e', metaKey: true, shiftKey: true })).toBe('exportPdf');
  });

  it('guards editor-destructive shortcuts while typing in form fields', () => {
    const input = { tagName: 'INPUT' };
    expect(isFormFieldTarget(input)).toBe(true);
    expect(identifyGlobalShortcut({ key: 'b', metaKey: true, target: input })).toBeNull();
    expect(identifyGlobalShortcut({ key: 'z', metaKey: true, target: input })).toBeNull();
    expect(identifyGlobalShortcut({ key: 'y', ctrlKey: true, target: input })).toBeNull();
    expect(identifyGlobalShortcut({ key: 'n', metaKey: true, target: input })).toBeNull();
    expect(identifyGlobalShortcut({ key: 'o', metaKey: true, target: input })).toBeNull();
    expect(identifyGlobalShortcut({ key: 's', metaKey: true, target: input })).toBe('saveDocument');
    expect(identifyGlobalShortcut({ key: 's', metaKey: true, shiftKey: true, target: input })).toBe(
      'saveDocumentAs'
    );
    expect(identifyGlobalShortcut({ key: 'f', metaKey: true, target: input })).toBe('find');
    expect(identifyGlobalShortcut({ key: 'm', metaKey: true, altKey: true, target: input })).toBeNull();
  });

  it('guards shortcuts in textareas and selects', () => {
    expect(identifyGlobalShortcut({ key: 'k', metaKey: true, target: { tagName: 'TEXTAREA' } })).toBeNull();
    expect(
      identifyGlobalShortcut({ key: '1', code: 'Digit1', altKey: true, target: { tagName: 'SELECT' } })
    ).toBeNull();
  });
});

describe('tabIndexForKey', () => {
  it('uses the visual arrow direction and wraps at either end', () => {
    expect(tabIndexForKey('ArrowLeft', 0, 5, 'ltr')).toBe(4);
    expect(tabIndexForKey('ArrowRight', 4, 5, 'ltr')).toBe(0);
    expect(tabIndexForKey('ArrowLeft', 4, 5, 'rtl')).toBe(0);
    expect(tabIndexForKey('ArrowRight', 0, 5, 'rtl')).toBe(4);
  });

  it('moves to an endpoint or lets other keys proceed normally', () => {
    expect(tabIndexForKey('Home', 2, 5, 'rtl')).toBe(0);
    expect(tabIndexForKey('End', 2, 5, 'ltr')).toBe(4);
    expect(tabIndexForKey('Tab', 2, 5, 'ltr')).toBeUndefined();
    expect(tabIndexForKey('Enter', 2, 5, 'rtl')).toBeUndefined();
  });
});
