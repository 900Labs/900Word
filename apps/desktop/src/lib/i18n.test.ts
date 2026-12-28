import { describe, expect, it } from 'vitest';
import { localeDirection, translate } from './i18n';

describe('i18n', () => {
  it('localizes the About panel, including version and telemetry', () => {
    const labels = ['about900Word', 'version', 'license', 'documentFormat', 'telemetry', 'off'] as const;
    expect(labels.map(key => translate('es-ES', key))).toEqual([
      'Acerca de 900Word', 'Versión', 'Licencia', 'Formato de documento', 'Telemetría', 'Apagado'
    ]);
    expect(labels.map(key => translate('ar', key))).toEqual([
      'حول 900Word', 'الإصدار', 'الترخيص', 'تنسيق المستند', 'إرسال بيانات الاستخدام', 'متوقف'
    ]);
  });

  it('explains paste, review limits and Writer updates in each editor language', () => {
    for (const locale of ['es-ES', 'ar']) {
      for (const key of ['pastePlainText', 'pasteTitle', 'pasteLabel', 'pasteRecording', 'reviewPasteLimit',
        'reviewDropLimit', 'reviewBoundaryLimit', 'writerIndexHint', 'acceptAll', 'rejectAll', 'recordChanges'] as const) {
        expect(translate(locale, key)).not.toBe(translate('en-US', key));
      }
      expect(translate(locale, 'pasteHint', { shortcut: 'Ctrl+V' })).toContain('Ctrl+V');
    }
  });

  it('localizes the DOCX review warnings and choices', () => {
    for (const locale of ['es-ES', 'ar']) {
      for (const key of ['docxShareReview', 'pendingDocxParagraphBreaks', 'pendingDocxParagraphBreaksAndDeletions',
        'continueDocxExport', 'cancelShare'] as const) {
        expect(translate(locale, key)).not.toBe(translate('en-US', key));
      }
      expect(translate(locale, 'pendingDocxParagraphBreaks')).toContain('ODT');
      expect(translate(locale, 'pendingDocxParagraphBreaksAndDeletions')).toContain('DOCX');
    }
  });

  it('localizes contents and session history controls in both non-English locales', () => {
    expect(translate('es-ES', 'editContents')).toBe('Editar índice');
    expect(translate('es-ES', 'restoreRevision')).toBe('Restaurar');
    expect(translate('ar', 'revisionHistory')).toBe('سجل المراجعات');
    expect(translate('ar', 'entryLabel', { n: 2 })).toBe('البند 2');
    expect(translate('en-US', 'superscript')).toBe('Superscript');
  });

  it('falls back to English for unknown locales', () => {
    expect(translate('unknown', 'save')).toBe('Save');
  });

  it('uses initial Spanish translations', () => {
    expect(translate('es-ES', 'save')).toBe('Guardar');
  });

  it('localizes the editor name and draft protection in both non-English locales', () => {
    expect(translate('es-ES', 'documentEditor')).toBe('Editor de documentos');
    expect(translate('es-ES', 'draftDecisionTitle')).toBe('Cambios sin guardar');
    expect(translate('ar', 'editorReadOnly')).toBe('المحرر للقراءة فقط');
    expect(translate('ar', 'draftDecisionCancel')).toBe('إلغاء');
  });

  it('localizes the date format selector and its default choice', () => {
    expect(translate('en-US', 'dateFieldFormat')).toBe('Date format');
    expect(translate('en-US', 'dateFieldDefault')).toBe('Default');
    expect(translate('es-ES', 'dateFieldFormat')).toBe('Formato de fecha');
    expect(translate('es-ES', 'dateFieldDefault')).toBe('Predeterminado');
    expect(translate('ar', 'dateFieldFormat')).toBe('تنسيق التاريخ');
    expect(translate('ar', 'dateFieldDefault')).toBe('افتراضي');
  });

  it('localizes the even-page header and footer controls', () => {
    expect(translate('en-US', 'differentEvenPages')).toBe('Different even pages');
    expect(translate('es-ES', 'differentEvenPages')).toBe('Diferente en páginas pares');
    expect(translate('es-ES', 'evenHeaderFields')).toBe('Campos del encabezado de página par');
    expect(translate('ar', 'differentEvenPages')).toBe('صفحات زوجية مختلفة');
    expect(translate('ar', 'evenFooterFields')).toBe('حقول تذييل الصفحة الزوجية');
  });

  it('translates the primary writing and insertion controls', () => {
    for (const key of ['pageBreak', 'insertTable', 'insertImage', 'changesPending', 'resumeDocument',
      'footnotePrompt', 'endnotePrompt', 'warningDetails', 'manageTemplates'] as const) {
      for (const locale of ['es-ES', 'ar']) {
        expect(translate(locale, key)).not.toBe(translate('en-US', key));
      }
    }
  });

  it('labels user template library controls with fallback', () => {
    expect(translate('en-US', 'saveTemplate')).toBe('Save Template');
    expect(translate('es-ES', 'deleteTemplate')).toBe('Eliminar plantilla');
    expect(translate('ar', 'templateName')).toBe('Template name');
  });

  it('interpolates status values', () => {
    expect(translate('en-US', 'matchCount', { current: 2, total: 5 })).toBe('2/5');
  });

  it('keeps oversized image guidance generic', () => {
    expect(translate('en-US', 'imageTooLarge')).toBe(
      'Image is too large. Compress or resize it before inserting.'
    );
  });

  it('labels smart typing settings', () => {
    expect(translate('en-US', 'smartTyping')).toBe('Smart typing');
    expect(translate('es-ES', 'smartQuotes')).toBe('Usar comillas tipograficas');
  });

  it('labels accessibility and low-resource settings', () => {
    expect(translate('en-US', 'largeToolbar')).toBe('Large toolbar and controls');
    expect(translate('en-US', 'reducedMotion')).toBe('Reduced motion');
    expect(translate('en-US', 'lowResourceMode')).toBe('Low-resource mode');
    expect(translate('es-ES', 'accessibilityAndPerformance')).toBe('Accesibilidad y rendimiento');
  });

  it('labels settings reset actions in supported locales', () => {
    expect(translate('en-US', 'resetSettings')).toBe('Reset Settings');
    expect(translate('en-US', 'settingsReset')).toBe('Settings reset to defaults');
    expect(translate('es-ES', 'resetSettings')).toBe('Restablecer ajustes');
    expect(translate('es-ES', 'settingsReset')).toBe('Ajustes restablecidos');
    expect(translate('ar', 'resetSettings')).toBe('Reset Settings');
  });

  it('labels the offline dictionary manager in supported locales', () => {
    expect(translate('en-US', 'dictionaryManager')).toBe('Dictionary manager');
    expect(translate('en-US', 'dictionaryOfflineState')).toContain('Offline/local only');
    expect(translate('en-US', 'dictionaryInstallLocal')).toBe('Install local Hunspell dictionary');
    expect(translate('en-US', 'dictionaryAffSelected')).toBe('AFF selected');
    expect(translate('en-US', 'dictionaryDicNotSelected')).toBe('No DIC selected');
    expect(translate('en-US', 'dictionaryInstallUnsupportedFile')).toBe(
      'Dictionary files are unsupported'
    );
    expect(translate('en-US', 'dictionaryRemove')).toBe('Remove');
    expect(translate('en-US', 'dictionaryRemoveSuccess')).toBe('Dictionary removed');
    expect(translate('es-ES', 'dictionarySourceUserFolder')).toBe(
      'Carpeta local de diccionarios del usuario'
    );
    expect(translate('es-ES', 'dictionaryInstallSuccess')).toBe('Diccionario instalado');
    expect(translate('es-ES', 'dictionaryRemoveFailed')).toBe(
      'No se pudo quitar el diccionario'
    );
    expect(translate('ar', 'dictionaryRefresh')).toBe('Refresh');
    expect(translate('ar', 'dictionaryChooseAff')).toBe('Choose AFF');
    expect(translate('ar', 'dictionaryRemove')).toBe('Remove');
    expect(translate('en-US', 'dictionaryUnavailableOption', { languageTag: 'sv-SE' })).toBe(
      'Unavailable (sv-SE)'
    );
  });

  it('labels the personal dictionary manager in supported locales', () => {
    expect(translate('en-US', 'personalDictionary')).toBe('Personal dictionary');
    expect(translate('en-US', 'personalDictionaryWordRemoved', { word: 'qwerty' })).toBe(
      'Removed word from the personal dictionary'
    );
    expect(translate('es-ES', 'personalDictionaryRefresh')).toBe('Actualizar palabras');
    expect(translate('ar', 'personalDictionaryRemove')).toBe('Remove');
  });

  it('labels table cell styling controls', () => {
    expect(translate('en-US', 'tableColumnWidth')).toBe('Column width');
    expect(translate('en-US', 'tableCellBackground')).toBe('Cell fill');
    expect(translate('en-US', 'tableCellAlignment')).toBe('Cell align');
    expect(translate('en-US', 'tableCellBorderHidden')).toBe('Hidden');
    expect(translate('es-ES', 'tableCellUpdated')).toBe('Celda actualizada');
  });

  it('labels expanded stats estimates clearly', () => {
    expect(translate('en-US', 'estimatedPages')).toBe('Estimated pages');
    expect(translate('en-US', 'statsEstimateNote')).toContain('estimates');
  });

  it('provides an RTL smoke locale', () => {
    expect(localeDirection('ar')).toBe('rtl');
  });
});
