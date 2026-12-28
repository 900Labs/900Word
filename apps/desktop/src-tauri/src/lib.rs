use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Component, Path, PathBuf};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Mutex,
};
use std::time::{SystemTime, UNIX_EPOCH};
use tauri::{Emitter, Manager, State};
use word_core::{
    AssetRef, Block, Document, DocumentCommand, DocumentError, DocumentStats, Heading, ImageBlock,
    ImagePresentation, Inline, ListBlock, ListItem, Paragraph, StyleId, Table, TableCell, TableRow,
    UndoStack,
};
use word_export::{PdfExportOptions, PdfPageRange};
use word_spell::{DictionaryInfo, SpellIssue};

#[cfg(target_os = "macos")]
mod macos_termination;
mod printing;

const MAX_DOCUMENT_BYTES: u64 = 32 * 1024 * 1024;
const MAX_IMAGE_BYTES: u64 = 8 * 1024 * 1024;
const MAX_IMAGE_DIMENSION: u32 = 16384;
const MAX_IMAGE_PIXELS: u64 = 64_000_000;
const IMAGE_TOO_LARGE_ERROR: &str = "image file is too large";
const MAX_RECENT_DOCUMENTS: usize = 5;
const RECOVERY_DIR_NAME: &str = "900word-recovery";
const RECOVERY_STORAGE_ERROR: &str = "recovery storage is unavailable";
const RECOVERY_SNAPSHOTS_PER_DOCUMENT: usize = 3;
const MAX_RECOVERY_SNAPSHOTS: usize = 20;
const MAX_RECOVERY_TOKEN_LEN: usize = 96;
const HISTORY_TOKEN_PREFIX: &str = "history-";
const HISTORY_ENTRY_UNAVAILABLE: &str = "document history entry is unavailable";
const USER_DICTIONARY_DIR_NAME: &str = "dictionaries";
const USER_TEMPLATE_DIR_NAME: &str = "templates";
const USER_TEMPLATE_ID_PREFIX: &str = "user-template-v1-";
const USER_TEMPLATE_DESCRIPTION: &str = "Saved local ODT template";
const USER_TEMPLATE_SOURCE: &str = "Local user template";
const GENERATED_TEMPLATE_SOURCE: &str = "Generated template";
const USER_TEMPLATE_DEFAULT_NAME: &str = "User Template";
const MAX_USER_TEMPLATE_NAME_CHARS: usize = 64;
const MAX_USER_TEMPLATE_METADATA_BYTES: u64 = 4 * 1024;
const MAX_USER_TEMPLATES: usize = 64;
const TEMPLATE_UNAVAILABLE_ERROR: &str = "template is unavailable";
const TEMPLATE_STORAGE_ERROR: &str = "template storage is unavailable";
const SETTINGS_FILE_NAME: &str = "settings.json";
const MAX_SETTINGS_BYTES: u64 = 64 * 1024;
const FALLBACK_LANGUAGE_TAG: &str = "en-US";
const PROTECTED_ODT_ERROR: &str =
    "original ODT is protected because some content could not be preserved; use Save As with a different name";
const MAIN_WINDOW: &str = "main";
const DOCUMENT_EXIT_EVENT: &str = "document-exit-requested";

#[cfg(target_os = "macos")]
const QUIT_MENU_ID: &str = "quit-document-window";

#[derive(Debug, Default)]
struct AppState {
    session: Mutex<DocumentSession>,
    exit_approved: AtomicBool,
}

#[derive(Debug)]
struct DocumentSession {
    document: Document,
    undo: UndoStack,
    current_path: Option<PathBuf>,
    protected_odt_path: Option<PathBuf>,
    dirty: bool,
    recent_documents: Vec<RecentEntry>,
    next_recent_id: u64,
}

impl Default for DocumentSession {
    fn default() -> Self {
        Self {
            document: Document::new_untitled(),
            undo: UndoStack::default(),
            current_path: None,
            protected_odt_path: None,
            dirty: false,
            recent_documents: Vec::new(),
            next_recent_id: 1,
        }
    }
}

impl DocumentSession {
    fn replace(&mut self, document: Document, dirty: bool) -> Document {
        self.document = document;
        self.undo = UndoStack::default();
        self.current_path = None;
        self.protected_odt_path = None;
        self.dirty = dirty;
        self.document.clone()
    }

    fn open_odt(&mut self, path: PathBuf) -> Result<Document, String> {
        let document = read_document_from_path(&path)?;
        let (path, protected_path) = if document.warnings.is_empty() {
            (path, None)
        } else {
            let canonical_path = fs::canonicalize(&path).map_err(safe_io_error)?;
            (canonical_path.clone(), Some(canonical_path))
        };
        let document = self.replace(document, false);
        self.protected_odt_path = protected_path;
        self.current_path = Some(path.clone());
        remember_recent_path(self, path);
        Ok(document)
    }

    fn save_odt(
        &mut self,
        path: PathBuf,
        recovery_root: &Path,
    ) -> Result<DocumentFileState, String> {
        if self.is_protected_odt_destination(&path)? {
            return Err(PROTECTED_ODT_ERROR.to_string());
        }

        write_document_to_path(&self.document, &path)?;
        self.current_path = Some(path.clone());
        self.dirty = false;
        remember_recent_path(self, path);
        Ok(document_file_state_from_session(self, recovery_root))
    }

    fn is_protected_odt_destination(&self, path: &Path) -> Result<bool, String> {
        let Some(protected) = &self.protected_odt_path else {
            return Ok(false);
        };
        if path == protected {
            return Ok(true);
        }
        match fs::canonicalize(path) {
            Ok(destination) => {
                Ok(destination == *protected || aliases_same_file(protected, &destination))
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(error) => Err(safe_io_error(error)),
        }
    }

    fn apply_commands(&mut self, commands: Vec<DocumentCommand>) -> Result<Document, String> {
        let changed = self
            .undo
            .apply_commands(&mut self.document, commands)
            .map_err(|error| error.to_string())?;
        self.dirty |= changed;
        Ok(self.document.clone())
    }

    fn list_history(&self) -> Vec<DocumentHistorySummary> {
        self.undo
            .history_entries()
            .map(|entry| DocumentHistorySummary {
                token: format!("{HISTORY_TOKEN_PREFIX}{:016x}", entry.id),
                modified_at: entry.modified_at.to_string(),
                word_count: entry.stats.word_count,
                block_count: entry.stats.block_count,
                preview: entry.preview.to_string(),
            })
            .collect()
    }

    fn restore_history(&mut self, token: &str) -> Result<Document, String> {
        let id = token
            .strip_prefix(HISTORY_TOKEN_PREFIX)
            .filter(|value| value.len() == 16)
            .and_then(|value| u64::from_str_radix(value, 16).ok())
            .ok_or_else(|| HISTORY_ENTRY_UNAVAILABLE.to_string())?;
        if !self.undo.restore_history(&mut self.document, id) {
            return Err(HISTORY_ENTRY_UNAVAILABLE.to_string());
        }
        self.dirty = true;
        Ok(self.document.clone())
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum DocumentExitAction {
    Close,
    Quit,
}

#[derive(Debug, Clone)]
struct RecentEntry {
    token: String,
    path: PathBuf,
    label: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Settings {
    #[serde(default)]
    pub telemetry_enabled: bool,
    #[serde(default)]
    pub language_tag: String,
    #[serde(default)]
    pub ui_locale: String,
    #[serde(default)]
    pub high_contrast: bool,
    #[serde(default)]
    pub large_toolbar: bool,
    #[serde(default)]
    pub reduced_motion: bool,
    #[serde(default)]
    pub low_resource: bool,
    #[serde(default)]
    pub smart_typing: SmartTypingSettings,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SmartTypingSettings {
    #[serde(default)]
    pub capitalize_sentences: bool,
    #[serde(default)]
    pub smart_quotes: bool,
    #[serde(default)]
    pub smart_dashes: bool,
    #[serde(default)]
    pub typo_replacements: bool,
    #[serde(default)]
    pub list_triggers: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RecentDocumentSummary {
    pub token: String,
    pub label: String,
    pub is_current: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct DocumentHistorySummary {
    pub token: String,
    pub modified_at: String,
    pub word_count: usize,
    pub block_count: usize,
    pub preview: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RecoveryDocumentSummary {
    pub token: String,
    pub label: String,
    pub modified_unix_seconds: u64,
    pub byte_len: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct RecoveryTokenParts {
    document_key: String,
}

#[derive(Debug, Clone)]
struct RecoverySnapshotEntry {
    token: String,
    document_key: String,
    path: PathBuf,
    modified_sort_key: u128,
    modified_unix_seconds: u64,
    byte_len: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DocumentFileState {
    pub has_current_path: bool,
    pub overwrite_protected: bool,
    pub dirty: bool,
    pub recent_documents: Vec<RecentDocumentSummary>,
    pub recovery_documents: Vec<RecoveryDocumentSummary>,
    pub recovery_warning: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TemplateSummary {
    pub id: String,
    pub name: String,
    pub description: String,
    pub source: String,
    pub is_user: bool,
    pub deletable: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct UserTemplateMetadata {
    id: String,
    name: String,
}

#[derive(Debug, Clone)]
struct UserTemplateEntry {
    metadata: UserTemplateMetadata,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SpellCheckResult {
    pub language_tag: String,
    pub dictionary_display_name: String,
    pub issues: Vec<SpellIssue>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExportFileResult {
    pub format: String,
    pub byte_len: u64,
    pub warnings: Vec<ExportWarning>,
    pub encoding_replacement_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExportWarning {
    pub codepoint: u32,
    pub count: usize,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PdfExportRequest {
    #[serde(default)]
    pub page_start: Option<usize>,
    #[serde(default)]
    pub page_end: Option<usize>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            telemetry_enabled: false,
            language_tag: FALLBACK_LANGUAGE_TAG.to_string(),
            ui_locale: "en-US".to_string(),
            high_contrast: false,
            large_toolbar: false,
            reduced_motion: false,
            low_resource: false,
            smart_typing: SmartTypingSettings::default(),
        }
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    desktop_builder()
        .build(tauri::generate_context!())
        .expect("error while building 900Word")
        .run(handle_run_event);
}

pub fn desktop_builder() -> tauri::Builder<tauri::Wry> {
    let builder = printing::configure(tauri::Builder::default())
        .manage(AppState::default())
        .plugin(tauri_plugin_dialog::init())
        .on_window_event(|window, event| {
            if window.label() == MAIN_WINDOW {
                if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                    api.prevent_close();
                    let _ =
                        window.emit_to(MAIN_WINDOW, DOCUMENT_EXIT_EVENT, DocumentExitAction::Close);
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            complete_document_exit,
            new_document,
            new_document_from_template,
            list_templates,
            save_current_document_as_template,
            delete_user_template,
            open_document,
            open_docx_document,
            open_recent_document,
            save_document,
            save_document_as,
            autosave_document,
            get_document_file_state,
            list_recovery_documents,
            recover_document,
            discard_recovery,
            get_document_state,
            list_document_history,
            restore_document_history,
            apply_document_command,
            apply_document_commands,
            import_image,
            undo,
            redo,
            get_document_stats,
            export_txt,
            export_html,
            export_pdf,
            export_txt_to_path,
            export_html_to_path,
            export_pdf_to_path,
            export_docx_to_path,
            prepare_print_html,
            printing::print_document,
            check_spelling,
            add_to_personal_dictionary,
            list_personal_dictionary_words,
            remove_from_personal_dictionary,
            list_dictionaries,
            install_user_dictionary,
            remove_user_dictionary,
            get_settings,
            update_settings,
            reset_settings,
        ]);
    #[cfg(target_os = "macos")]
    let builder = builder
        .plugin(macos_termination::plugin())
        .menu(document_menu)
        .on_menu_event(|app, event| {
            if event.id() == QUIT_MENU_ID {
                app.exit(0);
            }
        });
    builder
}

#[cfg(target_os = "macos")]
fn document_menu(app: &tauri::AppHandle) -> tauri::Result<tauri::menu::Menu<tauri::Wry>> {
    use tauri::menu::{Menu, MenuItem};

    // The predefined Quit item calls AppKit directly, without a Tauri exit request.
    // Preserve the rest of the default menu and route Cmd-Q through our exit guard.
    let menu = Menu::default(app)?;
    let items = menu.items()?;
    let app_menu = items
        .first()
        .and_then(tauri::menu::MenuItemKind::as_submenu)
        .ok_or_else(|| std::io::Error::other("default application menu is missing"))?;
    let app_items = app_menu.items()?;
    let default_quit = app_items
        .last()
        .and_then(tauri::menu::MenuItemKind::as_predefined_menuitem)
        .ok_or_else(|| std::io::Error::other("default Quit menu item is missing"))?;
    let quit = MenuItem::with_id(app, QUIT_MENU_ID, default_quit.text()?, true, Some("Cmd+Q"))?;
    app_menu.remove_at(app_items.len() - 1)?;
    app_menu.append(&quit)?;
    Ok(menu)
}

pub fn handle_run_event(app: &tauri::AppHandle, event: tauri::RunEvent) {
    if let tauri::RunEvent::ExitRequested { api, code, .. } = event {
        let Some(window) = app.get_webview_window(MAIN_WINDOW) else {
            return;
        };
        if code.is_some()
            && app
                .state::<AppState>()
                .exit_approved
                .swap(false, Ordering::AcqRel)
        {
            return;
        }
        api.prevent_exit();
        let _ = window.emit_to(MAIN_WINDOW, DOCUMENT_EXIT_EVENT, DocumentExitAction::Quit);
    }
}

#[tauri::command]
fn complete_document_exit(
    action: DocumentExitAction,
    window: tauri::WebviewWindow,
    state: State<'_, AppState>,
) -> Result<(), String> {
    if window.label() != MAIN_WINDOW {
        return Err("only the document window can complete an exit request".to_string());
    }
    #[cfg(target_os = "macos")]
    printing::close(window.app_handle());
    match action {
        DocumentExitAction::Close => window
            .destroy()
            .map_err(|_| "document window could not be closed".to_string()),
        DocumentExitAction::Quit => {
            state.exit_approved.store(true, Ordering::Release);
            window.app_handle().exit(0);
            Ok(())
        }
    }
}

#[tauri::command]
fn new_document(state: State<'_, AppState>) -> Result<Document, String> {
    Ok(lock_session(&state)?.replace(Document::new_untitled(), false))
}

#[tauri::command]
fn new_document_from_template(
    template_id: String,
    state: State<'_, AppState>,
    app: tauri::AppHandle,
) -> Result<Document, String> {
    let document = build_template_document(&template_id).or_else(|_| {
        let user_root = user_template_dir(&app)?;
        ensure_user_template_dir(&user_root)?;
        read_user_template_document_from_dir(&template_id, &user_root)
    })?;
    Ok(lock_session(&state)?.replace(document, false))
}

#[tauri::command]
fn list_templates(app: tauri::AppHandle) -> Vec<TemplateSummary> {
    let Ok(user_root) = user_template_dir(&app) else {
        return template_summaries();
    };
    list_templates_resilient_with_user_root(&user_root)
}

#[tauri::command]
fn save_current_document_as_template(
    display_name: String,
    state: State<'_, AppState>,
    app: tauri::AppHandle,
) -> Result<TemplateSummary, String> {
    let document = {
        let session = lock_session(&state)?;
        session.document.clone()
    };
    let user_root = user_template_dir(&app)?;
    ensure_user_template_dir(&user_root)?;
    save_user_template_document_to_dir(&document, &display_name, &user_root)
}

#[tauri::command]
fn delete_user_template(template_id: String, app: tauri::AppHandle) -> Result<(), String> {
    if is_generated_template_id(&template_id) {
        return Err("template cannot be deleted".to_string());
    }
    let user_root = user_template_dir(&app)?;
    ensure_user_template_dir(&user_root)?;
    delete_user_template_from_dir(&template_id, &user_root)
}

#[tauri::command]
fn open_document(path: String, state: State<'_, AppState>) -> Result<Document, String> {
    let path = validate_path(&path, "odt")?;
    lock_session(&state)?.open_odt(path)
}

#[tauri::command]
fn open_docx_document(path: String, state: State<'_, AppState>) -> Result<Document, String> {
    let path = validate_path(&path, "docx")?;
    let document = read_docx_document_from_path(&path)?;

    Ok(lock_session(&state)?.replace(document, true))
}

#[tauri::command]
fn open_recent_document(token: String, state: State<'_, AppState>) -> Result<Document, String> {
    let mut session = lock_session(&state)?;
    let path = session
        .recent_documents
        .iter()
        .find(|entry| entry.token == token)
        .map(|entry| entry.path.clone())
        .ok_or_else(|| "recent document is unavailable".to_string())?;
    session.open_odt(path)
}

#[tauri::command]
fn save_document(state: State<'_, AppState>) -> Result<DocumentFileState, String> {
    let mut session = lock_session(&state)?;
    let path = session
        .current_path
        .clone()
        .ok_or_else(|| "no current document path; use save_document_as".to_string())?;
    session.save_odt(path, &recovery_dir())
}

#[tauri::command]
fn save_document_as(path: String, state: State<'_, AppState>) -> Result<DocumentFileState, String> {
    let path = validate_path(&path, "odt")?;
    lock_session(&state)?.save_odt(path, &recovery_dir())
}

#[tauri::command]
fn autosave_document(state: State<'_, AppState>) -> Result<RecoveryDocumentSummary, String> {
    let session = lock_session(&state)?;
    write_recovery_document(&session.document)
}

#[tauri::command]
fn get_document_file_state(state: State<'_, AppState>) -> Result<DocumentFileState, String> {
    let session = lock_session(&state)?;
    Ok(document_file_state_from_session(&session, &recovery_dir()))
}

#[tauri::command]
fn list_recovery_documents() -> Result<Vec<RecoveryDocumentSummary>, String> {
    list_recovery_documents_from_disk()
}

#[tauri::command]
fn recover_document(token: String, state: State<'_, AppState>) -> Result<Document, String> {
    let mut session = lock_session(&state)?;
    recover_document_from_dir(&token, &recovery_dir(), &mut session)
}

#[tauri::command]
fn discard_recovery(token: String) -> Result<(), String> {
    discard_recovery_from_dir(&token, &recovery_dir())
}

fn discard_recovery_from_dir(token: &str, dir: &Path) -> Result<(), String> {
    let path = recovery_path_for_token_in_dir(token, dir)?;
    if !recovery_directory_exists(dir)? {
        return Ok(());
    }
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(safe_io_error(error)),
    }
}

#[tauri::command]
fn get_document_state(state: State<'_, AppState>) -> Result<Document, String> {
    let session = lock_session(&state)?;
    Ok(session.document.clone())
}

#[tauri::command]
async fn list_document_history(
    state: State<'_, AppState>,
) -> Result<Vec<DocumentHistorySummary>, String> {
    Ok(lock_session(&state)?.list_history())
}

#[tauri::command]
fn restore_document_history(token: String, state: State<'_, AppState>) -> Result<Document, String> {
    lock_session(&state)?.restore_history(&token)
}

#[tauri::command]
fn apply_document_command(
    command: DocumentCommand,
    state: State<'_, AppState>,
) -> Result<Document, String> {
    lock_session(&state)?.apply_commands(vec![command])
}

#[tauri::command]
fn apply_document_commands(
    commands: Vec<DocumentCommand>,
    state: State<'_, AppState>,
) -> Result<Document, String> {
    lock_session(&state)?.apply_commands(commands)
}

#[tauri::command]
fn import_image(
    path: String,
    section_index: Option<usize>,
    block_index: Option<usize>,
    state: State<'_, AppState>,
) -> Result<Document, String> {
    let path = validate_image_path(&path)?;
    let mut session = lock_session(&state)?;
    import_image_into_session(&mut session, &path, section_index, block_index)
}

#[tauri::command]
fn undo(state: State<'_, AppState>) -> Result<Document, String> {
    let mut session = lock_session(&state)?;
    let DocumentSession {
        undo,
        document,
        dirty,
        ..
    } = &mut *session;
    undo.undo(document)
        .map_err(|err: DocumentError| err.to_string())?;
    *dirty = true;
    Ok(document.clone())
}

#[tauri::command]
fn redo(state: State<'_, AppState>) -> Result<Document, String> {
    let mut session = lock_session(&state)?;
    let DocumentSession {
        undo,
        document,
        dirty,
        ..
    } = &mut *session;
    undo.redo(document)
        .map_err(|err: DocumentError| err.to_string())?;
    *dirty = true;
    Ok(document.clone())
}

#[tauri::command]
fn get_document_stats(state: State<'_, AppState>) -> Result<DocumentStats, String> {
    let session = lock_session(&state)?;
    Ok(session.document.stats())
}

#[tauri::command]
fn export_txt(state: State<'_, AppState>) -> Result<String, String> {
    let session = lock_session(&state)?;
    word_export::export_txt(&session.document).map_err(|err| err.to_string())
}

#[tauri::command]
fn export_html(state: State<'_, AppState>) -> Result<String, String> {
    let session = lock_session(&state)?;
    word_export::export_html(&session.document).map_err(|err| err.to_string())
}

#[tauri::command]
fn export_pdf(
    options: Option<PdfExportRequest>,
    state: State<'_, AppState>,
) -> Result<Vec<u8>, String> {
    let session = lock_session(&state)?;
    let options = pdf_export_options_from_request(options)?;
    word_export::export_pdf_with_options(&session.document, options)
        .map(|result| result.bytes)
        .map_err(safe_pdf_export_error)
}

#[tauri::command]
fn export_txt_to_path(
    path: String,
    state: State<'_, AppState>,
) -> Result<ExportFileResult, String> {
    let path = validate_path(&path, "txt")?;
    let session = lock_session(&state)?;
    let text = word_export::export_txt(&session.document).map_err(|err| err.to_string())?;
    write_export_bytes_to_path("txt", &path, text.as_bytes())
}

#[tauri::command]
fn export_html_to_path(
    path: String,
    state: State<'_, AppState>,
) -> Result<ExportFileResult, String> {
    let path = validate_path(&path, "html")?;
    let session = lock_session(&state)?;
    let html = word_export::export_html(&session.document).map_err(|err| err.to_string())?;
    write_export_bytes_to_path("html", &path, html.as_bytes())
}

#[tauri::command]
fn export_pdf_to_path(
    path: String,
    options: Option<PdfExportRequest>,
    state: State<'_, AppState>,
) -> Result<ExportFileResult, String> {
    let path = validate_path(&path, "pdf")?;
    let session = lock_session(&state)?;
    let options = pdf_export_options_from_request(options)?;
    write_pdf_to_path(&session.document, options, &path)
}

#[tauri::command]
fn export_docx_to_path(
    path: String,
    state: State<'_, AppState>,
) -> Result<ExportFileResult, String> {
    let path = validate_path(&path, "docx")?;
    let session = lock_session(&state)?;
    let docx = word_docx::write_docx_bytes(&session.document).map_err(safe_docx_export_error)?;
    write_export_bytes_to_path("docx", &path, &docx)
}

#[tauri::command]
fn prepare_print_html(state: State<'_, AppState>) -> Result<String, String> {
    let session = lock_session(&state)?;
    word_export::export_print_html(&session.document).map_err(|err| err.to_string())
}

#[tauri::command]
fn check_spelling(
    text: String,
    language_tag: String,
    app: tauri::AppHandle,
) -> Result<SpellCheckResult, String> {
    let user_root = user_dictionary_dir(&app)?;
    ensure_user_dictionary_dir(&user_root)?;
    check_spelling_with_root(&text, &language_tag, &user_root)
}

#[tauri::command]
fn add_to_personal_dictionary(
    word: String,
    language_tag: String,
    app: tauri::AppHandle,
) -> Result<(), String> {
    let user_root = user_dictionary_dir(&app)?;
    ensure_user_dictionary_dir(&user_root)?;
    word_spell::add_personal_word(&user_root, &language_tag, &word).map_err(|err| err.to_string())
}

#[tauri::command]
fn list_personal_dictionary_words(
    language_tag: String,
    app: tauri::AppHandle,
) -> Result<Vec<String>, String> {
    let user_root = user_dictionary_dir(&app)?;
    ensure_user_dictionary_dir(&user_root)?;
    list_personal_dictionary_words_with_root(&language_tag, &user_root)
}

#[tauri::command]
fn remove_from_personal_dictionary(
    word: String,
    language_tag: String,
    app: tauri::AppHandle,
) -> Result<Vec<String>, String> {
    let user_root = user_dictionary_dir(&app)?;
    ensure_user_dictionary_dir(&user_root)?;
    remove_personal_dictionary_word_with_root(&word, &language_tag, &user_root)
}

#[tauri::command]
fn list_dictionaries(app: tauri::AppHandle) -> Result<Vec<DictionaryInfo>, String> {
    let user_root = user_dictionary_dir(&app)?;
    ensure_user_dictionary_dir(&user_root)?;
    Ok(word_spell::list_dictionaries_with_user_root(&user_root))
}

#[tauri::command]
fn install_user_dictionary(
    language_tag: String,
    aff_path: String,
    dic_path: String,
    app: tauri::AppHandle,
) -> Result<DictionaryInfo, String> {
    let user_root = user_dictionary_dir(&app)?;
    ensure_user_dictionary_dir(&user_root)?;
    install_user_dictionary_with_root(&language_tag, &aff_path, &dic_path, &user_root)
}

#[tauri::command]
fn remove_user_dictionary(language_tag: String, app: tauri::AppHandle) -> Result<(), String> {
    let user_root = user_dictionary_dir(&app)?;
    ensure_user_dictionary_dir(&user_root)?;
    remove_user_dictionary_with_root(&language_tag, &user_root)
}

#[tauri::command]
fn get_settings(app: tauri::AppHandle) -> Settings {
    let Ok(path) = settings_path(&app) else {
        return Settings::default();
    };
    load_settings_from_path(&path)
}

#[tauri::command]
fn update_settings(settings: Settings, app: tauri::AppHandle) -> Result<Settings, String> {
    let path = settings_path(&app)?;
    save_settings_to_path(&path, settings)
}

#[tauri::command]
fn reset_settings(app: tauri::AppHandle) -> Result<Settings, String> {
    let path = settings_path(&app)?;
    reset_settings_at_path(&path)
}

fn sanitize_settings(settings: Settings) -> Settings {
    Settings {
        telemetry_enabled: false,
        language_tag: normalize_language_setting(&settings.language_tag),
        ui_locale: normalize_ui_locale(&settings.ui_locale),
        high_contrast: settings.high_contrast,
        large_toolbar: settings.large_toolbar,
        reduced_motion: settings.reduced_motion,
        low_resource: settings.low_resource,
        smart_typing: settings.smart_typing,
    }
}

fn settings_path(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    app.path()
        .app_data_dir()
        .map(|path| path.join(SETTINGS_FILE_NAME))
        .map_err(|_| "settings storage is unavailable".to_string())
}

fn load_settings_from_path(path: &Path) -> Settings {
    try_load_settings_from_path(path).unwrap_or_default()
}

fn try_load_settings_from_path(path: &Path) -> Result<Settings, String> {
    let metadata = match fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(Settings::default());
        }
        Err(error) => return Err(safe_settings_io_error(error)),
    };
    let file_type = metadata.file_type();
    if file_type.is_symlink() || !file_type.is_file() || metadata.len() > MAX_SETTINGS_BYTES {
        return Ok(Settings::default());
    }

    let bytes = fs::read(path).map_err(safe_settings_io_error)?;
    serde_json::from_slice::<Settings>(&bytes)
        .map(sanitize_settings)
        .map_err(|_| "settings could not be read".to_string())
}

fn save_settings_to_path(path: &Path, settings: Settings) -> Result<Settings, String> {
    let settings = sanitize_settings(settings);
    ensure_private_settings_parent(path)?;
    let bytes = serde_json::to_vec_pretty(&settings)
        .map_err(|_| "settings could not be saved".to_string())?;
    write_bytes_atomically(path, &bytes, true)
        .map_err(|_| "settings could not be saved".to_string())?;
    Ok(settings)
}

fn reset_settings_at_path(path: &Path) -> Result<Settings, String> {
    save_settings_to_path(path, Settings::default())
}

fn ensure_private_settings_parent(path: &Path) -> Result<(), String> {
    let parent = path
        .parent()
        .filter(|value| !value.as_os_str().is_empty())
        .ok_or_else(|| "settings storage is unavailable".to_string())?;
    fs::create_dir_all(parent).map_err(safe_settings_io_error)?;
    let metadata = fs::symlink_metadata(parent).map_err(safe_settings_io_error)?;
    if metadata.file_type().is_symlink() || !metadata.file_type().is_dir() {
        return Err("settings storage is unavailable".to_string());
    }
    set_private_directory_permissions(parent)
        .map_err(|_| "settings storage is unavailable".to_string())
}

fn safe_settings_io_error(error: std::io::Error) -> String {
    match error.kind() {
        std::io::ErrorKind::PermissionDenied => "permission denied".to_string(),
        _ => "settings storage is unavailable".to_string(),
    }
}

fn check_spelling_with_root(
    text: &str,
    language_tag: &str,
    user_root: &Path,
) -> Result<SpellCheckResult, String> {
    let mut warnings = Vec::new();
    let checker = match word_spell::checker_for_with_user_root(language_tag, user_root) {
        Ok(checker) => checker,
        Err(word_spell::SpellError::MissingDictionary { .. }) => {
            warnings.push("Selected dictionary is unavailable; checked with the bundled English bootstrap dictionary.".to_string());
            word_spell::checker_for(FALLBACK_LANGUAGE_TAG).map_err(|err| err.to_string())?
        }
        Err(err) => return Err(err.to_string()),
    };
    let personal_words = word_spell::read_personal_words(user_root, checker.language_tag())
        .map_err(|err| err.to_string())?;
    Ok(SpellCheckResult {
        language_tag: checker.language_tag().to_string(),
        dictionary_display_name: checker.display_name().to_string(),
        issues: checker.check_with_personal_words(text, &personal_words),
        warnings,
    })
}

fn list_personal_dictionary_words_with_root(
    language_tag: &str,
    user_root: &Path,
) -> Result<Vec<String>, String> {
    word_spell::list_personal_words(user_root, language_tag).map_err(safe_personal_dictionary_error)
}

fn remove_personal_dictionary_word_with_root(
    word: &str,
    language_tag: &str,
    user_root: &Path,
) -> Result<Vec<String>, String> {
    word_spell::remove_personal_word(user_root, language_tag, word)
        .map_err(safe_personal_dictionary_error)
}

fn install_user_dictionary_with_root(
    language_tag: &str,
    aff_path: &str,
    dic_path: &str,
    user_root: &Path,
) -> Result<DictionaryInfo, String> {
    let aff_path = validate_dictionary_install_path(aff_path, "aff")?;
    let dic_path = validate_dictionary_install_path(dic_path, "dic")?;
    word_spell::install_user_dictionary(user_root, language_tag, &aff_path, &dic_path)
        .map_err(safe_dictionary_install_error)
}

fn remove_user_dictionary_with_root(language_tag: &str, user_root: &Path) -> Result<(), String> {
    word_spell::remove_user_dictionary(user_root, language_tag)
        .map_err(safe_dictionary_removal_error)
}

fn safe_personal_dictionary_error(error: word_spell::SpellError) -> String {
    match error {
        word_spell::SpellError::InvalidDictionary {
            reason: "personal dictionary word is invalid",
        } => "personal dictionary word is invalid".to_string(),
        _ => "personal dictionary is unavailable".to_string(),
    }
}

fn safe_dictionary_install_error(error: word_spell::SpellError) -> String {
    match error {
        word_spell::SpellError::InvalidDictionary {
            reason: "language tag is invalid",
        } => "invalid language".to_string(),
        word_spell::SpellError::InvalidDictionary {
            reason: "dictionary source file is unsupported",
        }
        | word_spell::SpellError::InvalidDictionary {
            reason: "dictionary file is too large",
        }
        | word_spell::SpellError::InvalidDictionary {
            reason: "only UTF-8 Hunspell dictionaries are supported",
        }
        | word_spell::SpellError::InvalidDictionary {
            reason: "dictionary word list is empty",
        } => "unsupported file".to_string(),
        _ => "dictionary could not be installed".to_string(),
    }
}

fn safe_dictionary_removal_error(error: word_spell::SpellError) -> String {
    match error {
        word_spell::SpellError::InvalidDictionary {
            reason: "language tag is invalid",
        } => "invalid language".to_string(),
        _ => "dictionary could not be removed".to_string(),
    }
}

fn user_dictionary_dir(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    app.path()
        .app_data_dir()
        .map(|path| path.join(USER_DICTIONARY_DIR_NAME))
        .map_err(|_| "app data directory is unavailable".to_string())
}

fn ensure_user_dictionary_dir(path: &Path) -> Result<(), String> {
    fs::create_dir_all(path).map_err(safe_io_error)?;
    let metadata = fs::symlink_metadata(path).map_err(safe_io_error)?;
    if !metadata.file_type().is_dir() {
        return Err("dictionary directory is unavailable".to_string());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o700)).map_err(safe_io_error)?;
    }
    Ok(())
}

fn validate_dictionary_install_path(
    path: &str,
    expected_extension: &str,
) -> Result<PathBuf, String> {
    if path.trim().is_empty() {
        return Err("unsupported file".to_string());
    }

    let path = PathBuf::from(path);
    if path
        .components()
        .any(|component| matches!(component, Component::ParentDir | Component::CurDir))
    {
        return Err("unsupported file".to_string());
    }

    let extension = path
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    if extension != expected_extension {
        return Err("unsupported file".to_string());
    }

    Ok(path)
}

fn normalize_language_setting(language_tag: &str) -> String {
    let normalized = language_tag.trim().replace('_', "-");
    if is_safe_language_tag(&normalized) {
        normalized
    } else {
        FALLBACK_LANGUAGE_TAG.to_string()
    }
}

fn is_safe_language_tag(language_tag: &str) -> bool {
    if language_tag.is_empty() || language_tag.len() > 35 {
        return false;
    }
    let mut segments = language_tag.split('-');
    let Some(primary) = segments.next() else {
        return false;
    };
    if !(2..=3).contains(&primary.len()) || !primary.chars().all(|ch| ch.is_ascii_alphabetic()) {
        return false;
    }
    segments.all(|segment| {
        !segment.is_empty()
            && segment.len() <= 8
            && segment.chars().all(|ch| ch.is_ascii_alphanumeric())
    })
}

fn normalize_ui_locale(ui_locale: &str) -> String {
    let ui_locale = ui_locale.trim();
    match ui_locale {
        "en-US" | "es-ES" | "ar" => ui_locale.to_string(),
        _ => "en-US".to_string(),
    }
}

fn template_summaries() -> Vec<TemplateSummary> {
    vec![
        TemplateSummary {
            id: "blank".to_string(),
            name: "Blank".to_string(),
            description: "Untitled document with one body paragraph".to_string(),
            source: GENERATED_TEMPLATE_SOURCE.to_string(),
            is_user: false,
            deletable: false,
        },
        TemplateSummary {
            id: "report".to_string(),
            name: "School Report".to_string(),
            description: "Class report outline with sections and bullet prompts".to_string(),
            source: GENERATED_TEMPLATE_SOURCE.to_string(),
            is_user: false,
            deletable: false,
        },
        TemplateSummary {
            id: "letter".to_string(),
            name: "Formal Letter".to_string(),
            description: "Formal correspondence with generic placeholders".to_string(),
            source: GENERATED_TEMPLATE_SOURCE.to_string(),
            is_user: false,
            deletable: false,
        },
        TemplateSummary {
            id: "project-report".to_string(),
            name: "Project Report".to_string(),
            description: "NGO or project update with milestone table".to_string(),
            source: GENERATED_TEMPLATE_SOURCE.to_string(),
            is_user: false,
            deletable: false,
        },
        TemplateSummary {
            id: "resume".to_string(),
            name: "CV / Resume".to_string(),
            description: "Simple resume structure with placeholder sections".to_string(),
            source: GENERATED_TEMPLATE_SOURCE.to_string(),
            is_user: false,
            deletable: false,
        },
        TemplateSummary {
            id: "meeting-minutes".to_string(),
            name: "Meeting Minutes".to_string(),
            description: "Agenda, decisions, and action-item tracker".to_string(),
            source: GENERATED_TEMPLATE_SOURCE.to_string(),
            is_user: false,
            deletable: false,
        },
        TemplateSummary {
            id: "memo".to_string(),
            name: "Memo".to_string(),
            description: "Short internal memo with purpose and next steps".to_string(),
            source: GENERATED_TEMPLATE_SOURCE.to_string(),
            is_user: false,
            deletable: false,
        },
        TemplateSummary {
            id: "invoice".to_string(),
            name: "Invoice".to_string(),
            description: "Invoice-style table layout with generic line items".to_string(),
            source: GENERATED_TEMPLATE_SOURCE.to_string(),
            is_user: false,
            deletable: false,
        },
        TemplateSummary {
            id: "flyer".to_string(),
            name: "Flyer One-Pager".to_string(),
            description: "One-page announcement starter without embedded assets".to_string(),
            source: GENERATED_TEMPLATE_SOURCE.to_string(),
            is_user: false,
            deletable: false,
        },
    ]
}

fn list_templates_with_user_root(user_root: &Path) -> Result<Vec<TemplateSummary>, String> {
    let mut summaries = template_summaries();
    summaries.extend(user_template_summaries_in_dir(user_root)?);
    Ok(summaries)
}

fn list_templates_resilient_with_user_root(user_root: &Path) -> Vec<TemplateSummary> {
    if ensure_user_template_dir(user_root).is_err() {
        return template_summaries();
    }
    list_templates_with_user_root(user_root).unwrap_or_else(|_| template_summaries())
}

fn user_template_summaries_in_dir(dir: &Path) -> Result<Vec<TemplateSummary>, String> {
    let mut entries = user_template_entries_in_dir(dir)?;
    entries.sort_by(|left, right| {
        left.metadata
            .name
            .to_ascii_lowercase()
            .cmp(&right.metadata.name.to_ascii_lowercase())
            .then_with(|| left.metadata.id.cmp(&right.metadata.id))
    });
    Ok(entries
        .into_iter()
        .map(|entry| user_template_summary(&entry.metadata))
        .collect())
}

fn user_template_summary(metadata: &UserTemplateMetadata) -> TemplateSummary {
    TemplateSummary {
        id: metadata.id.clone(),
        name: metadata.name.clone(),
        description: USER_TEMPLATE_DESCRIPTION.to_string(),
        source: USER_TEMPLATE_SOURCE.to_string(),
        is_user: true,
        deletable: true,
    }
}

fn user_template_entries_in_dir(dir: &Path) -> Result<Vec<UserTemplateEntry>, String> {
    match fs::symlink_metadata(dir) {
        Ok(metadata) if metadata.file_type().is_symlink() || !metadata.file_type().is_dir() => {
            return Err(TEMPLATE_STORAGE_ERROR.to_string());
        }
        Ok(_) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(safe_template_io_error(error)),
    }

    let mut entries = Vec::new();
    for entry in fs::read_dir(dir).map_err(safe_template_io_error)? {
        let entry = entry.map_err(safe_template_io_error)?;
        let path = entry.path();
        if path.extension().and_then(|value| value.to_str()) != Some("json") {
            continue;
        }
        let Some(stem) = path.file_stem().and_then(|value| value.to_str()) else {
            continue;
        };
        if validate_user_template_id(stem).is_err() {
            continue;
        }
        let Ok(metadata) = read_user_template_metadata(&path) else {
            continue;
        };
        if metadata.id != stem || validate_user_template_id(&metadata.id).is_err() {
            continue;
        }
        let metadata = UserTemplateMetadata {
            id: metadata.id,
            name: sanitize_user_template_name(&metadata.name),
        };
        let Ok(odt_path) = user_template_odt_path_for_id(&metadata.id, dir) else {
            continue;
        };
        if validate_user_template_file(&odt_path).is_err()
            || validate_user_template_odt_package(&odt_path).is_err()
        {
            continue;
        }
        entries.push(UserTemplateEntry { metadata });
        if entries.len() >= MAX_USER_TEMPLATES {
            break;
        }
    }

    Ok(entries)
}

fn save_user_template_document_to_dir(
    document: &Document,
    display_name: &str,
    dir: &Path,
) -> Result<TemplateSummary, String> {
    ensure_user_template_dir(dir)?;
    if user_template_entries_in_dir(dir)?.len() >= MAX_USER_TEMPLATES {
        return Err("template limit reached".to_string());
    }

    let bytes = write_native_odt_bytes(document).map_err(|_| "template could not be saved")?;

    for _ in 0..3 {
        let id = new_user_template_id();
        let odt_path = user_template_odt_path_for_id(&id, dir)?;
        let metadata_path = user_template_metadata_path_for_id(&id, dir)?;
        if odt_path.exists() || metadata_path.exists() {
            continue;
        }
        let metadata = UserTemplateMetadata {
            id,
            name: sanitize_user_template_name(display_name),
        };
        let metadata_bytes = serde_json::to_vec_pretty(&metadata)
            .map_err(|_| "template could not be saved".to_string())?;

        write_bytes_atomically(&odt_path, &bytes, true)
            .map_err(|_| "template could not be saved".to_string())?;
        if let Err(error) = write_bytes_atomically(&metadata_path, &metadata_bytes, true)
            .map_err(|_| "template could not be saved".to_string())
        {
            let _ = fs::remove_file(&odt_path);
            return Err(error);
        }
        return Ok(user_template_summary(&metadata));
    }

    Err("template could not be saved".to_string())
}

fn read_user_template_document_from_dir(template_id: &str, dir: &Path) -> Result<Document, String> {
    let path = user_template_odt_path_for_id(template_id, dir)?;
    let metadata_path = user_template_metadata_path_for_id(template_id, dir)?;
    let metadata = read_user_template_metadata(&metadata_path)?;
    if metadata.id != validate_user_template_id(template_id)? {
        return Err(TEMPLATE_UNAVAILABLE_ERROR.to_string());
    }
    validate_user_template_file(&path)?;
    let bytes = fs::read(&path).map_err(|_| TEMPLATE_UNAVAILABLE_ERROR.to_string())?;
    let document =
        word_odf::read_odt_bytes(&bytes).map_err(|_| TEMPLATE_UNAVAILABLE_ERROR.to_string())?;
    Ok(clone_template_document(document))
}

fn delete_user_template_from_dir(template_id: &str, dir: &Path) -> Result<(), String> {
    let odt_path = user_template_odt_path_for_id(template_id, dir)?;
    let metadata_path = user_template_metadata_path_for_id(template_id, dir)?;
    validate_user_template_file(&odt_path)?;
    validate_user_template_metadata_file(&metadata_path)?;

    fs::remove_file(&odt_path).map_err(|_| TEMPLATE_UNAVAILABLE_ERROR.to_string())?;
    match fs::remove_file(&metadata_path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(_) => Err(TEMPLATE_UNAVAILABLE_ERROR.to_string()),
    }
}

fn read_user_template_metadata(path: &Path) -> Result<UserTemplateMetadata, String> {
    validate_user_template_metadata_file(path)?;
    let bytes = fs::read(path).map_err(|_| TEMPLATE_UNAVAILABLE_ERROR.to_string())?;
    serde_json::from_slice(&bytes).map_err(|_| TEMPLATE_UNAVAILABLE_ERROR.to_string())
}

fn validate_user_template_file(path: &Path) -> Result<(), String> {
    let metadata =
        fs::symlink_metadata(path).map_err(|_| TEMPLATE_UNAVAILABLE_ERROR.to_string())?;
    let file_type = metadata.file_type();
    if file_type.is_symlink() || !file_type.is_file() || metadata.len() == 0 {
        return Err(TEMPLATE_UNAVAILABLE_ERROR.to_string());
    }
    if metadata.len() > MAX_DOCUMENT_BYTES {
        return Err(TEMPLATE_UNAVAILABLE_ERROR.to_string());
    }
    Ok(())
}

fn validate_user_template_metadata_file(path: &Path) -> Result<(), String> {
    let metadata =
        fs::symlink_metadata(path).map_err(|_| TEMPLATE_UNAVAILABLE_ERROR.to_string())?;
    let file_type = metadata.file_type();
    if file_type.is_symlink()
        || !file_type.is_file()
        || metadata.len() == 0
        || metadata.len() > MAX_USER_TEMPLATE_METADATA_BYTES
    {
        return Err(TEMPLATE_UNAVAILABLE_ERROR.to_string());
    }
    Ok(())
}

fn validate_user_template_odt_package(path: &Path) -> Result<(), String> {
    let bytes = fs::read(path).map_err(|_| TEMPLATE_UNAVAILABLE_ERROR.to_string())?;
    word_odf::validate_odt_package(&bytes, native_odt_limits())
        .map_err(|_| TEMPLATE_UNAVAILABLE_ERROR.to_string())
}

fn clone_template_document(mut document: Document) -> Document {
    let fresh = Document::new_untitled();
    document.id = fresh.id;
    document.meta.created_at = fresh.meta.created_at;
    document.meta.modified_at = fresh.meta.modified_at;
    document
}

fn user_template_odt_path_for_id(template_id: &str, dir: &Path) -> Result<PathBuf, String> {
    let template_id = validate_user_template_id(template_id)?;
    Ok(dir.join(format!("{template_id}.odt")))
}

fn user_template_metadata_path_for_id(template_id: &str, dir: &Path) -> Result<PathBuf, String> {
    let template_id = validate_user_template_id(template_id)?;
    Ok(dir.join(format!("{template_id}.json")))
}

fn validate_user_template_id(template_id: &str) -> Result<String, String> {
    let Some(uuid_part) = template_id.strip_prefix(USER_TEMPLATE_ID_PREFIX) else {
        return Err(TEMPLATE_UNAVAILABLE_ERROR.to_string());
    };
    if uuid_part.len() != 32 || !uuid_part.chars().all(|ch| ch.is_ascii_hexdigit()) {
        return Err(TEMPLATE_UNAVAILABLE_ERROR.to_string());
    }
    uuid::Uuid::parse_str(uuid_part)
        .map(|uuid| format!("{USER_TEMPLATE_ID_PREFIX}{}", uuid.simple()))
        .map_err(|_| TEMPLATE_UNAVAILABLE_ERROR.to_string())
}

fn new_user_template_id() -> String {
    format!("{USER_TEMPLATE_ID_PREFIX}{}", uuid::Uuid::new_v4().simple())
}

fn is_generated_template_id(template_id: &str) -> bool {
    template_summaries()
        .iter()
        .any(|summary| summary.id == template_id)
}

fn sanitize_user_template_name(raw: &str) -> String {
    if template_name_contains_private_shape(raw) {
        return USER_TEMPLATE_DEFAULT_NAME.to_string();
    }

    let mut sanitized = String::new();
    let mut previous_space = false;
    for ch in raw.trim().chars() {
        let replacement = if ch.is_ascii_alphanumeric() || matches!(ch, ' ' | '-' | '_' | '(' | ')')
        {
            Some(ch)
        } else if ch.is_whitespace() {
            Some(' ')
        } else {
            None
        };
        let Some(ch) = replacement else {
            continue;
        };
        if ch.is_whitespace() {
            if !previous_space && !sanitized.is_empty() {
                sanitized.push(' ');
                previous_space = true;
            }
            continue;
        }
        sanitized.push(ch);
        previous_space = false;
        if sanitized.chars().count() >= MAX_USER_TEMPLATE_NAME_CHARS {
            break;
        }
    }

    let sanitized = sanitized.trim_matches(|ch: char| ch == '-' || ch == '_' || ch.is_whitespace());
    if sanitized.is_empty() {
        USER_TEMPLATE_DEFAULT_NAME.to_string()
    } else {
        sanitized.to_string()
    }
}

fn template_name_contains_private_shape(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return false;
    }
    let lower = trimmed.to_ascii_lowercase();
    trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.contains(':')
        || trimmed.contains('@')
        || lower.contains("file:")
        || lower.contains("localhost")
        || lower.contains("127.0.0.1")
        || lower.contains(".odt")
        || lower.contains(".docx")
        || lower.contains(".doc")
}

fn user_template_dir(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    app.path()
        .app_data_dir()
        .map(|path| path.join(USER_TEMPLATE_DIR_NAME))
        .map_err(|_| TEMPLATE_STORAGE_ERROR.to_string())
}

fn ensure_user_template_dir(path: &Path) -> Result<(), String> {
    fs::create_dir_all(path).map_err(safe_template_io_error)?;
    let metadata = fs::symlink_metadata(path).map_err(safe_template_io_error)?;
    if metadata.file_type().is_symlink() || !metadata.file_type().is_dir() {
        return Err(TEMPLATE_STORAGE_ERROR.to_string());
    }
    set_private_directory_permissions(path).map_err(|_| TEMPLATE_STORAGE_ERROR.to_string())
}

fn safe_template_io_error(error: std::io::Error) -> String {
    match error.kind() {
        std::io::ErrorKind::PermissionDenied => "permission denied".to_string(),
        _ => TEMPLATE_STORAGE_ERROR.to_string(),
    }
}

fn build_template_document(template_id: &str) -> Result<Document, String> {
    match template_id {
        "blank" => Ok(Document::new_untitled()),
        "report" => Ok(template_document(
            "Untitled School Report",
            vec![
                heading_block(1, "School Report"),
                paragraph_block("Topic"),
                paragraph_block("Student name"),
                paragraph_block("Course or class"),
                heading_block(2, "Introduction"),
                paragraph_block("Add a short introduction here."),
                heading_block(2, "Key Points"),
                unordered_list_block(&[
                    "Add the first key point here.",
                    "Add supporting evidence here.",
                    "Add a final observation here.",
                ]),
                heading_block(2, "Conclusion"),
                paragraph_block("Add a short conclusion here."),
            ],
        )),
        "letter" => Ok(template_document(
            "Untitled Formal Letter",
            vec![
                paragraph_block("Date"),
                paragraph_block("Recipient name"),
                paragraph_block("Recipient role"),
                paragraph_block("Subject: Purpose of the letter"),
                paragraph_block("Dear recipient,"),
                paragraph_block("Add the opening paragraph here."),
                paragraph_block("Add supporting details here."),
                paragraph_block("Add the closing paragraph here."),
                paragraph_block("Sincerely,"),
                paragraph_block("Sender name"),
            ],
        )),
        "project-report" => Ok(template_document(
            "Untitled Project Report",
            vec![
                heading_block(1, "Project Report"),
                paragraph_block("Project title"),
                paragraph_block("Reporting period"),
                heading_block(2, "Overview"),
                paragraph_block("Summarize the project purpose and current status here."),
                heading_block(2, "Milestones"),
                table_block(vec![
                    vec!["Milestone", "Status", "Notes"],
                    vec!["Milestone one", "Not started", "Add notes."],
                    vec!["Milestone two", "In progress", "Add notes."],
                    vec!["Milestone three", "Planned", "Add notes."],
                ]),
                heading_block(2, "Risks"),
                unordered_list_block(&[
                    "Add an important risk here.",
                    "Add a mitigation step here.",
                ]),
                heading_block(2, "Next Steps"),
                paragraph_block("Add next steps here."),
            ],
        )),
        "resume" => Ok(template_document(
            "Untitled Resume",
            vec![
                heading_block(1, "Resume"),
                paragraph_block("Candidate name"),
                paragraph_block("Email | Phone | Location"),
                heading_block(2, "Summary"),
                paragraph_block("Add a short professional summary here."),
                heading_block(2, "Skills"),
                unordered_list_block(&[
                    "Add a skill here.",
                    "Add another skill here.",
                    "Add a tool or method here.",
                ]),
                heading_block(2, "Experience"),
                paragraph_block("Role title - Organization or project"),
                unordered_list_block(&[
                    "Add a responsibility or result here.",
                    "Add another responsibility or result here.",
                ]),
                heading_block(2, "Education"),
                paragraph_block("Program or credential - Institution"),
            ],
        )),
        "meeting-minutes" => Ok(template_document(
            "Untitled Meeting Minutes",
            vec![
                heading_block(1, "Meeting Minutes"),
                paragraph_block("Meeting topic"),
                paragraph_block("Date and time"),
                paragraph_block("Attendees"),
                heading_block(2, "Agenda"),
                ordered_list_block(&[
                    "Add agenda item one.",
                    "Add agenda item two.",
                    "Add agenda item three.",
                ]),
                heading_block(2, "Decisions"),
                unordered_list_block(&["Add a decision here.", "Add another decision here."]),
                heading_block(2, "Action Items"),
                table_block(vec![
                    vec!["Action", "Owner", "Due date", "Status"],
                    vec!["Action item", "Owner", "YYYY-MM-DD", "Open"],
                    vec!["Action item", "Owner", "YYYY-MM-DD", "Open"],
                ]),
            ],
        )),
        "memo" => Ok(template_document(
            "Untitled Memo",
            vec![
                heading_block(1, "Memo"),
                paragraph_block("To: Audience"),
                paragraph_block("From: Sender"),
                paragraph_block("Date: YYYY-MM-DD"),
                paragraph_block("Subject: Topic"),
                heading_block(2, "Purpose"),
                paragraph_block("Add the purpose of this memo here."),
                heading_block(2, "Background"),
                paragraph_block("Add relevant context here."),
                heading_block(2, "Requested Action"),
                paragraph_block("Add the requested action or decision here."),
            ],
        )),
        "invoice" => Ok(template_document(
            "Untitled Invoice",
            vec![
                heading_block(1, "Invoice"),
                table_block(vec![
                    vec!["Field", "Value"],
                    vec!["Invoice number", "INV-0000"],
                    vec!["Invoice date", "YYYY-MM-DD"],
                    vec!["Due date", "YYYY-MM-DD"],
                ]),
                heading_block(2, "Bill To"),
                paragraph_block("Recipient or billing contact"),
                heading_block(2, "Line Items"),
                table_block(vec![
                    vec!["Description", "Quantity", "Unit price", "Amount"],
                    vec!["Service or item", "0", "0.00", "0.00"],
                    vec!["Service or item", "0", "0.00", "0.00"],
                    vec!["Subtotal", "", "", "0.00"],
                    vec!["Tax", "", "", "0.00"],
                    vec!["Total", "", "", "0.00"],
                ]),
                paragraph_block("Payment notes"),
            ],
        )),
        "flyer" => Ok(template_document(
            "Untitled Flyer",
            vec![
                heading_block(1, "Event Or Announcement"),
                paragraph_block("Short headline"),
                heading_block(2, "When"),
                paragraph_block("Date and time"),
                heading_block(2, "Where"),
                paragraph_block("Location"),
                heading_block(2, "Details"),
                paragraph_block("Add a brief invitation or announcement here."),
                heading_block(2, "Contact"),
                paragraph_block("Contact method"),
            ],
        )),
        _ => Err("template is unavailable".to_string()),
    }
}

fn template_document(title: &str, blocks: Vec<Block>) -> Document {
    let mut document = Document::new_untitled();
    document.meta.title = title.to_string();
    document.sections[0].blocks = blocks;
    document
}

fn paragraph_block(text: &str) -> Block {
    Block::Paragraph(Paragraph {
        bookmark_id: None,
        style: StyleId::from("body"),
        format: Default::default(),
        inlines: vec![Inline::text(text)],
    })
}

fn heading_block(level: u8, text: &str) -> Block {
    Block::Heading(Heading {
        bookmark_id: None,
        level,
        inlines: vec![Inline::text(text)],
    })
}

fn unordered_list_block(items: &[&str]) -> Block {
    list_block("900w-unordered", items)
}

fn ordered_list_block(items: &[&str]) -> Block {
    list_block("900w-ordered", items)
}

fn list_block(definition_id: &str, items: &[&str]) -> Block {
    Block::List(ListBlock {
        definition_id: definition_id.to_string(),
        items: items
            .iter()
            .map(|item| ListItem {
                level: 1,
                blocks: vec![paragraph_block(item)],
            })
            .collect(),
    })
}

fn table_block(rows: Vec<Vec<&str>>) -> Block {
    Block::Table(Table {
        column_widths: Vec::new(),
        rows: rows
            .into_iter()
            .map(|cells| TableRow {
                cells: cells
                    .into_iter()
                    .map(|cell| TableCell {
                        presentation: Default::default(),
                        blocks: vec![paragraph_block(cell)],
                    })
                    .collect(),
            })
            .collect(),
    })
}

fn import_image_into_session(
    session: &mut DocumentSession,
    path: &Path,
    section_index: Option<usize>,
    block_index: Option<usize>,
) -> Result<Document, String> {
    let (extension, media_type, bytes) = read_validated_image(path)?;
    let asset_id = unique_image_asset_id(&session.document, extension);
    let block = Block::Image(ImageBlock {
        asset_id: asset_id.clone(),
        presentation: ImagePresentation::default(),
        alt_text: Some("Image".to_string()),
    });

    session
        .undo
        .apply_mutation(&mut session.document, move |document| {
            let target_section = section_index.unwrap_or(0);
            let section_len = document
                .sections
                .get(target_section)
                .map(|section| section.blocks.len())
                .or_else(|| {
                    document
                        .sections
                        .first()
                        .map(|section| section.blocks.len())
                })
                .ok_or(DocumentError::SectionOutOfBounds { section_index: 0 })?;
            let target_section = if document.sections.get(target_section).is_some() {
                target_section
            } else {
                0
            };
            let target_block = block_index.unwrap_or(section_len).min(section_len);

            document.assets.insert(
                asset_id.clone(),
                AssetRef {
                    id: asset_id,
                    media_type: media_type.to_string(),
                    byte_len: bytes.len(),
                    bytes,
                    original_name: None,
                },
            );
            document.apply_command(DocumentCommand::InsertBlock {
                section_index: target_section,
                block_index: target_block,
                block,
            })
        })
        .map_err(|error| match error {
            DocumentError::InvalidTrackedParagraphBreak { .. } => error.to_string(),
            _ => "image could not be inserted".to_string(),
        })?;
    session.dirty = true;
    Ok(session.document.clone())
}

fn unique_image_asset_id(document: &Document, extension: &'static str) -> String {
    loop {
        let id = format!("image-{}.{}", uuid::Uuid::new_v4(), extension);
        if !document.assets.contains_key(&id) {
            return id;
        }
    }
}

fn validate_image_path(path: &str) -> Result<PathBuf, String> {
    if path.trim().is_empty() {
        return Err("image file is unsupported".to_string());
    }

    let path = PathBuf::from(path);
    if path
        .components()
        .any(|component| matches!(component, Component::ParentDir | Component::CurDir))
    {
        return Err("image file is unsupported".to_string());
    }

    let extension = image_extension(&path)?;
    if image_media_type_for_extension(extension).is_none() {
        return Err("image file is unsupported".to_string());
    }

    Ok(path)
}

fn read_validated_image(path: &Path) -> Result<(&'static str, &'static str, Vec<u8>), String> {
    let extension = image_extension(path)?;
    let expected_media_type = image_media_type_for_extension(extension)
        .ok_or_else(|| "image file is unsupported".to_string())?;
    let metadata = fs::symlink_metadata(path).map_err(safe_io_error)?;
    if metadata.file_type().is_symlink() || !metadata.file_type().is_file() {
        return Err("image file is unsupported".to_string());
    }
    if metadata.len() == 0 {
        return Err("image file is unsupported".to_string());
    }
    if metadata.len() > MAX_IMAGE_BYTES {
        return Err(IMAGE_TOO_LARGE_ERROR.to_string());
    }

    let mut bytes = fs::read(path).map_err(safe_io_error)?;
    if bytes.is_empty() {
        return Err("image file is unsupported".to_string());
    }
    if bytes.len() as u64 > MAX_IMAGE_BYTES {
        return Err(IMAGE_TOO_LARGE_ERROR.to_string());
    }
    let detected_media_type =
        detect_image_media_type(&bytes).ok_or_else(|| "image file is unsupported".to_string())?;
    if detected_media_type != expected_media_type {
        return Err("image file is unsupported".to_string());
    }
    if !image_dimensions_within_limits(&bytes, detected_media_type) {
        return Err("image file is unsupported".to_string());
    }
    if detected_media_type == "image/jpeg" {
        bytes = strip_jpeg_import_metadata(&bytes)
            .ok_or_else(|| "image file is unsupported".to_string())?;
        if bytes.len() as u64 > MAX_IMAGE_BYTES {
            return Err(IMAGE_TOO_LARGE_ERROR.to_string());
        }
    }

    Ok((extension, detected_media_type, bytes))
}

fn strip_jpeg_import_metadata(bytes: &[u8]) -> Option<Vec<u8>> {
    if !bytes.starts_with(b"\xff\xd8") {
        return None;
    }

    let mut sanitized = vec![0xff, 0xd8];
    let mut index = 2;
    let mut saw_scan = false;
    loop {
        if index >= bytes.len() || bytes[index] != 0xff {
            return None;
        }
        while index < bytes.len() && bytes[index] == 0xff {
            index += 1;
        }
        if index >= bytes.len() {
            return None;
        }
        let marker = bytes[index];
        index += 1;

        if marker == 0x00 || marker == 0xd8 {
            return None;
        }
        if marker == 0xd9 {
            sanitized.extend_from_slice(&[0xff, marker]);
            return (saw_scan && index == bytes.len()).then_some(sanitized);
        }
        if is_jpeg_import_metadata_marker(marker) {
            if saw_scan {
                return None;
            }
            index = jpeg_segment_end(bytes, index)?;
            continue;
        }
        if is_jpeg_import_marker_without_payload(marker) {
            if !saw_scan && (0xd0..=0xd7).contains(&marker) {
                return None;
            }
            sanitized.extend_from_slice(&[0xff, marker]);
            continue;
        }

        let segment_end = jpeg_segment_end(bytes, index)?;
        sanitized.extend_from_slice(&[0xff, marker]);
        sanitized.extend_from_slice(&bytes[index..segment_end]);
        index = segment_end;

        if marker == 0xda {
            saw_scan = true;
            index = copy_jpeg_scan_data_until_marker(bytes, index, &mut sanitized)?;
        }
    }
}

fn jpeg_segment_end(bytes: &[u8], length_index: usize) -> Option<usize> {
    if length_index + 2 > bytes.len() {
        return None;
    }
    let segment_length =
        u16::from_be_bytes([bytes[length_index], bytes[length_index + 1]]) as usize;
    if segment_length < 2 {
        return None;
    }
    let segment_end = length_index.checked_add(segment_length)?;
    if segment_end > bytes.len() {
        return None;
    }
    Some(segment_end)
}

fn copy_jpeg_scan_data_until_marker(
    bytes: &[u8],
    scan_start: usize,
    sanitized: &mut Vec<u8>,
) -> Option<usize> {
    let mut index = scan_start;
    while index < bytes.len() {
        if bytes[index] != 0xff {
            index += 1;
            continue;
        }
        let marker_start = index;
        let mut marker_index = index + 1;
        while marker_index < bytes.len() && bytes[marker_index] == 0xff {
            marker_index += 1;
        }
        if marker_index >= bytes.len() {
            return None;
        }
        let marker = bytes[marker_index];
        if marker == 0x00 || (0xd0..=0xd7).contains(&marker) {
            index = marker_index + 1;
            continue;
        }
        sanitized.extend_from_slice(&bytes[scan_start..marker_start]);
        return Some(marker_start);
    }
    None
}

fn is_jpeg_import_marker_without_payload(marker: u8) -> bool {
    marker == 0x01 || (0xd0..=0xd9).contains(&marker)
}

fn is_jpeg_import_metadata_marker(marker: u8) -> bool {
    (0xe0..=0xef).contains(&marker) || marker == 0xfe
}

fn image_extension(path: &Path) -> Result<&'static str, String> {
    match path
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase()
        .as_str()
    {
        "png" => Ok("png"),
        "jpg" | "jpeg" => Ok("jpg"),
        "gif" => Ok("gif"),
        "webp" => Ok("webp"),
        _ => Err("image file is unsupported".to_string()),
    }
}

fn image_media_type_for_extension(extension: &str) -> Option<&'static str> {
    match extension {
        "png" => Some("image/png"),
        "jpg" => Some("image/jpeg"),
        "gif" => Some("image/gif"),
        "webp" => Some("image/webp"),
        _ => None,
    }
}

fn detect_image_media_type(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Some("image/png");
    }
    if bytes.starts_with(b"\xff\xd8\xff") {
        return Some("image/jpeg");
    }
    if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        return Some("image/gif");
    }
    if bytes.len() >= 12 && bytes.starts_with(b"RIFF") && &bytes[8..12] == b"WEBP" {
        return Some("image/webp");
    }
    None
}

fn image_dimensions_within_limits(bytes: &[u8], media_type: &str) -> bool {
    match media_type {
        "image/png" => dimensions_within_limits(png_pixel_dimensions(bytes)),
        "image/jpeg" => dimensions_within_limits(word_core::jpeg_dimensions(bytes)),
        "image/webp" => dimensions_within_limits(webp_pixel_dimensions(bytes)),
        _ => true,
    }
}

fn dimensions_within_limits(dimensions: Option<(u32, u32)>) -> bool {
    match dimensions {
        Some((width, height)) => {
            width > 0
                && height > 0
                && width <= MAX_IMAGE_DIMENSION
                && height <= MAX_IMAGE_DIMENSION
                && u64::from(width) * u64::from(height) <= MAX_IMAGE_PIXELS
        }
        None => false,
    }
}

fn png_pixel_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.len() < 24 || &bytes[12..16] != b"IHDR" {
        return None;
    }
    let width = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
    let height = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
    Some((width, height))
}

fn webp_pixel_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.len() < 12 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WEBP" {
        return None;
    }
    let mut index = 12;
    while index + 8 <= bytes.len() {
        let chunk_type = &bytes[index..index + 4];
        let chunk_length = u32::from_le_bytes([
            bytes[index + 4],
            bytes[index + 5],
            bytes[index + 6],
            bytes[index + 7],
        ]) as usize;
        index += 8;
        let chunk_end = index.checked_add(chunk_length)?;
        if chunk_end > bytes.len() {
            return None;
        }
        let data = &bytes[index..chunk_end];
        match chunk_type {
            b"VP8X" => return vp8x_pixel_dimensions(data),
            b"VP8 " => return vp8_keyframe_pixel_dimensions(data),
            b"VP8L" => return vp8_lossless_pixel_dimensions(data),
            _ => {}
        }
        index = chunk_end + chunk_length % 2;
    }
    None
}

fn vp8x_pixel_dimensions(data: &[u8]) -> Option<(u32, u32)> {
    if data.len() < 10 {
        return None;
    }
    let width = 1 + (u32::from(data[4]) | u32::from(data[5]) << 8 | u32::from(data[6]) << 16);
    let height = 1 + (u32::from(data[7]) | u32::from(data[8]) << 8 | u32::from(data[9]) << 16);
    Some((width, height))
}

fn vp8_keyframe_pixel_dimensions(data: &[u8]) -> Option<(u32, u32)> {
    if data.len() < 10 || data[3..6] != [0x9d, 0x01, 0x2a] {
        return None;
    }
    let width = u32::from(u16::from_le_bytes([data[6], data[7]]) & 0x3FFF);
    let height = u32::from(u16::from_le_bytes([data[8], data[9]]) & 0x3FFF);
    Some((width, height))
}

fn vp8_lossless_pixel_dimensions(data: &[u8]) -> Option<(u32, u32)> {
    if data.len() < 5 || data[0] != 0x2f {
        return None;
    }
    let bits = u32::from_le_bytes([data[1], data[2], data[3], data[4]]);
    let width = (bits & 0x3FFF) + 1;
    let height = ((bits >> 14) & 0x3FFF) + 1;
    Some((width, height))
}

fn write_document_to_path(document: &Document, path: &Path) -> Result<(), String> {
    let bytes = write_native_odt_bytes(document).map_err(|err| err.to_string())?;
    write_bytes_atomically(path, &bytes, false)
}

fn write_native_odt_bytes(document: &Document) -> Result<Vec<u8>, word_odf::OdtError> {
    word_odf::write_odt_bytes_with_limits(document, native_odt_limits())
}

fn native_odt_limits() -> word_odf::PackageLimits {
    word_odf::PackageLimits {
        max_package_size: MAX_DOCUMENT_BYTES,
        ..Default::default()
    }
}

#[cfg(unix)]
fn aliases_same_file(path: &Path, other: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;

    match (fs::metadata(path), fs::metadata(other)) {
        (Ok(metadata), Ok(other_metadata)) => {
            metadata.dev() == other_metadata.dev() && metadata.ino() == other_metadata.ino()
        }
        _ => false,
    }
}

#[cfg(not(unix))]
fn aliases_same_file(_path: &Path, _other: &Path) -> bool {
    false
}

fn read_document_from_path(path: &Path) -> Result<Document, String> {
    let metadata = std::fs::symlink_metadata(path).map_err(safe_io_error)?;
    let file_type = metadata.file_type();
    if file_type.is_symlink() || !file_type.is_file() {
        return Err("document could not be opened".to_string());
    }
    if metadata.len() > MAX_DOCUMENT_BYTES {
        return Err("document exceeds supported bootstrap size limit".to_string());
    }
    let bytes = std::fs::read(path).map_err(safe_io_error)?;
    word_odf::read_odt_bytes_with_limits(&bytes, native_odt_limits()).map_err(|err| err.to_string())
}

fn read_docx_document_from_path(path: &Path) -> Result<Document, String> {
    let metadata = std::fs::symlink_metadata(path).map_err(safe_io_error)?;
    let file_type = metadata.file_type();
    if file_type.is_symlink() || !file_type.is_file() {
        return Err("document could not be opened".to_string());
    }
    if metadata.len() > MAX_DOCUMENT_BYTES {
        return Err("document exceeds supported bootstrap size limit".to_string());
    }
    let bytes = std::fs::read(path).map_err(safe_io_error)?;
    word_docx::read_docx_bytes(&bytes).map_err(safe_docx_import_error)
}

fn safe_docx_import_error(error: word_docx::DocxError) -> String {
    match error {
        word_docx::DocxError::PackageTooLarge => {
            "DOCX package exceeds supported size limit".to_string()
        }
        word_docx::DocxError::TooManyEntries { .. } => {
            "DOCX package contains too many entries".to_string()
        }
        word_docx::DocxError::EntryTooLarge { .. } => {
            "DOCX package entry exceeds supported size limit".to_string()
        }
        word_docx::DocxError::ExpandedSizeTooLarge => {
            "DOCX package expands beyond supported size limit".to_string()
        }
        word_docx::DocxError::UnsafePath { .. }
        | word_docx::DocxError::PathTooDeep { .. }
        | word_docx::DocxError::SymlinkEntry { .. }
        | word_docx::DocxError::EncryptedEntry { .. }
        | word_docx::DocxError::ExecutableEntry { .. } => {
            "DOCX package contains unsupported or unsafe entries".to_string()
        }
        word_docx::DocxError::MissingDocument => {
            "DOCX package is missing document content".to_string()
        }
        word_docx::DocxError::Xml { .. }
        | word_docx::DocxError::XmlTooDeep { .. }
        | word_docx::DocxError::XmlEntityDeclaration { .. } => {
            "DOCX package contains unsupported XML".to_string()
        }
        word_docx::DocxError::Zip(_) | word_docx::DocxError::Io(_) => {
            "DOCX package could not be read".to_string()
        }
    }
}

fn safe_docx_export_error(_error: word_docx::DocxError) -> String {
    "DOCX export could not be prepared".to_string()
}

fn pdf_export_options_from_request(
    request: Option<PdfExportRequest>,
) -> Result<PdfExportOptions, String> {
    let Some(request) = request else {
        return Ok(PdfExportOptions::default());
    };
    let page_range = match (request.page_start, request.page_end) {
        (None, None) => None,
        (Some(start), Some(end)) if start > 0 && end >= start => Some(PdfPageRange { start, end }),
        _ => return Err("PDF page range is invalid".to_string()),
    };
    Ok(PdfExportOptions { page_range })
}

fn safe_pdf_export_error(error: word_export::ExportError) -> String {
    match error {
        word_export::ExportError::EmptyDocument => "document has no sections".to_string(),
        word_export::ExportError::InvalidPdfPageRange => "PDF page range is invalid".to_string(),
        layout @ word_export::ExportError::PdfLayout { .. } => layout.to_string(),
    }
}

fn write_pdf_to_path(
    document: &Document,
    options: PdfExportOptions,
    path: &Path,
) -> Result<ExportFileResult, String> {
    let pdf =
        word_export::export_pdf_with_options(document, options).map_err(safe_pdf_export_error)?;
    let mut result = write_export_bytes_to_path("pdf", path, &pdf.bytes)?;
    result.encoding_replacement_count = pdf.encoding_replacement_count;
    result.warnings = pdf
        .encoding_warnings
        .into_iter()
        .map(|warning| ExportWarning {
            codepoint: u32::from(warning.example),
            count: warning.count,
        })
        .collect();
    Ok(result)
}

fn write_export_bytes_to_path(
    format: &str,
    path: &Path,
    bytes: &[u8],
) -> Result<ExportFileResult, String> {
    write_bytes_atomically(path, bytes, false)?;
    Ok(ExportFileResult {
        format: format.to_string(),
        byte_len: bytes.len() as u64,
        warnings: Vec::new(),
        encoding_replacement_count: 0,
    })
}

fn remember_recent_path(session: &mut DocumentSession, path: PathBuf) {
    if let Some(index) = session
        .recent_documents
        .iter()
        .position(|entry| entry.path == path)
    {
        let entry = session.recent_documents.remove(index);
        session.recent_documents.insert(0, entry);
        return;
    }

    let token = format!("recent-{}", session.next_recent_id);
    session.next_recent_id += 1;
    let label = format!("Recent document {}", session.next_recent_id - 1);
    session
        .recent_documents
        .insert(0, RecentEntry { token, path, label });
    session.recent_documents.truncate(MAX_RECENT_DOCUMENTS);
}

fn document_file_state_from_session(
    session: &DocumentSession,
    recovery_root: &Path,
) -> DocumentFileState {
    let (recovery_documents, recovery_warning) = match list_recovery_documents_in_dir(recovery_root)
    {
        Ok(documents) => (documents, None),
        Err(_) => (Vec::new(), Some(RECOVERY_STORAGE_ERROR.to_string())),
    };
    DocumentFileState {
        has_current_path: session.current_path.is_some(),
        overwrite_protected: session.protected_odt_path.is_some()
            && session.current_path == session.protected_odt_path,
        dirty: session.dirty,
        recent_documents: recent_summaries(session),
        recovery_documents,
        recovery_warning,
    }
}

fn recent_summaries(session: &DocumentSession) -> Vec<RecentDocumentSummary> {
    session
        .recent_documents
        .iter()
        .map(|entry| RecentDocumentSummary {
            token: entry.token.clone(),
            label: entry.label.clone(),
            is_current: session.current_path.as_ref() == Some(&entry.path),
        })
        .collect()
}

fn write_recovery_document(document: &Document) -> Result<RecoveryDocumentSummary, String> {
    write_recovery_document_in_dir(document, &recovery_dir())
}

fn write_recovery_document_in_dir(
    document: &Document,
    dir: &Path,
) -> Result<RecoveryDocumentSummary, String> {
    let bytes = write_native_odt_bytes(document).map_err(|err| err.to_string())?;
    ensure_private_recovery_dir_at(dir)?;

    for _ in 0..3 {
        let token = recovery_token_for_document(document);
        let path = recovery_path_for_token_in_dir(&token, dir)?;
        if path.exists() {
            continue;
        }
        write_bytes_atomically(&path, &bytes, true)?;
        prune_recovery_snapshots_in_dir(dir, Some(&token))?;
        let summaries = list_recovery_documents_in_dir(dir)?;
        if let Some(summary) = summaries.into_iter().find(|summary| summary.token == token) {
            return Ok(summary);
        }
        return recovery_summary_from_path(token, &path, 1);
    }

    Err("recovery snapshot could not be created".to_string())
}

fn list_recovery_documents_from_disk() -> Result<Vec<RecoveryDocumentSummary>, String> {
    list_recovery_documents_in_dir(&recovery_dir())
}

fn list_recovery_documents_in_dir(dir: &Path) -> Result<Vec<RecoveryDocumentSummary>, String> {
    let mut entries = recovery_snapshot_entries_in_dir(dir)?;
    sort_recovery_entries_newest_first(&mut entries);

    entries
        .into_iter()
        .enumerate()
        .map(|(index, entry)| recovery_summary_from_entry(entry, index + 1))
        .collect()
}

fn recovery_snapshot_entries_in_dir(dir: &Path) -> Result<Vec<RecoverySnapshotEntry>, String> {
    if !recovery_directory_exists(dir)? {
        return Ok(Vec::new());
    }

    let mut entries = Vec::new();
    for entry in std::fs::read_dir(dir).map_err(safe_io_error)? {
        let entry = entry.map_err(safe_io_error)?;
        let Some(token) = entry.file_name().to_str().map(ToOwned::to_owned) else {
            continue;
        };
        let Ok(parts) = parse_recovery_token(&token) else {
            continue;
        };
        let path = entry.path();
        let metadata = std::fs::symlink_metadata(&path).map_err(safe_io_error)?;
        let file_type = metadata.file_type();
        if file_type.is_symlink() || !file_type.is_file() {
            continue;
        }
        let modified_duration = metadata
            .modified()
            .ok()
            .and_then(|modified| modified.duration_since(UNIX_EPOCH).ok());
        let modified_unix_seconds = modified_duration
            .as_ref()
            .map(|duration| duration.as_secs())
            .unwrap_or_else(current_unix_seconds);
        let modified_sort_key = modified_duration
            .map(|duration| duration.as_nanos())
            .unwrap_or_else(current_unix_nanos);
        entries.push(RecoverySnapshotEntry {
            token,
            document_key: parts.document_key,
            path,
            modified_sort_key,
            modified_unix_seconds,
            byte_len: metadata.len(),
        });
    }

    Ok(entries)
}

fn prune_recovery_snapshots_in_dir(dir: &Path, pinned_token: Option<&str>) -> Result<(), String> {
    let mut entries = recovery_snapshot_entries_in_dir(dir)?;
    sort_recovery_entries_newest_first(&mut entries);
    if let Some(pinned_token) = pinned_token {
        if let Some(index) = entries
            .iter()
            .position(|entry| entry.token.as_str() == pinned_token)
        {
            let entry = entries.remove(index);
            entries.insert(0, entry);
        }
    }

    let mut kept_tokens = HashSet::new();
    let mut kept_per_document = BTreeMap::new();
    for entry in &entries {
        let document_count = kept_per_document
            .entry(entry.document_key.clone())
            .or_insert(0);
        if *document_count >= RECOVERY_SNAPSHOTS_PER_DOCUMENT {
            continue;
        }
        if kept_tokens.len() >= MAX_RECOVERY_SNAPSHOTS {
            continue;
        }
        kept_tokens.insert(entry.token.clone());
        *document_count += 1;
    }

    for entry in entries {
        if kept_tokens.contains(&entry.token) {
            continue;
        }
        match std::fs::remove_file(entry.path) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(safe_io_error(error)),
        }
    }
    Ok(())
}

fn sort_recovery_entries_newest_first(entries: &mut [RecoverySnapshotEntry]) {
    entries.sort_by(|left, right| {
        right
            .modified_sort_key
            .cmp(&left.modified_sort_key)
            .then_with(|| right.token.cmp(&left.token))
    });
}

fn recovery_summary_from_entry(
    entry: RecoverySnapshotEntry,
    index: usize,
) -> Result<RecoveryDocumentSummary, String> {
    Ok(RecoveryDocumentSummary {
        token: entry.token,
        label: format!("Recovery draft {index}"),
        modified_unix_seconds: entry.modified_unix_seconds,
        byte_len: entry.byte_len,
    })
}

fn recovery_summary_from_path(
    token: String,
    path: &Path,
    index: usize,
) -> Result<RecoveryDocumentSummary, String> {
    let metadata = std::fs::metadata(path).map_err(safe_io_error)?;
    let modified_unix_seconds = metadata
        .modified()
        .ok()
        .and_then(|modified| modified.duration_since(UNIX_EPOCH).ok())
        .map(|duration| duration.as_secs())
        .unwrap_or_else(current_unix_seconds);

    Ok(RecoveryDocumentSummary {
        token,
        label: format!("Recovery draft {index}"),
        modified_unix_seconds,
        byte_len: metadata.len(),
    })
}

fn recovery_token_for_document(document: &Document) -> String {
    format!(
        "recovery-v1-{}-{}.odt",
        document.id.simple(),
        uuid::Uuid::new_v4().simple()
    )
}

fn recovery_path_for_token_in_dir(token: &str, dir: &Path) -> Result<PathBuf, String> {
    let token = validate_recovery_token(token)?;
    Ok(dir.join(token))
}

fn recovery_dir() -> PathBuf {
    std::env::temp_dir().join(RECOVERY_DIR_NAME)
}

fn ensure_private_recovery_dir_at(dir: &Path) -> Result<PathBuf, String> {
    if !recovery_directory_exists(dir)? {
        std::fs::create_dir_all(dir).map_err(safe_io_error)?;
    }
    if !recovery_directory_exists(dir)? {
        return Err(RECOVERY_STORAGE_ERROR.to_string());
    }
    set_private_directory_permissions(dir)?;
    Ok(dir.to_path_buf())
}

fn recovery_directory_exists(dir: &Path) -> Result<bool, String> {
    match fs::symlink_metadata(dir) {
        Ok(metadata) if metadata.file_type().is_dir() => Ok(true),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        _ => Err(RECOVERY_STORAGE_ERROR.to_string()),
    }
}

fn recover_document_from_dir(
    token: &str,
    dir: &Path,
    session: &mut DocumentSession,
) -> Result<Document, String> {
    let path = recovery_path_for_token_in_dir(token, dir)?;
    if !recovery_directory_exists(dir)? {
        return Err("file not found".to_string());
    }
    validate_recovery_regular_file(&path)?;
    let document = read_document_from_path(&path)?;
    Ok(session.replace(document, true))
}

fn validate_recovery_regular_file(path: &Path) -> Result<(), String> {
    let metadata = std::fs::symlink_metadata(path).map_err(safe_io_error)?;
    let file_type = metadata.file_type();
    if file_type.is_symlink() || !file_type.is_file() {
        return Err("recovery token is invalid".to_string());
    }
    Ok(())
}

fn write_bytes_atomically(path: &Path, bytes: &[u8], private: bool) -> Result<(), String> {
    if bytes.len() as u64 > MAX_DOCUMENT_BYTES {
        return Err("document exceeds supported bootstrap size limit".to_string());
    }

    let parent = path.parent().filter(|value| !value.as_os_str().is_empty());
    let temp_path = atomic_temp_path(path);
    if let Some(parent) = parent {
        if private {
            set_private_directory_permissions(parent)?;
        }
    }

    let write_result = (|| {
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        let mut file = options.open(&temp_path).map_err(safe_io_error)?;
        set_output_file_permissions(&file, path, private)?;
        file.write_all(bytes).map_err(safe_io_error)?;
        file.sync_all().map_err(safe_io_error)?;
        drop(file);
        std::fs::rename(&temp_path, path).map_err(safe_io_error)
    })();

    if write_result.is_err() {
        let _ = std::fs::remove_file(&temp_path);
    }
    write_result
}

fn atomic_temp_path(path: &Path) -> PathBuf {
    let temp_name = format!(
        ".900word-write-{}-{}.tmp",
        std::process::id(),
        current_unix_nanos()
    );
    path.with_file_name(temp_name)
}

#[cfg(unix)]
fn set_private_directory_permissions(path: &Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;

    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700)).map_err(safe_io_error)
}

#[cfg(not(unix))]
fn set_private_directory_permissions(_path: &Path) -> Result<(), String> {
    Ok(())
}

#[cfg(unix)]
fn set_private_file_permissions(file: &std::fs::File) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;

    file.set_permissions(std::fs::Permissions::from_mode(0o600))
        .map_err(safe_io_error)
}

#[cfg(not(unix))]
fn set_private_file_permissions(_file: &std::fs::File) -> Result<(), String> {
    Ok(())
}

#[cfg(unix)]
fn set_output_file_permissions(
    file: &std::fs::File,
    target_path: &Path,
    private: bool,
) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;

    if private {
        return set_private_file_permissions(file);
    }

    let permissions = match std::fs::metadata(target_path) {
        Ok(metadata) => {
            let permissions = metadata.permissions();
            if permissions.mode() & 0o222 == 0 {
                return Err("target document is read-only".to_string());
            }
            permissions
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            std::fs::Permissions::from_mode(0o600)
        }
        Err(error) => return Err(safe_io_error(error)),
    };
    file.set_permissions(permissions).map_err(safe_io_error)
}

#[cfg(not(unix))]
fn set_output_file_permissions(
    file: &std::fs::File,
    target_path: &Path,
    private: bool,
) -> Result<(), String> {
    if private {
        set_private_file_permissions(file)?;
    } else {
        match std::fs::metadata(target_path) {
            Ok(metadata) if metadata.permissions().readonly() => {
                return Err("target document is read-only".to_string());
            }
            Ok(_) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(safe_io_error(error)),
        }
    }
    Ok(())
}

fn validate_recovery_token(token: &str) -> Result<String, String> {
    parse_recovery_token(token)?;
    Ok(token.to_string())
}

fn parse_recovery_token(token: &str) -> Result<RecoveryTokenParts, String> {
    if token.len() > MAX_RECOVERY_TOKEN_LEN
        || !token.starts_with("recovery-")
        || !token.ends_with(".odt")
        || token.contains("..")
        || token.contains('/')
        || token.contains('\\')
        || !token
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '.'))
    {
        return Err("recovery token is invalid".to_string());
    }

    let stem = token
        .strip_suffix(".odt")
        .ok_or_else(|| "recovery token is invalid".to_string())?;
    if let Some(versioned) = stem.strip_prefix("recovery-v1-") {
        let (document_id, snapshot_id) = versioned
            .split_once('-')
            .ok_or_else(|| "recovery token is invalid".to_string())?;
        if snapshot_id.contains('-')
            || parse_simple_uuid_component(document_id).is_err()
            || parse_simple_uuid_component(snapshot_id).is_err()
        {
            return Err("recovery token is invalid".to_string());
        }
        return Ok(RecoveryTokenParts {
            document_key: normalize_uuid_component(document_id)?,
        });
    }

    let legacy_document_id = stem
        .strip_prefix("recovery-")
        .ok_or_else(|| "recovery token is invalid".to_string())?;
    Ok(RecoveryTokenParts {
        document_key: normalize_uuid_component(legacy_document_id)?,
    })
}

fn parse_simple_uuid_component(component: &str) -> Result<(), String> {
    if component.len() != 32 || !component.chars().all(|ch| ch.is_ascii_hexdigit()) {
        return Err("recovery token is invalid".to_string());
    }
    uuid::Uuid::parse_str(component)
        .map(|_| ())
        .map_err(|_| "recovery token is invalid".to_string())
}

fn normalize_uuid_component(component: &str) -> Result<String, String> {
    uuid::Uuid::parse_str(component)
        .map(|uuid| uuid.simple().to_string())
        .map_err(|_| "recovery token is invalid".to_string())
}

fn current_unix_seconds() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}

fn current_unix_nanos() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0)
}

fn lock_session<'a>(
    state: &'a State<'_, AppState>,
) -> Result<std::sync::MutexGuard<'a, DocumentSession>, String> {
    state
        .session
        .lock()
        .map_err(|_| "document session is unavailable".to_string())
}

fn validate_path(path: &str, expected_extension: &str) -> Result<PathBuf, String> {
    if path.trim().is_empty() {
        return Err("path must not be empty".to_string());
    }

    let path = PathBuf::from(path);
    if path
        .components()
        .any(|component| matches!(component, Component::ParentDir | Component::CurDir))
    {
        return Err("path contains unsupported traversal".to_string());
    }

    let extension = path
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();

    if extension != expected_extension {
        return Err(format!("expected .{expected_extension} document path"));
    }

    Ok(path)
}

fn safe_io_error(error: std::io::Error) -> String {
    match error.kind() {
        std::io::ErrorKind::NotFound => "file not found".to_string(),
        std::io::ErrorKind::PermissionDenied => "permission denied".to_string(),
        _ => "file operation failed".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn regular_files_in(root: &Path) -> Vec<PathBuf> {
        std::fs::read_dir(root)
            .expect("test directory should be readable")
            .filter_map(|entry| {
                let path = entry
                    .expect("test directory entry should be readable")
                    .path();
                std::fs::symlink_metadata(&path)
                    .expect("test file metadata should be readable")
                    .file_type()
                    .is_file()
                    .then_some(path)
            })
            .collect()
    }

    #[cfg(unix)]
    fn only_regular_file_in(root: &Path) -> PathBuf {
        let mut files = regular_files_in(root);
        assert_eq!(files.len(), 1);
        files.remove(0)
    }

    fn write_test_dictionary(root: &Path, stem: &str, words: &[&str]) {
        std::fs::write(
            root.join(format!("{stem}.aff")),
            format!("SET UTF-8\n# test dictionary for {stem}\n"),
        )
        .expect("aff should write");
        let mut dic = format!("{}\n", words.len());
        for word in words {
            dic.push_str(word);
            dic.push('\n');
        }
        std::fs::write(root.join(format!("{stem}.dic")), dic).expect("dic should write");
    }

    fn write_test_user_template_metadata(root: &Path, id: &str, name: &str) {
        let metadata = UserTemplateMetadata {
            id: id.to_string(),
            name: name.to_string(),
        };
        let path = user_template_metadata_path_for_id(id, root)
            .expect("test template metadata path should validate");
        let bytes = serde_json::to_vec(&metadata).expect("metadata should serialize");
        std::fs::write(path, bytes).expect("metadata should write");
    }

    fn fixed_user_template_id() -> String {
        format!(
            "{USER_TEMPLATE_ID_PREFIX}{}",
            uuid::Uuid::parse_str("11111111-1111-1111-1111-111111111111")
                .expect("fixed uuid should parse")
                .simple()
        )
    }

    #[test]
    fn rejects_wrong_extension() {
        let err = validate_path("document.txt", "odt").expect_err("txt path should fail");

        assert_eq!(err, "expected .odt document path");
    }

    #[test]
    fn pdf_export_request_maps_valid_page_range() {
        let options = pdf_export_options_from_request(Some(PdfExportRequest {
            page_start: Some(2),
            page_end: Some(4),
        }))
        .expect("valid range should map");

        assert_eq!(options.page_range, Some(PdfPageRange { start: 2, end: 4 }));
    }

    #[test]
    fn pdf_export_request_rejects_invalid_page_ranges_generically() {
        let invalid = [
            PdfExportRequest {
                page_start: Some(0),
                page_end: Some(1),
            },
            PdfExportRequest {
                page_start: Some(3),
                page_end: Some(2),
            },
            PdfExportRequest {
                page_start: Some(1),
                page_end: None,
            },
            PdfExportRequest {
                page_start: None,
                page_end: Some(1),
            },
        ];

        for request in invalid {
            let err = pdf_export_options_from_request(Some(request))
                .expect_err("invalid range should fail");
            assert_eq!(err, "PDF page range is invalid");
            assert!(!err.contains('/'));
            assert!(!err.contains("private"));
        }
    }

    #[test]
    fn pdf_file_result_reports_substitutions_for_the_requested_pages() {
        let dir = tempfile::tempdir().expect("temp dir should be created");
        let path = dir.path().join("export.pdf");
        let mut document = Document::new_untitled();
        document.sections[0].blocks = vec![
            paragraph_block("李李"),
            Block::PageBreak,
            paragraph_block("Cafe"),
        ];

        let full = write_pdf_to_path(&document, PdfExportOptions::default(), &path)
            .expect("full export should succeed");
        assert_eq!(full.encoding_replacement_count, 2);
        assert_eq!(full.warnings.len(), 1);
        assert_eq!(full.warnings[0].codepoint, u32::from('李'));
        assert_eq!(full.warnings[0].count, 2);
        assert_eq!(full.byte_len, fs::metadata(&path).unwrap().len());

        let options = PdfExportOptions {
            page_range: Some(PdfPageRange { start: 2, end: 2 }),
        };
        let clean = write_pdf_to_path(&document, options, &path)
            .expect("second page should export without substitutions");
        assert_eq!(clean.encoding_replacement_count, 0);
        assert!(clean.warnings.is_empty());
        assert_eq!(clean.byte_len, fs::metadata(path).unwrap().len());
    }

    #[test]
    fn image_import_embeds_asset_without_path_or_filename() {
        let dir = tempfile::tempdir().expect("temp dir should be created");
        let image_path = dir.path().join("private-client-logo.png");
        std::fs::write(&image_path, tiny_png()).expect("image should write");
        let mut session = DocumentSession::default();

        let document = import_image_into_session(&mut session, &image_path, Some(0), Some(1))
            .expect("image import should succeed");

        assert!(session.dirty);
        assert_eq!(document.sections[0].blocks.len(), 2);
        let Block::Image(image) = &document.sections[0].blocks[1] else {
            panic!("inserted block should be an image");
        };
        assert!(image.asset_id.starts_with("image-"));
        assert!(image.asset_id.ends_with(".png"));
        let asset = document
            .assets
            .get(&image.asset_id)
            .expect("asset should be embedded");
        assert_eq!(asset.media_type, "image/png");
        assert_eq!(asset.byte_len, tiny_png().len());
        assert_eq!(asset.bytes, tiny_png());
        assert_eq!(asset.original_name, None);

        let serialized = serde_json::to_string(&document).expect("document should serialize");
        assert!(!serialized.contains("private-client-logo"));
        assert!(!serialized.contains(dir.path().to_string_lossy().as_ref()));
    }

    #[test]
    fn image_import_strips_jpeg_metadata_payload_and_updates_byte_len() {
        let dir = tempfile::tempdir().expect("temp dir should be created");
        let image_path = dir.path().join("private-client-photo.jpg");
        let private_exif = b"PRIVATE-EXIF local/user/photo.jpg";
        let private_comment = b"PRIVATE-COMMENT camera serial";
        let jpeg = jpeg_with_metadata_segment(
            &jpeg_with_metadata_segment(&tiny_jpeg(), 0xe1, private_exif),
            0xfe,
            private_comment,
        );
        std::fs::write(&image_path, jpeg).expect("jpeg should write");
        let mut session = DocumentSession::default();

        let document = import_image_into_session(&mut session, &image_path, Some(0), Some(1))
            .expect("metadata-bearing jpeg should import");

        let Block::Image(image) = &document.sections[0].blocks[1] else {
            panic!("inserted block should be an image");
        };
        assert!(image.asset_id.ends_with(".jpg"));
        let asset = document
            .assets
            .get(&image.asset_id)
            .expect("asset should be embedded");
        assert_eq!(asset.media_type, "image/jpeg");
        assert_eq!(asset.byte_len, tiny_jpeg().len());
        assert_eq!(asset.bytes, tiny_jpeg());
        assert!(!asset
            .bytes
            .windows(private_exif.len())
            .any(|window| window == private_exif));
        assert!(!asset
            .bytes
            .windows(private_comment.len())
            .any(|window| window == private_comment));

        let serialized = serde_json::to_string(&document).expect("document should serialize");
        assert!(!serialized.contains("private-client-photo"));
        assert!(!serialized.contains(dir.path().to_string_lossy().as_ref()));
        assert!(!serialized.contains("PRIVATE-EXIF"));
        assert!(!serialized.contains("PRIVATE-COMMENT"));
    }

    #[test]
    fn image_import_accepts_safe_tiny_jpeg_without_metadata() {
        let dir = tempfile::tempdir().expect("temp dir should be created");
        let image_path = dir.path().join("local.jpeg");
        std::fs::write(&image_path, tiny_jpeg()).expect("jpeg should write");

        let (extension, media_type, bytes) =
            read_validated_image(&image_path).expect("safe jpeg should import");

        assert_eq!(extension, "jpg");
        assert_eq!(media_type, "image/jpeg");
        assert_eq!(bytes, tiny_jpeg());
    }

    #[test]
    fn image_import_accepts_jpeg_marker_fill_and_normalizes_it() {
        let dir = tempfile::tempdir().expect("temp dir should be created");
        let path = dir.path().join("padded.jpg");
        let original = tiny_jpeg();
        let mut padded = original.clone();
        padded.splice(8..8, [0xff, 0xff]);
        fs::write(&path, padded).expect("padded jpeg should write");

        let (_, _, sanitized) = read_validated_image(&path).expect("marker fill should import");
        assert_eq!(sanitized, original);
    }

    #[test]
    fn image_import_rejects_malformed_metadata_jpeg_without_private_leak() {
        let dir = tempfile::tempdir().expect("temp dir should be created");
        let image_path = dir.path().join("private-client-photo.jpg");
        let private_payload = b"PRIVATE-EXIF local/user/photo.jpg";
        let mut malformed = vec![0xff, 0xd8, 0xff, 0xe1, 0x00, 0x20];
        malformed.extend_from_slice(private_payload);
        std::fs::write(&image_path, malformed).expect("malformed jpeg should write");

        let err = read_validated_image(&image_path).expect_err("malformed jpeg should fail");

        assert_eq!(err, "image file is unsupported");
        assert!(!err.contains("PRIVATE-EXIF"));
        assert!(!err.contains("private-client-photo"));
        assert!(!err.contains(dir.path().to_string_lossy().as_ref()));
    }

    #[test]
    fn image_import_rejects_post_scan_jpeg_metadata_without_private_leak() {
        let dir = tempfile::tempdir().expect("temp dir should be created");
        let image_path = dir.path().join("private-client-photo.jpg");
        let private_payload = b"PRIVATE-COMMENT camera serial";
        let mut jpeg = tiny_jpeg();
        jpeg.truncate(jpeg.len() - 2);
        jpeg.extend_from_slice(&[0xff, 0xfe]);
        jpeg.extend_from_slice(&(private_payload.len() as u16 + 2).to_be_bytes());
        jpeg.extend_from_slice(private_payload);
        jpeg.extend_from_slice(&[0xff, 0xd9]);
        std::fs::write(&image_path, jpeg).expect("jpeg should write");

        let err = read_validated_image(&image_path).expect_err("post-scan metadata should fail");

        assert_eq!(err, "image file is unsupported");
        assert!(!err.contains("PRIVATE-COMMENT"));
        assert!(!err.contains("private-client-photo"));
        assert!(!err.contains(dir.path().to_string_lossy().as_ref()));
    }

    #[test]
    fn image_import_undo_removes_block_and_embedded_asset() {
        let dir = tempfile::tempdir().expect("temp dir should be created");
        let image_path = dir.path().join("logo.png");
        std::fs::write(&image_path, tiny_png()).expect("image should write");
        let mut session = DocumentSession::default();

        import_image_into_session(&mut session, &image_path, Some(0), Some(1))
            .expect("image import should succeed");

        let mut document = session.document.clone();
        session
            .undo
            .undo(&mut document)
            .expect("image import should undo as one change");

        assert!(document.assets.is_empty());
        assert_eq!(document.sections[0].blocks.len(), 1);
        assert!(!matches!(document.sections[0].blocks[0], Block::Image(_)));
    }

    #[test]
    fn image_and_contents_insertions_cannot_detach_a_pending_paragraph_break() {
        use word_core::{ParagraphBreakSide, TrackedChange, TrackedChangeKind};

        let dir = tempfile::tempdir().unwrap();
        let image_path = dir.path().join("generated.png");
        fs::write(&image_path, tiny_png()).unwrap();

        let mut session = DocumentSession::default();
        let insertion = TrackedChange::new(TrackedChangeKind::Insertion);
        let Block::Paragraph(mut left) = paragraph_block("First paragraph") else {
            unreachable!();
        };
        left.inlines.push(Inline::tracked_paragraph_break(
            insertion.clone(),
            0,
            ParagraphBreakSide::After,
        ));
        let Block::Paragraph(mut right) = paragraph_block("Second paragraph") else {
            unreachable!();
        };
        right.inlines.insert(
            0,
            Inline::tracked_paragraph_break(insertion, 0, ParagraphBreakSide::Before),
        );
        session.document.sections[0].blocks = vec![Block::Paragraph(left), Block::Paragraph(right)];

        let original = session.document.clone();
        let contents_error = session
            .apply_commands(vec![DocumentCommand::InsertOrUpdateTableOfContents {
                section_index: 0,
                block_index: 1,
            }])
            .unwrap_err();
        assert!(contents_error.contains("recorded paragraph break"));
        let image_error =
            import_image_into_session(&mut session, &image_path, Some(0), Some(1)).unwrap_err();
        assert!(image_error.contains("recorded paragraph break"));
        assert_eq!(session.document, original);
        assert!(!session.dirty);
        assert!(session.list_history().is_empty());
        let native_bytes = write_native_odt_bytes(&session.document).unwrap();
        let reopened = word_odf::read_odt_bytes(&native_bytes).unwrap();
        assert_eq!(reopened.sections[0].blocks, original.sections[0].blocks);

        import_image_into_session(&mut session, &image_path, Some(0), Some(2)).unwrap();
        assert!(session.dirty);
        assert_eq!(session.document.assets.len(), 1);
        session.undo.undo(&mut session.document).unwrap();
        assert_eq!(session.document, original);
    }

    #[test]
    fn image_import_appends_when_requested_index_is_out_of_range() {
        let dir = tempfile::tempdir().expect("temp dir should be created");
        let image_path = dir.path().join("local.png");
        std::fs::write(&image_path, tiny_png()).expect("image should write");
        let mut session = DocumentSession::default();

        let document = import_image_into_session(&mut session, &image_path, Some(0), Some(99))
            .expect("image import should succeed");

        assert!(matches!(
            document.sections[0].blocks.last(),
            Some(Block::Image(_))
        ));
    }

    #[test]
    fn image_import_rejects_wrong_extension_without_filename_leak() {
        let dir = tempfile::tempdir().expect("temp dir should be created");
        let image_path = dir.path().join("private-client-logo.txt");
        std::fs::write(&image_path, tiny_png()).expect("image should write");

        let err = read_validated_image(&image_path).expect_err("wrong extension should fail");

        assert_eq!(err, "image file is unsupported");
        assert!(!err.contains("private-client-logo"));
    }

    #[test]
    fn image_import_rejects_magic_extension_mismatch() {
        let dir = tempfile::tempdir().expect("temp dir should be created");
        let image_path = dir.path().join("logo.jpg");
        std::fs::write(&image_path, tiny_png()).expect("image should write");

        let err = read_validated_image(&image_path).expect_err("mismatch should fail");

        assert_eq!(err, "image file is unsupported");
    }

    #[test]
    fn image_import_rejects_traversal_and_oversized_inputs() {
        let err = validate_image_path("../private-logo.png").expect_err("traversal should fail");
        assert_eq!(err, "image file is unsupported");

        let dir = tempfile::tempdir().expect("temp dir should be created");
        let image_path = dir.path().join("large.png");
        let mut bytes = tiny_png();
        bytes.resize(MAX_IMAGE_BYTES as usize + 1, 0);
        std::fs::write(&image_path, bytes).expect("image should write");

        let err = read_validated_image(&image_path).expect_err("oversized image should fail");
        assert_eq!(err, IMAGE_TOO_LARGE_ERROR);
        assert!(!err.contains("large.png"));
    }

    #[test]
    fn image_import_rejects_huge_dimension_payloads() {
        let dir = tempfile::tempdir().expect("temp dir should be created");

        let png_path = dir.path().join("huge.png");
        std::fs::write(&png_path, png_with_dimensions(65535, 65535)).expect("png should write");
        assert_eq!(
            read_validated_image(&png_path).expect_err("huge png should fail"),
            "image file is unsupported"
        );

        let jpeg_path = dir.path().join("huge.jpg");
        std::fs::write(&jpeg_path, jpeg_with_dimensions(65535, 65535)).expect("jpeg should write");
        assert_eq!(
            read_validated_image(&jpeg_path).expect_err("huge jpeg should fail"),
            "image file is unsupported"
        );

        let webp_path = dir.path().join("huge.webp");
        std::fs::write(
            &webp_path,
            webp_with_chunk(b"VP8X", &vp8x_payload(16385, 1)),
        )
        .expect("webp should write");
        assert_eq!(
            read_validated_image(&webp_path).expect_err("huge webp should fail"),
            "image file is unsupported"
        );
    }

    #[test]
    fn image_import_enforces_pixel_area_cap() {
        let dir = tempfile::tempdir().expect("temp dir should be created");

        let png_path = dir.path().join("area.png");
        std::fs::write(&png_path, png_with_dimensions(8001, 8000)).expect("png should write");
        assert_eq!(
            read_validated_image(&png_path).expect_err("png pixel area should fail"),
            "image file is unsupported"
        );

        let jpeg_path = dir.path().join("area.jpg");
        std::fs::write(&jpeg_path, jpeg_with_dimensions(16384, 16384)).expect("jpeg should write");
        assert_eq!(
            read_validated_image(&jpeg_path).expect_err("jpeg pixel area should fail"),
            "image file is unsupported"
        );

        let boundary_path = dir.path().join("boundary.png");
        std::fs::write(&boundary_path, png_with_dimensions(8000, 8000)).expect("png should write");
        let (_, media_type, _) =
            read_validated_image(&boundary_path).expect("exact pixel cap should import");
        assert_eq!(media_type, "image/png");
    }

    #[test]
    fn image_import_accepts_small_webp_and_rejects_malformed_webp() {
        let dir = tempfile::tempdir().expect("temp dir should be created");

        let payloads = [
            ("vp8x.webp", webp_with_chunk(b"VP8X", &vp8x_payload(4, 4))),
            (
                "vp8.webp",
                webp_with_chunk(
                    b"VP8 ",
                    &[0x30, 0x01, 0x00, 0x9d, 0x01, 0x2a, 0x40, 0x00, 0x01, 0x00],
                ),
            ),
            (
                "vp8l.webp",
                webp_with_chunk(b"VP8L", &[0x2f, 0x0f, 0x00, 0x00, 0x00]),
            ),
        ];
        for (name, bytes) in payloads {
            let path = dir.path().join(name);
            std::fs::write(&path, bytes).expect("webp should write");
            let (extension, media_type, _) =
                read_validated_image(&path).expect("small webp should import");
            assert_eq!(extension, "webp");
            assert_eq!(media_type, "image/webp");
        }

        let malformed = dir.path().join("malformed.webp");
        std::fs::write(&malformed, webp_with_chunk(b"VP8X", &[0u8; 4])).expect("webp should write");
        assert_eq!(
            read_validated_image(&malformed).expect_err("truncated vp8x should fail"),
            "image file is unsupported"
        );
    }

    #[test]
    fn export_write_validates_extension_without_leaking_path() {
        let dir = tempfile::tempdir().expect("temp dir should be created");
        let target = dir.path().join("private-client-name.txt");
        let result = write_export_bytes_to_path("txt", &target, b"hello")
            .expect("export write should succeed");

        assert_eq!(result.format, "txt");
        assert_eq!(result.byte_len, 5);
        assert_eq!(
            std::fs::read_to_string(&target).expect("export should exist"),
            "hello"
        );
    }

    #[test]
    fn docx_paths_validate_extension_without_leaking_path() {
        let err = validate_path("private-client-name.odt", "docx")
            .expect_err("odt path should fail for docx conversion");

        assert_eq!(err, "expected .docx document path");
        assert!(!err.contains("private-client-name"));
    }

    #[test]
    fn docx_export_write_returns_format_and_byte_count_only() {
        let dir = tempfile::tempdir().expect("temp dir should be created");
        let target = dir.path().join("private-client-name.docx");
        let bytes = word_docx::write_docx_bytes(&Document::new_untitled())
            .expect("docx bytes should write");
        let result = write_export_bytes_to_path("docx", &target, &bytes)
            .expect("docx export write should succeed");

        assert_eq!(result.format, "docx");
        assert_eq!(result.byte_len, bytes.len() as u64);
        assert!(!result.format.contains("private-client-name"));
        word_docx::validate_docx_package(&bytes, word_docx::PackageLimits::default())
            .expect("exported docx package should validate");
    }

    #[test]
    fn docx_import_errors_do_not_leak_package_entry_names() {
        let err = safe_docx_import_error(word_docx::DocxError::UnsafePath {
            name: "C:/placeholder-private-document/document.xml".to_string(),
        });

        assert_eq!(err, "DOCX package contains unsupported or unsafe entries");
        assert!(!err.contains("placeholder-private-document"));
        assert!(!err.contains("document.xml"));
    }

    #[test]
    fn docx_export_errors_do_not_leak_internal_details() {
        let err = safe_docx_export_error(word_docx::DocxError::MissingDocument);

        assert_eq!(err, "DOCX export could not be prepared");
        assert!(!err.contains("document.xml"));
    }

    #[test]
    fn txt_export_path_rejects_wrong_extension_message_only() {
        let err = validate_path("private-client-name.html", "txt")
            .expect_err("wrong export extension should fail");

        assert_eq!(err, "expected .txt document path");
        assert!(!err.contains("private-client-name"));
    }

    #[test]
    fn rejects_parent_traversal() {
        let err = validate_path("../document.odt", "odt").expect_err("traversal should fail");

        assert_eq!(err, "path contains unsupported traversal");
    }

    #[test]
    fn recovery_tokens_reject_traversal_and_plain_paths() {
        assert!(
            validate_recovery_token("recovery-00000000-0000-4000-8000-000000000001.odt").is_ok()
        );
        assert!(validate_recovery_token(
            "recovery-v1-00000000000040008000000000000001-00000000000040008000000000000002.odt"
        )
        .is_ok());
        assert_eq!(
            validate_recovery_token("../private.odt").expect_err("traversal should fail"),
            "recovery token is invalid"
        );
        assert_eq!(
            validate_recovery_token("folder/recovery-private.odt").expect_err("path should fail"),
            "recovery token is invalid"
        );
        assert_eq!(
            validate_recovery_token("document.odt").expect_err("plain path should fail"),
            "recovery token is invalid"
        );
        assert_eq!(
            validate_recovery_token("recovery-document.odt")
                .expect_err("plain recovery name should fail"),
            "recovery token is invalid"
        );
    }

    #[test]
    fn recovery_token_generation_uses_versioned_opaque_components() {
        let mut document = Document::new_untitled();
        document.id = uuid::Uuid::from_u128(0x00000000_0000_4000_8000_000000000011);

        let token = recovery_token_for_document(&document);
        let parts = parse_recovery_token(&token).expect("generated token should validate");

        assert!(token.starts_with("recovery-v1-"));
        assert!(token.ends_with(".odt"));
        assert_eq!(parts.document_key, "00000000000040008000000000000011");
        assert!(!token.contains("Untitled"));
        assert!(!token.contains('/'));
        assert!(!token.contains('\\'));
    }

    #[test]
    fn recovery_autosave_writes_versioned_snapshots_and_bounds_per_document() {
        let dir = tempfile::tempdir().expect("temp dir should be created");
        let mut document = Document::new_untitled();
        document.id = uuid::Uuid::from_u128(0x00000000_0000_4000_8000_000000000021);

        let mut written_tokens = HashSet::new();
        for _ in 0..(RECOVERY_SNAPSHOTS_PER_DOCUMENT + 2) {
            let summary = write_recovery_document_in_dir(&document, dir.path())
                .expect("recovery snapshot should write");
            assert!(summary.token.starts_with("recovery-v1-"));
            assert!(summary.label.starts_with("Recovery draft "));
            assert!(!summary.label.contains("Untitled"));
            assert!(!summary.token.contains("Untitled"));
            written_tokens.insert(summary.token);
        }

        let summaries =
            list_recovery_documents_in_dir(dir.path()).expect("recovery snapshots should list");
        assert_eq!(summaries.len(), RECOVERY_SNAPSHOTS_PER_DOCUMENT);
        assert!(written_tokens.len() > RECOVERY_SNAPSHOTS_PER_DOCUMENT);
        for summary in summaries {
            assert!(summary.token.starts_with("recovery-v1-"));
            assert!(summary.label.starts_with("Recovery draft "));
            assert!(summary.byte_len > 0);
            assert!(!summary.label.contains("Untitled"));
        }
    }

    #[test]
    fn recovery_autosave_bounds_total_snapshot_count() {
        let dir = tempfile::tempdir().expect("temp dir should be created");

        for index in 0..(MAX_RECOVERY_SNAPSHOTS + 5) {
            let mut document = Document::new_untitled();
            document.id =
                uuid::Uuid::from_u128(0x00000000_0000_4000_8000_000000000100 + index as u128);
            write_recovery_document_in_dir(&document, dir.path())
                .expect("recovery snapshot should write");
        }

        let summaries =
            list_recovery_documents_in_dir(dir.path()).expect("recovery snapshots should list");
        assert_eq!(summaries.len(), MAX_RECOVERY_SNAPSHOTS);
        assert!(summaries
            .iter()
            .all(|summary| summary.label.starts_with("Recovery draft ")));
    }

    #[test]
    fn legacy_recovery_tokens_still_list_and_recover() {
        let dir = tempfile::tempdir().expect("temp dir should be created");
        let mut document = Document::new_untitled();
        document.id = uuid::Uuid::from_u128(0x00000000_0000_4000_8000_000000000031);
        let legacy_token = format!("recovery-{}.odt", document.id);
        let legacy_path = recovery_path_for_token_in_dir(&legacy_token, dir.path())
            .expect("legacy token should produce path");
        let bytes = word_odf::write_odt_bytes(&document).expect("document should write as ODT");
        ensure_private_recovery_dir_at(dir.path()).expect("recovery dir should be private");
        write_bytes_atomically(&legacy_path, &bytes, true).expect("legacy recovery should write");

        let summaries =
            list_recovery_documents_in_dir(dir.path()).expect("legacy recovery should list");
        assert_eq!(summaries.len(), 1);
        assert_eq!(summaries[0].token, legacy_token);
        assert_eq!(summaries[0].label, "Recovery draft 1");
        assert!(!summaries[0].label.contains("Untitled"));

        let mut session = DocumentSession {
            current_path: Some(PathBuf::from("document.odt")),
            dirty: false,
            ..Default::default()
        };
        let recovered = recover_document_from_dir(&legacy_token, dir.path(), &mut session)
            .expect("legacy recovery should recover");

        assert_eq!(recovered.meta.title, "Untitled Document");
        assert!(session.dirty);
        assert!(session.current_path.is_none());
    }

    #[cfg(unix)]
    #[test]
    fn symlinked_recovery_entries_are_not_listed_or_opened() {
        use std::os::unix::fs::symlink;

        let dir = tempfile::tempdir().expect("temp dir should be created");
        let external = tempfile::tempdir().expect("external temp dir should be created");
        let document = Document::new_untitled();
        let bytes = word_odf::write_odt_bytes(&document).expect("document should write as ODT");
        let target = external.path().join("target.odt");
        std::fs::write(&target, bytes).expect("external target should write");

        let token =
            "recovery-v1-00000000000040008000000000000061-00000000000040008000000000000062.odt";
        let symlink_path = dir.path().join(token);
        symlink(&target, &symlink_path).expect("recovery symlink should write");

        let summaries =
            list_recovery_documents_in_dir(dir.path()).expect("recovery list should succeed");
        assert!(summaries.is_empty());

        let mut session = DocumentSession::default();
        assert_eq!(
            recover_document_from_dir(token, dir.path(), &mut session)
                .expect_err("recovery symlink should not be opened"),
            "recovery token is invalid"
        );
        assert!(!session.dirty);
        assert!(session.current_path.is_none());
    }

    #[cfg(unix)]
    #[test]
    fn recovery_dir_rejects_symlink_root() {
        use std::os::unix::fs::symlink;

        let dir = tempfile::tempdir().expect("temp dir should be created");
        let external = tempfile::tempdir().expect("external temp dir should be created");
        let recovery_root = dir.path().join(RECOVERY_DIR_NAME);
        symlink(external.path(), &recovery_root).expect("symlink should write");

        assert_eq!(
            ensure_private_recovery_dir_at(&recovery_root)
                .expect_err("recovery dir symlink should fail"),
            RECOVERY_STORAGE_ERROR
        );
        assert_eq!(
            write_recovery_document_in_dir(&Document::new_untitled(), &recovery_root)
                .expect_err("recovery write should refuse symlinked dir"),
            RECOVERY_STORAGE_ERROR
        );
    }

    #[cfg(unix)]
    #[test]
    fn open_document_read_paths_reject_symlinked_files() {
        use std::os::unix::fs::symlink;

        let dir = tempfile::tempdir().expect("temp dir should be created");
        let external = tempfile::tempdir().expect("external temp dir should be created");
        let document = Document::new_untitled();
        let bytes = word_odf::write_odt_bytes(&document).expect("document should write as ODT");
        let target = external.path().join("target.odt");
        std::fs::write(&target, bytes).expect("external target should write");
        let odt_link = dir.path().join("document.odt");
        symlink(&target, &odt_link).expect("odt symlink should write");
        let docx_link = dir.path().join("document.docx");
        symlink(&target, &docx_link).expect("docx symlink should write");

        assert_eq!(
            read_document_from_path(&odt_link).expect_err("odt symlink should not open"),
            "document could not be opened"
        );
        assert_eq!(
            read_docx_document_from_path(&docx_link).expect_err("docx symlink should not open"),
            "document could not be opened"
        );
    }

    #[test]
    fn recovery_open_keeps_draft_dirty_and_unsaved() {
        let dir = tempfile::tempdir().expect("temp dir should be created");
        let mut document = Document::new_untitled();
        document.id = uuid::Uuid::from_u128(0x00000000_0000_4000_8000_000000000041);
        let summary = write_recovery_document_in_dir(&document, dir.path())
            .expect("recovery snapshot should write");
        let mut session = DocumentSession {
            current_path: Some(PathBuf::from("document.odt")),
            dirty: false,
            ..Default::default()
        };

        let recovered = recover_document_from_dir(&summary.token, dir.path(), &mut session)
            .expect("recovery snapshot should open");

        assert_eq!(recovered.meta.title, "Untitled Document");
        assert!(session.dirty);
        assert!(session.current_path.is_none());
    }

    #[test]
    fn recovery_discard_is_scoped_to_selected_validated_token() {
        let dir = tempfile::tempdir().expect("temp dir should be created");
        let mut first = Document::new_untitled();
        first.id = uuid::Uuid::from_u128(0x00000000_0000_4000_8000_000000000051);
        let mut second = Document::new_untitled();
        second.id = uuid::Uuid::from_u128(0x00000000_0000_4000_8000_000000000052);
        let first_summary = write_recovery_document_in_dir(&first, dir.path())
            .expect("first recovery snapshot should write");
        let second_summary = write_recovery_document_in_dir(&second, dir.path())
            .expect("second recovery snapshot should write");
        let plain_path = dir.path().join("document.odt");
        std::fs::write(&plain_path, b"not a recovery token").expect("plain file should write");

        discard_recovery_from_dir(&first_summary.token, dir.path())
            .expect("selected recovery should discard");

        assert!(
            !recovery_path_for_token_in_dir(&first_summary.token, dir.path())
                .expect("first token should stay valid")
                .exists()
        );
        assert!(
            recovery_path_for_token_in_dir(&second_summary.token, dir.path())
                .expect("second token should stay valid")
                .exists()
        );
        assert!(plain_path.exists());
        assert_eq!(
            discard_recovery_from_dir("../document.odt", dir.path())
                .expect_err("traversal discard should fail"),
            "recovery token is invalid"
        );
        assert_eq!(
            discard_recovery_from_dir("document.odt", dir.path())
                .expect_err("plain discard should fail"),
            "recovery token is invalid"
        );
    }

    #[test]
    fn recent_summaries_do_not_expose_paths_or_filenames() {
        let mut session = DocumentSession::default();
        let private_path = PathBuf::from("private-client-name.odt");

        remember_recent_path(&mut session, private_path.clone());
        session.current_path = Some(private_path);

        let summaries = recent_summaries(&session);

        assert_eq!(summaries.len(), 1);
        assert!(summaries[0].is_current);
        assert_eq!(summaries[0].label, "Recent document 1");
        assert_eq!(summaries[0].token, "recent-1");
        assert!(!summaries[0].label.contains("private-client-name"));
        assert!(!summaries[0].token.contains("private-client-name"));
    }

    #[test]
    fn document_history_lists_bounded_text_near_the_changed_block() {
        let mut session = DocumentSession {
            current_path: Some(PathBuf::from("private-draft.odt")),
            protected_odt_path: Some(PathBuf::from("private-import.odt")),
            ..Default::default()
        };
        assert!(session.list_history().is_empty());
        session.document.meta.modified_at = "2024-06-03T19:00:00Z".parse().unwrap();
        let prefix = "商".repeat(90);
        let suffix = "extra content ".repeat(20);
        let historical = format!("{prefix} Before\nchange {suffix}");
        let intermediate = format!("{prefix} Second\tchange {suffix}");
        let current = format!("{prefix} Current change {suffix}");
        session.document.sections[0].blocks = vec![
            paragraph_block("Unchanged first paragraph"),
            paragraph_block(&historical),
        ];
        let stats = session.document.stats();
        for text in [&intermediate, &current] {
            session
                .apply_commands(vec![DocumentCommand::ReplaceBlock {
                    section_index: 0,
                    block_index: 1,
                    block: paragraph_block(text),
                }])
                .unwrap();
        }

        let rows = session.list_history();
        assert_eq!(rows.len(), 2);
        assert!(rows[0].preview.contains("Second change"));
        assert!(rows[1].preview.contains("Before change"));
        assert_eq!(rows[1].modified_at, "2024-06-03T19:00:00Z");
        assert_eq!(rows[1].word_count, stats.word_count);
        assert_eq!(rows[1].block_count, 2);
        assert_ne!(rows[0].token, rows[1].token);
        for row in &rows {
            assert!(row.preview.chars().count() <= 128);
            assert!(!row.preview.contains("Unchanged first paragraph"));
            assert!(!row.preview.chars().any(char::is_control));
        }
        let serialized = serde_json::to_string(&rows).unwrap();
        assert!(!serialized.contains("private-draft.odt"));
        assert!(!serialized.contains("private-import.odt"));
    }

    #[test]
    fn restoring_document_history_retains_paths_and_marks_the_draft_dirty() {
        let dir = tempfile::tempdir().unwrap();
        let saved_path = dir.path().join("draft.odt");
        let protected_path = dir.path().join("protected-original.odt");
        let recovery = dir.path().join("recovery");
        let mut session = DocumentSession {
            protected_odt_path: Some(protected_path.clone()),
            ..Default::default()
        };
        session.document.sections[0].blocks = vec![paragraph_block("Earlier text")];
        session
            .apply_commands(vec![DocumentCommand::ReplaceBlock {
                section_index: 0,
                block_index: 0,
                block: paragraph_block("Saved text"),
            }])
            .unwrap();
        let earlier = session.list_history().remove(0);
        session.save_odt(saved_path.clone(), &recovery).unwrap();
        let saved_bytes = fs::read(&saved_path).unwrap();
        let saved_draft = session.document.clone();
        assert!(!session.dirty);

        let restored = session.restore_history(&earlier.token).unwrap();
        assert_eq!(
            restored.sections[0].blocks,
            vec![paragraph_block("Earlier text")]
        );
        assert_eq!(restored.id, saved_draft.id);
        assert!(session.dirty);
        assert_eq!(session.current_path.as_ref(), Some(&saved_path));
        assert_eq!(session.protected_odt_path.as_ref(), Some(&protected_path));
        assert_eq!(
            session.save_odt(protected_path, &recovery).unwrap_err(),
            PROTECTED_ODT_ERROR
        );
        assert_eq!(fs::read(&saved_path).unwrap(), saved_bytes);

        session.undo.undo(&mut session.document).unwrap();
        assert_eq!(session.document, saved_draft);
        session.undo.redo(&mut session.document).unwrap();
        assert_eq!(session.document, restored);
    }

    #[test]
    fn history_tokens_from_replaced_documents_do_not_attach_to_new_edits() {
        let mut session = DocumentSession::default();
        let edit_title = |session: &mut DocumentSession| {
            session
                .apply_commands(vec![DocumentCommand::UpdateTitle {
                    title: "Edited title".into(),
                }])
                .unwrap();
            session.list_history().remove(0).token
        };
        let old_token = edit_title(&mut session);
        session.replace(Document::new_untitled(), false);
        assert!(session.list_history().is_empty());
        assert_eq!(
            session.restore_history(&old_token).unwrap_err(),
            HISTORY_ENTRY_UNAVAILABLE
        );
        assert!(!session.dirty);
        let current_token = edit_title(&mut session);
        let draft = session.document.clone();
        assert_ne!(old_token, current_token);
        for token in [old_token.as_str(), "../bad.odt"] {
            assert_eq!(
                session.restore_history(token).unwrap_err(),
                HISTORY_ENTRY_UNAVAILABLE
            );
        }
        assert_eq!(session.document, draft);
        assert_eq!(session.list_history().remove(0).token, current_token);
    }

    #[test]
    fn file_state_reports_dirty_without_path_details() {
        let dir = tempfile::tempdir().expect("temp dir should be created");
        let mut session = DocumentSession {
            dirty: true,
            ..Default::default()
        };
        remember_recent_path(&mut session, PathBuf::from("private-draft.odt"));

        let state = document_file_state_from_session(&session, dir.path());

        assert!(state.dirty);
        assert!(!state.has_current_path);
        assert_eq!(state.recent_documents[0].label, "Recent document 1");
    }

    #[test]
    fn blank_document_edits_formatting_save_and_reopen_preserve_the_draft() {
        let dir = tempfile::tempdir().expect("temp dir should be created");
        let target = dir.path().join("draft.odt");
        let recovery = dir.path().join("recovery");
        let mut session = DocumentSession::default();
        let draft_id = session.document.id;
        assert_eq!(session.document.stats().word_count, 0);

        let mut formatted = paragraph_block("A local draft");
        let Block::Paragraph(paragraph) = &mut formatted else {
            panic!("draft text should be in a paragraph");
        };
        paragraph.inlines[0].marks.push(word_core::InlineMark::Bold);

        let typed = DocumentCommand::ReplaceBlock {
            section_index: 0,
            block_index: 0,
            block: paragraph_block("A local draft"),
        };
        let format = DocumentCommand::ReplaceBlock {
            section_index: 0,
            block_index: 0,
            block: formatted.clone(),
        };
        session
            .apply_commands(vec![typed])
            .expect("type in blank draft");
        session.apply_commands(vec![format]).expect("format draft");
        assert!(session.dirty);

        let missing_parent = dir.path().join("missing/failed.odt");
        assert!(session.save_odt(missing_parent, &recovery).is_err());
        assert!(session.dirty);
        assert!(session.current_path.is_none());
        assert_eq!(session.document.sections[0].blocks, vec![formatted.clone()]);

        let saved = session
            .save_odt(target.clone(), &recovery)
            .expect("save draft as ODT");
        assert!(!saved.dirty);
        assert!(saved.has_current_path);
        assert!(saved.recovery_warning.is_none());
        assert_eq!(saved.recent_documents.len(), 1);
        let original_bytes = fs::read(&target).expect("saved bytes are present");

        session
            .apply_commands(vec![DocumentCommand::UpdateTitle {
                title: "Unsaved title".to_string(),
            }])
            .expect("edit saved draft");
        assert!(session.open_odt(dir.path().join("missing.odt")).is_err());
        assert_eq!(session.document.id, draft_id);
        assert_eq!(session.current_path.as_ref(), Some(&target));
        assert_eq!(session.document.meta.title, "Unsaved title");
        assert!(session.dirty);
        assert_eq!(
            fs::read(&target).expect("previous save is intact"),
            original_bytes
        );
        drop(session);

        let mut reopened_session = DocumentSession::default();
        let reopened = reopened_session
            .open_odt(target)
            .expect("reopen after closing draft");
        assert_eq!(reopened.sections[0].blocks, vec![formatted]);
        assert_eq!(reopened.meta.title, "Untitled Document");
        assert!(!reopened_session.dirty);
    }

    #[test]
    fn completed_save_reports_recovery_enumeration_error_as_separate_warning() {
        let dir = tempfile::tempdir().expect("temp dir should be created");
        let target = dir.path().join("draft.odt");
        let recovery = dir.path().join("private-recovery-folder");
        fs::write(&recovery, b"not a directory").expect("unusable recovery root should exist");
        let mut session = DocumentSession::default();
        let block = paragraph_block("Saved despite the recovery warning");
        session
            .apply_commands(vec![DocumentCommand::ReplaceBlock {
                section_index: 0,
                block_index: 0,
                block: block.clone(),
            }])
            .expect("document should be editable");

        assert!(list_recovery_documents_in_dir(&recovery).is_err());
        let state = session
            .save_odt(target.clone(), &recovery)
            .expect("save succeeds anyway");
        assert!(state.has_current_path);
        assert!(!state.dirty);
        assert_eq!(
            state.recovery_warning.as_deref(),
            Some(RECOVERY_STORAGE_ERROR)
        );
        assert!(state.recovery_documents.is_empty());
        assert_eq!(session.current_path.as_ref(), Some(&target));
        let reopened = read_document_from_path(&target).expect("saved file must reopen");
        assert_eq!(reopened.sections[0].blocks, vec![block]);
        assert!(!serde_json::to_string(&state)
            .unwrap()
            .contains("private-recovery-folder"));
    }

    #[test]
    fn lossy_odt_import_protects_the_source_and_allows_editing_a_copy() {
        use std::io::Cursor;
        use zip::{write::SimpleFileOptions, CompressionMethod, ZipWriter};

        let content = br#"<office:document-content
            xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0"
            xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" office:version="1.3">
          <office:body><office:text>
            <text:p>Before</text:p>
            <text:section text:name="Section1"><text:p>Inside</text:p></text:section>
            <text:p>After</text:p>
          </office:text></office:body>
        </office:document-content>"#;
        let mut package = ZipWriter::new(Cursor::new(Vec::new()));
        let stored = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
        package.start_file("mimetype", stored).unwrap();
        package
            .write_all(b"application/vnd.oasis.opendocument.text")
            .unwrap();
        package.start_file("content.xml", stored).unwrap();
        package.write_all(content).unwrap();
        let foreign = package.finish().unwrap().into_inner();

        let dir = tempfile::tempdir().expect("temp dir should be created");
        let source = dir.path().join("original.odt");
        let copy = dir.path().join("copy.odt");
        let recovery = dir.path().join("recovery");
        fs::write(&source, &foreign).expect("foreign ODT should write");
        let mut session = DocumentSession::default();
        let imported = session
            .open_odt(source.clone())
            .expect("foreign section should open");
        assert!(!imported.warnings.is_empty());
        assert_eq!(imported.sections[0].blocks.len(), 3);
        assert!(document_file_state_from_session(&session, &recovery).overwrite_protected);

        session
            .apply_commands(vec![DocumentCommand::UpdateTitle {
                title: "Edited copy".to_string(),
            }])
            .expect("edit imported document");
        assert_eq!(
            session.save_odt(source.clone(), &recovery).unwrap_err(),
            PROTECTED_ODT_ERROR
        );
        assert!(session.dirty);
        assert_eq!(fs::read(&source).unwrap(), foreign);
        #[cfg(unix)]
        {
            let alias = dir.path().join("alias.odt");
            fs::hard_link(&source, &alias).expect("source hard link should be possible");
            assert_eq!(
                session.save_odt(alias, &recovery).unwrap_err(),
                PROTECTED_ODT_ERROR
            );
        }

        let saved = session
            .save_odt(copy.clone(), &recovery)
            .expect("different path is safe");
        assert!(!saved.dirty);
        assert!(!saved.overwrite_protected);
        assert_eq!(
            session.save_odt(source.clone(), &recovery).unwrap_err(),
            PROTECTED_ODT_ERROR
        );
        assert_eq!(fs::read(&source).unwrap(), foreign);
        let reopened = read_document_from_path(&copy).expect("copy should reopen");
        assert_eq!(reopened.sections[0].blocks, imported.sections[0].blocks);
        assert_eq!(reopened.meta.title, "Edited copy");

        let snapshot = write_recovery_document_in_dir(&session.document, &recovery)
            .expect("protective recovery copy should write");
        let restored = recover_document_from_dir(&snapshot.token, &recovery, &mut session)
            .expect("recovery copy should reopen separately from the original");
        assert_eq!(restored.sections[0].blocks, imported.sections[0].blocks);
        assert!(session.current_path.is_none());
        assert!(session.dirty);

        let templates = dir.path().join("templates");
        let template = save_user_template_document_to_dir(&restored, "Section copy", &templates)
            .expect("local template copy should write");
        let template = read_user_template_document_from_dir(&template.id, &templates)
            .expect("local template copy should reopen");
        session.replace(template, false);
        assert_eq!(
            session.document.sections[0].blocks,
            imported.sections[0].blocks
        );
        assert!(session.current_path.is_none());
        assert_eq!(fs::read(&source).unwrap(), foreign);
    }

    #[test]
    fn save_and_autosave_refuse_an_unreadable_odt_before_replacing_files() {
        let dir = tempfile::tempdir().expect("temp dir should be created");
        let path = dir.path().join("draft.odt");
        let recovery = dir.path().join("recovery");
        let templates = dir.path().join("templates");
        let mut session = DocumentSession::default();
        for image_number in 1..=6 {
            let id = format!("image-{image_number}.png");
            let mut bytes = png_with_dimensions(2048, 1024);
            // Pad a small PNG header to exercise the ZIP entry and aggregate byte limits
            // without making the outcome depend on a particular encoder or compression ratio.
            bytes.resize(6_293_028, 0);
            session.document.assets.insert(
                id.clone(),
                AssetRef {
                    id: id.clone(),
                    media_type: "image/png".to_string(),
                    byte_len: bytes.len(),
                    bytes,
                    original_name: None,
                },
            );
            session.document.sections[0]
                .blocks
                .push(Block::Image(ImageBlock {
                    asset_id: id,
                    presentation: ImagePresentation::default(),
                    alt_text: None,
                }));
            session.dirty = true;
            if image_number == 5 {
                session
                    .save_odt(path.clone(), &recovery)
                    .expect("five images should save");
            }
        }
        let prior = fs::read(&path).expect("five-image ODT should exist");
        let reopened = read_document_from_path(&path).expect("five-image save must reopen");
        assert_eq!(reopened.assets.len(), 5);
        let prior_snapshot = write_recovery_document_in_dir(&reopened, &recovery)
            .expect("five-image recovery draft should write");

        let error = session.save_odt(path.clone(), &recovery).unwrap_err();
        assert_eq!(error, word_odf::OdtError::ExpandedSizeTooLarge.to_string());
        assert!(session.dirty);
        assert_eq!(session.current_path.as_ref(), Some(&path));
        assert_eq!(fs::read(&path).unwrap(), prior);
        assert!(write_recovery_document_in_dir(&session.document, &recovery).is_err());
        assert!(
            save_user_template_document_to_dir(&session.document, "Too large", &templates).is_err()
        );
        let recovery_documents = list_recovery_documents_in_dir(&recovery).unwrap();
        assert_eq!(recovery_documents.len(), 1);
        assert_eq!(recovery_documents[0].token, prior_snapshot.token);
        assert!(regular_files_in(&templates).is_empty());
    }

    #[test]
    fn save_as_refuses_oversized_content_xml_and_preserves_existing_destination() {
        let dir = tempfile::tempdir().expect("temp dir should be created");
        let path = dir.path().join("prior.odt");
        let mut session = DocumentSession::default();
        write_document_to_path(&session.document, &path).expect("prior document should write");
        let prior = fs::read(&path).unwrap();
        let max_xml_bytes = word_odf::PackageLimits::default().max_entry_size as usize;
        session.document.sections[0].blocks = vec![paragraph_block(&"w".repeat(max_xml_bytes))];
        session.dirty = true;

        assert_eq!(
            session
                .save_odt(path.clone(), &dir.path().join("recovery"))
                .unwrap_err(),
            word_odf::OdtError::EntryTooLarge {
                name: "content.xml".to_string()
            }
            .to_string()
        );
        assert!(session.dirty);
        assert!(session.current_path.is_none());
        assert_eq!(fs::read(&path).unwrap(), prior);
    }

    #[test]
    fn document_session_keeps_batch_and_history_unchanged_on_invalid_command() {
        let mut session = DocumentSession::default();
        let initial = session.document.clone();
        let rename = DocumentCommand::UpdateTitle {
            title: "Draft".to_string(),
        };
        let invalid = DocumentCommand::DeleteBlock {
            section_index: 0,
            block_index: 5,
        };
        assert!(session
            .apply_commands(vec![rename.clone(), invalid])
            .is_err());
        assert_eq!(session.document, initial);
        assert!(!session.dirty);
        assert!(session.undo.undo(&mut session.document).is_err());
        assert_eq!(session.apply_commands(Vec::new()).unwrap(), initial);
        assert!(!session.dirty);

        let insert = DocumentCommand::InsertBlock {
            section_index: 0,
            block_index: 1,
            block: paragraph_block("One history entry"),
        };
        let edited = session.apply_commands(vec![rename, insert]).unwrap();
        assert_eq!(edited.meta.title, "Draft");
        assert_eq!(edited.sections[0].blocks.len(), 2);
        assert!(session.dirty);
        session.undo.undo(&mut session.document).unwrap();
        assert_eq!(session.document, initial);
    }

    #[test]
    fn templates_are_generated_and_generic() {
        let summaries = template_summaries();

        let expected_ids = vec![
            "blank",
            "report",
            "letter",
            "project-report",
            "resume",
            "meeting-minutes",
            "memo",
            "invoice",
            "flyer",
        ];
        assert_eq!(
            summaries
                .iter()
                .map(|template| template.id.as_str())
                .collect::<Vec<_>>(),
            expected_ids
        );

        let denied_fragments = [
            "private",
            "/Users/",
            "/Volumes/",
            "../",
            "C:\\",
            "file:",
            "localhost",
            "127.0.0.1",
            "900Labs",
            "samir",
            "john",
            "jane",
            "acme",
            "globex",
        ];
        for summary in summaries {
            assert!(!summary.name.trim().is_empty());
            assert!(!summary.description.trim().is_empty());

            let document = build_template_document(&summary.id)
                .unwrap_or_else(|_| panic!("{} template should exist", summary.id));
            let serialized =
                serde_json::to_string(&document).expect("template should serialize to JSON");
            let exported_text =
                word_export::export_txt(&document).expect("template text should export");
            let combined = format!(
                "{}\n{}\n{}\n{}\n{}",
                summary.name, summary.description, summary.source, serialized, exported_text
            )
            .to_lowercase();

            for denied_fragment in denied_fragments {
                assert!(
                    !combined.contains(&denied_fragment.to_lowercase()),
                    "{} template should not contain {}",
                    summary.id,
                    denied_fragment
                );
            }
        }
    }

    #[test]
    fn generated_templates_round_trip_through_odt() {
        for summary in template_summaries() {
            let document = build_template_document(&summary.id)
                .unwrap_or_else(|_| panic!("{} template should exist", summary.id));
            let bytes = word_odf::write_odt_bytes(&document)
                .unwrap_or_else(|_| panic!("{} template should write as odt", summary.id));
            let parsed = word_odf::read_odt_bytes(&bytes)
                .unwrap_or_else(|_| panic!("{} template should reopen as odt", summary.id));

            assert_eq!(parsed.meta.title, document.meta.title);
            assert_eq!(
                parsed.sections[0].blocks.len(),
                document.sections[0].blocks.len()
            );
        }
    }

    #[test]
    fn table_heavy_templates_include_table_blocks() {
        let invoice = build_template_document("invoice").expect("invoice template should exist");
        let project_report =
            build_template_document("project-report").expect("project template should exist");

        assert!(document_has_table(&invoice));
        assert!(document_has_table(&project_report));
    }

    #[test]
    fn unknown_template_is_rejected_without_path_handling() {
        for template_id in ["unknown", "../report", "/tmp/report", "C:\\draft\\report"] {
            let err =
                build_template_document(template_id).expect_err("unknown template id should fail");

            assert_eq!(err, "template is unavailable");
            assert!(!err.contains(template_id));
        }
    }

    #[test]
    fn user_template_names_are_sanitized_without_path_or_filename_leaks() {
        assert_eq!(
            sanitize_user_template_name("  Weekly   Plan!  "),
            "Weekly Plan"
        );
        assert_eq!(
            sanitize_user_template_name("folder/private-client-name.odt"),
            USER_TEMPLATE_DEFAULT_NAME
        );
        assert_eq!(
            sanitize_user_template_name("folder\\private-client-name.docx"),
            USER_TEMPLATE_DEFAULT_NAME
        );
        assert_eq!(
            sanitize_user_template_name("account@example.invalid"),
            USER_TEMPLATE_DEFAULT_NAME
        );
        assert_eq!(sanitize_user_template_name(""), USER_TEMPLATE_DEFAULT_NAME);
    }

    #[test]
    fn user_template_ids_are_opaque_and_reject_paths() {
        let id = fixed_user_template_id();

        assert_eq!(
            validate_user_template_id(&id).expect("id should validate"),
            id
        );
        for rejected in [
            "report",
            "private-client",
            "../user-template-v1-11111111111111111111111111111111",
            "/tmp/user-template-v1-11111111111111111111111111111111",
            "user-template-v1-private-client-name",
            "user-template-v1-11111111111111111111111111111111.odt",
        ] {
            let err = validate_user_template_id(rejected).expect_err("id should fail");
            assert_eq!(err, TEMPLATE_UNAVAILABLE_ERROR);
            assert!(!err.contains(rejected));
        }
    }

    #[test]
    fn user_template_save_list_load_and_delete_round_trip() {
        let dir = tempfile::tempdir().expect("temp dir should be created");
        let mut document = Document::new_untitled();
        document.meta.title = "Private Draft Title".to_string();
        document.sections[0].blocks =
            vec![paragraph_block("Hidden body text should not summarize")];

        let summary = save_user_template_document_to_dir(&document, "Local Planning", dir.path())
            .expect("template should save");

        assert!(summary.id.starts_with(USER_TEMPLATE_ID_PREFIX));
        assert_ne!(summary.id, "Local Planning");
        assert_eq!(summary.name, "Local Planning");
        assert_eq!(summary.source, USER_TEMPLATE_SOURCE);
        assert_eq!(summary.description, USER_TEMPLATE_DESCRIPTION);
        assert!(summary.is_user);
        assert!(summary.deletable);

        let combined_summary =
            serde_json::to_string(&summary).expect("summary should serialize to JSON");
        assert!(!combined_summary.contains("Hidden body text"));
        assert!(!combined_summary.contains("Private Draft Title"));

        let summaries = list_templates_with_user_root(dir.path())
            .expect("templates should list with user item");
        assert!(summaries.iter().any(|template| template.id == "blank"));
        assert!(summaries.iter().any(|template| template.id == summary.id));

        let loaded = read_user_template_document_from_dir(&summary.id, dir.path())
            .expect("template should load");
        assert_ne!(loaded.id, document.id);
        assert_eq!(loaded.meta.title, document.meta.title);
        assert!(word_export::export_txt(&loaded)
            .expect("loaded text should export")
            .contains("Hidden body text should not summarize"));

        delete_user_template_from_dir(&summary.id, dir.path()).expect("template should delete");
        let remaining =
            user_template_summaries_in_dir(dir.path()).expect("user templates should relist");
        assert!(remaining.is_empty());
        assert!(regular_files_in(dir.path()).is_empty());
    }

    #[test]
    fn user_template_storage_unavailable_still_lists_generated_templates() {
        let dir = tempfile::tempdir().expect("temp dir should be created");
        let blocked_template_root = dir.path().join("templates");
        std::fs::write(&blocked_template_root, b"not a directory")
            .expect("blocking file should write");

        let summaries = list_templates_resilient_with_user_root(&blocked_template_root);

        assert_eq!(summaries.len(), template_summaries().len());
        assert!(summaries.iter().any(|template| template.id == "blank"));
        assert!(summaries.iter().all(|template| !template.is_user));
        assert!(summaries.iter().all(|template| !template.deletable));
    }

    #[test]
    fn path_shaped_user_template_name_does_not_leak_in_summary() {
        let dir = tempfile::tempdir().expect("temp dir should be created");
        let document = Document::new_untitled();

        let summary = save_user_template_document_to_dir(
            &document,
            "folder/private-client-name.odt",
            dir.path(),
        )
        .expect("template should save");
        let summary_json = serde_json::to_string(&summary).expect("summary should serialize");

        assert_eq!(summary.name, USER_TEMPLATE_DEFAULT_NAME);
        assert!(!summary_json.contains("private-client-name"));
        assert!(!summary_json.contains(".odt"));
        assert!(!summary.id.contains("User Template"));
    }

    #[test]
    fn malformed_user_template_load_returns_generic_error() {
        let dir = tempfile::tempdir().expect("temp dir should be created");
        let id = fixed_user_template_id();
        write_test_user_template_metadata(dir.path(), &id, "Private Client");
        let odt_path =
            user_template_odt_path_for_id(&id, dir.path()).expect("template path should validate");
        std::fs::write(&odt_path, b"not an odt package").expect("malformed template should write");

        let err = read_user_template_document_from_dir(&id, dir.path())
            .expect_err("malformed template should fail");

        assert_eq!(err, TEMPLATE_UNAVAILABLE_ERROR);
        assert!(!err.contains("Private Client"));
        assert!(!err.contains(odt_path.to_string_lossy().as_ref()));
    }

    #[test]
    fn user_template_load_requires_metadata_sidecar() {
        let dir = tempfile::tempdir().expect("temp dir should be created");
        let id = fixed_user_template_id();
        let document = Document::new_untitled();
        let bytes = word_odf::write_odt_bytes(&document).expect("template ODT should write");
        let odt_path =
            user_template_odt_path_for_id(&id, dir.path()).expect("template path should validate");
        std::fs::write(&odt_path, bytes).expect("orphan template should write");

        let err = read_user_template_document_from_dir(&id, dir.path())
            .expect_err("orphan ODT should not load as a template");
        let summaries =
            user_template_summaries_in_dir(dir.path()).expect("listing should skip orphan ODT");

        assert_eq!(err, TEMPLATE_UNAVAILABLE_ERROR);
        assert!(summaries.is_empty());
        assert!(!err.contains(odt_path.to_string_lossy().as_ref()));
    }

    #[test]
    fn oversized_user_template_load_returns_generic_error() {
        let dir = tempfile::tempdir().expect("temp dir should be created");
        let id = fixed_user_template_id();
        write_test_user_template_metadata(dir.path(), &id, "Oversized Template");
        let odt_path =
            user_template_odt_path_for_id(&id, dir.path()).expect("template path should validate");
        let file = std::fs::File::create(&odt_path).expect("oversized file should create");
        file.set_len(MAX_DOCUMENT_BYTES + 1)
            .expect("oversized file length should set");

        let err = read_user_template_document_from_dir(&id, dir.path())
            .expect_err("oversized template should fail");

        assert_eq!(err, TEMPLATE_UNAVAILABLE_ERROR);
        assert!(!err.contains("Oversized Template"));
        assert!(!err.contains(odt_path.to_string_lossy().as_ref()));
    }

    #[test]
    fn non_regular_user_template_file_is_rejected() {
        let dir = tempfile::tempdir().expect("temp dir should be created");
        let id = fixed_user_template_id();
        write_test_user_template_metadata(dir.path(), &id, "Directory Template");
        let odt_path =
            user_template_odt_path_for_id(&id, dir.path()).expect("template path should validate");
        std::fs::create_dir(&odt_path).expect("directory placeholder should create");

        let err = read_user_template_document_from_dir(&id, dir.path())
            .expect_err("directory template should fail");
        let summaries =
            user_template_summaries_in_dir(dir.path()).expect("listing should skip invalid entry");

        assert_eq!(err, TEMPLATE_UNAVAILABLE_ERROR);
        assert!(summaries.is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn symlinked_user_template_file_is_not_listed_or_opened() {
        use std::os::unix::fs::symlink;

        let dir = tempfile::tempdir().expect("temp dir should be created");
        let external = tempfile::tempdir().expect("external temp dir should be created");
        let id = fixed_user_template_id();
        let document = Document::new_untitled();
        let target = external.path().join("target.odt");
        let bytes = word_odf::write_odt_bytes(&document).expect("target ODT should write");
        std::fs::write(&target, bytes).expect("target should write");
        write_test_user_template_metadata(dir.path(), &id, "Symlink Template");
        let odt_path =
            user_template_odt_path_for_id(&id, dir.path()).expect("template path should validate");
        symlink(&target, &odt_path).expect("symlink should write");

        let summaries =
            user_template_summaries_in_dir(dir.path()).expect("listing should skip symlink");
        let err = read_user_template_document_from_dir(&id, dir.path())
            .expect_err("symlink template should fail");

        assert!(summaries.is_empty());
        assert_eq!(err, TEMPLATE_UNAVAILABLE_ERROR);
    }

    #[cfg(unix)]
    #[test]
    fn saved_user_templates_use_owner_only_permissions() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().expect("temp dir should be created");
        let document = Document::new_untitled();
        let summary = save_user_template_document_to_dir(&document, "Local Template", dir.path())
            .expect("template should save");
        let odt_path = user_template_odt_path_for_id(&summary.id, dir.path())
            .expect("template path should validate");
        let metadata_path = user_template_metadata_path_for_id(&summary.id, dir.path())
            .expect("metadata path should validate");

        let dir_mode = std::fs::metadata(dir.path())
            .expect("dir metadata should exist")
            .permissions()
            .mode()
            & 0o777;
        let odt_mode = std::fs::metadata(&odt_path)
            .expect("template metadata should exist")
            .permissions()
            .mode()
            & 0o777;
        let metadata_mode = std::fs::metadata(&metadata_path)
            .expect("template metadata should exist")
            .permissions()
            .mode()
            & 0o777;

        assert_eq!(dir_mode, 0o700);
        assert_eq!(odt_mode, 0o600);
        assert_eq!(metadata_mode, 0o600);
    }

    fn document_has_table(document: &Document) -> bool {
        document.sections.iter().any(|section| {
            section
                .blocks
                .iter()
                .any(|block| matches!(block, Block::Table(_)))
        })
    }

    #[test]
    fn atomic_temp_path_does_not_copy_target_filename() {
        let target = PathBuf::from("private-client-name.odt");

        let temp_path = atomic_temp_path(&target);
        let temp_name = temp_path
            .file_name()
            .and_then(|value| value.to_str())
            .expect("temp path should have a valid filename");

        assert!(temp_name.starts_with(".900word-write-"));
        assert!(temp_name.ends_with(".tmp"));
        assert!(!temp_name.contains("private-client-name"));
    }

    #[test]
    fn atomic_write_rejects_oversized_output_before_creating_target() {
        let dir = tempfile::tempdir().expect("temp dir should be created");
        let target = dir.path().join("document.odt");
        let bytes = vec![0_u8; MAX_DOCUMENT_BYTES as usize + 1];

        let err = write_bytes_atomically(&target, &bytes, false)
            .expect_err("oversized output should fail");

        assert_eq!(err, "document exceeds supported bootstrap size limit");
        assert!(!target.exists());
    }

    #[cfg(unix)]
    #[test]
    fn recovery_write_uses_owner_only_permissions() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().expect("temp dir should be created");
        let document = Document::new_untitled();

        let summary = write_recovery_document_in_dir(&document, dir.path())
            .expect("recovery snapshot should write");
        let path = recovery_path_for_token_in_dir(&summary.token, dir.path())
            .expect("recovery token should produce path");

        let dir_mode = std::fs::metadata(dir.path())
            .expect("dir metadata should exist")
            .permissions()
            .mode()
            & 0o777;
        let file_mode = std::fs::metadata(path)
            .expect("file metadata should exist")
            .permissions()
            .mode()
            & 0o777;

        assert_eq!(dir_mode, 0o700);
        assert_eq!(file_mode, 0o600);
    }

    #[cfg(unix)]
    #[test]
    fn private_atomic_write_uses_owner_only_permissions() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().expect("temp dir should be created");
        let target = dir.path().join("recovery.odt");

        write_bytes_atomically(&target, b"private recovery bytes", true)
            .expect("private write should succeed");

        let dir_mode = std::fs::metadata(dir.path())
            .expect("dir metadata should exist")
            .permissions()
            .mode()
            & 0o777;
        let file_mode = std::fs::metadata(&target)
            .expect("file metadata should exist")
            .permissions()
            .mode()
            & 0o777;

        assert_eq!(dir_mode, 0o700);
        assert_eq!(file_mode, 0o600);
    }

    #[cfg(unix)]
    #[test]
    fn normal_atomic_write_preserves_existing_private_permissions() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().expect("temp dir should be created");
        let target = dir.path().join("document.odt");
        std::fs::write(&target, b"old document").expect("seed file should write");
        std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o600))
            .expect("seed permissions should apply");

        write_bytes_atomically(&target, b"new document", false).expect("normal write should pass");

        let mode = std::fs::metadata(&target)
            .expect("file metadata should exist")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600);
    }

    #[cfg(unix)]
    #[test]
    fn normal_atomic_write_rejects_read_only_target() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().expect("temp dir should be created");
        let target = dir.path().join("document.odt");
        std::fs::write(&target, b"old document").expect("seed file should write");
        std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o400))
            .expect("seed permissions should apply");

        let err = write_bytes_atomically(&target, b"new document", false)
            .expect_err("read-only target should fail");

        assert_eq!(err, "target document is read-only");
        assert_eq!(
            std::fs::read(&target).expect("target should remain readable"),
            b"old document"
        );
        let mode = std::fs::metadata(&target)
            .expect("file metadata should exist")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o400);
    }

    #[cfg(windows)]
    mod windows_save {
        use super::*;
        use std::os::windows::fs::OpenOptionsExt;

        const EDITED_TEXT: &str = "Updated generated draft 雪";

        fn edited_draft(root: &Path) -> (PathBuf, DocumentSession, Vec<u8>) {
            let folder = root.join("Generated drafts Café");
            fs::create_dir(&folder).expect("temporary Unicode folder should be writable");
            let path = folder.join("Sample résumé 雪.odt");
            let path = validate_path(path.to_str().expect("UTF-8 test path"), "odt")
                .expect("generated Windows ODT path should validate");
            let mut original = Document::new_untitled();
            original.sections[0].blocks[0] = paragraph_block("Original generated draft");
            write_document_to_path(&original, &path).expect("original ODT should save");
            let original_bytes = fs::read(&path).expect("original bytes should be readable");

            let mut session = DocumentSession::default();
            session
                .open_odt(path.clone())
                .expect("original ODT should open");
            session
                .apply_commands(vec![DocumentCommand::ReplaceBlock {
                    section_index: 0,
                    block_index: 0,
                    block: paragraph_block(EDITED_TEXT),
                }])
                .expect("open ODT should accept an edit");
            assert!(session.dirty);
            (path, session, original_bytes)
        }

        fn assert_failed_save_preserved_draft(
            session: &DocumentSession,
            path: &Path,
            original_bytes: &[u8],
        ) {
            assert!(session.dirty);
            assert_eq!(session.current_path.as_deref(), Some(path));
            assert_eq!(
                session.document.sections[0].blocks,
                vec![paragraph_block(EDITED_TEXT)]
            );
            assert_eq!(
                fs::read(path).expect("original should remain readable"),
                original_bytes
            );
            assert_eq!(
                regular_files_in(path.parent().unwrap()),
                vec![path.to_owned()]
            );
        }

        #[test]
        fn windows_save_replaces_existing_document() {
            let root = tempfile::tempdir().expect("temporary root should be created");
            let (path, mut session, original_bytes) = edited_draft(root.path());
            let state = session
                .save_odt(path.clone(), &root.path().join("recovery"))
                .expect("Save should replace the existing ODT");

            assert!(state.has_current_path);
            assert!(!state.dirty);
            assert_eq!(session.current_path.as_deref(), Some(path.as_path()));
            assert_ne!(
                fs::read(&path).expect("replaced bytes should be readable"),
                original_bytes
            );
            let reopened = DocumentSession::default()
                .open_odt(path)
                .expect("replaced ODT should reopen");
            assert_eq!(
                reopened.sections[0].blocks,
                vec![paragraph_block(EDITED_TEXT)]
            );
        }

        #[test]
        fn windows_save_rejects_read_only_target() {
            let root = tempfile::tempdir().expect("temporary root should be created");
            let (path, mut session, original_bytes) = edited_draft(root.path());
            let original_permissions = fs::metadata(&path).unwrap().permissions();
            let mut readonly_permissions = original_permissions.clone();
            readonly_permissions.set_readonly(true);
            fs::set_permissions(&path, readonly_permissions)
                .expect("set Windows read-only attribute");

            let result = session.save_odt(path.clone(), &root.path().join("recovery"));
            let still_readonly = fs::metadata(&path).unwrap().permissions().readonly();
            fs::set_permissions(&path, original_permissions)
                .expect("restore test file attributes for cleanup");
            assert_eq!(
                result.expect_err("read-only target should reject Save"),
                "target document is read-only"
            );
            assert!(still_readonly);
            assert_failed_save_preserved_draft(&session, &path, &original_bytes);
        }

        #[test]
        fn windows_save_rejects_target_open_without_delete_sharing() {
            const FILE_SHARE_READ: u32 = 0x0000_0001;
            const FILE_SHARE_WRITE: u32 = 0x0000_0002;

            let root = tempfile::tempdir().expect("temporary root should be created");
            let (path, mut session, original_bytes) = edited_draft(root.path());
            let locked = OpenOptions::new()
                .read(true)
                .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
                .open(&path)
                .expect("open the target without FILE_SHARE_DELETE");

            session
                .save_odt(path.clone(), &root.path().join("recovery"))
                .expect_err("target without delete sharing should reject Save");
            assert_failed_save_preserved_draft(&session, &path, &original_bytes);
            drop(locked);
        }
    }

    #[test]
    fn settings_never_enable_telemetry() {
        let settings = sanitize_settings(Settings {
            telemetry_enabled: true,
            language_tag: "en".to_string(),
            ui_locale: "unknown".to_string(),
            high_contrast: true,
            large_toolbar: true,
            reduced_motion: true,
            low_resource: true,
            smart_typing: SmartTypingSettings {
                capitalize_sentences: true,
                smart_quotes: true,
                smart_dashes: true,
                typo_replacements: true,
                list_triggers: true,
            },
        });

        assert!(!settings.telemetry_enabled);
        assert_eq!(settings.language_tag, "en");
        assert_eq!(settings.ui_locale, "en-US");
        assert!(settings.high_contrast);
        assert!(settings.large_toolbar);
        assert!(settings.reduced_motion);
        assert!(settings.low_resource);
        assert!(settings.smart_typing.capitalize_sentences);
        assert!(settings.smart_typing.smart_quotes);
        assert!(settings.smart_typing.smart_dashes);
        assert!(settings.smart_typing.typo_replacements);
        assert!(settings.smart_typing.list_triggers);
    }

    #[test]
    fn persisted_settings_keep_telemetry_disabled_after_save_and_load() {
        let dir = tempfile::tempdir().expect("temp dir should exist");
        let path = dir.path().join("settings.json");

        let saved = save_settings_to_path(
            &path,
            Settings {
                telemetry_enabled: true,
                language_tag: "en_US".to_string(),
                ui_locale: "es-ES".to_string(),
                high_contrast: true,
                large_toolbar: false,
                reduced_motion: true,
                low_resource: false,
                smart_typing: SmartTypingSettings::default(),
            },
        )
        .expect("settings should save");
        let loaded = load_settings_from_path(&path);

        assert!(!saved.telemetry_enabled);
        assert!(!loaded.telemetry_enabled);
        assert_eq!(loaded.language_tag, "en-US");
        assert_eq!(loaded.ui_locale, "es-ES");
        assert!(loaded.high_contrast);
        assert!(loaded.reduced_motion);
        let raw = std::fs::read_to_string(&path).expect("settings should be readable");
        assert!(raw.contains("\"telemetry_enabled\": false"));
    }

    #[test]
    fn settings_round_trip_through_temp_settings_path() {
        let dir = tempfile::tempdir().expect("temp dir should exist");
        let path = dir.path().join("settings.json");

        save_settings_to_path(
            &path,
            Settings {
                telemetry_enabled: false,
                language_tag: "de-DE".to_string(),
                ui_locale: "ar".to_string(),
                high_contrast: true,
                large_toolbar: true,
                reduced_motion: true,
                low_resource: true,
                smart_typing: SmartTypingSettings {
                    capitalize_sentences: true,
                    smart_quotes: true,
                    smart_dashes: false,
                    typo_replacements: true,
                    list_triggers: false,
                },
            },
        )
        .expect("settings should save");

        let loaded = load_settings_from_path(&path);
        assert_eq!(loaded.language_tag, "de-DE");
        assert_eq!(loaded.ui_locale, "ar");
        assert!(loaded.high_contrast);
        assert!(loaded.large_toolbar);
        assert!(loaded.reduced_motion);
        assert!(loaded.low_resource);
        assert!(loaded.smart_typing.capitalize_sentences);
        assert!(loaded.smart_typing.smart_quotes);
        assert!(!loaded.smart_typing.smart_dashes);
        assert!(loaded.smart_typing.typo_replacements);
        assert!(!loaded.smart_typing.list_triggers);
    }

    #[test]
    fn reset_settings_rewrites_sanitized_defaults() {
        let dir = tempfile::tempdir().expect("temp dir should exist");
        let path = dir.path().join("settings.json");
        save_settings_to_path(
            &path,
            Settings {
                telemetry_enabled: true,
                language_tag: "de-DE".to_string(),
                ui_locale: "es-ES".to_string(),
                high_contrast: true,
                large_toolbar: true,
                reduced_motion: true,
                low_resource: true,
                smart_typing: SmartTypingSettings {
                    capitalize_sentences: true,
                    smart_quotes: true,
                    smart_dashes: true,
                    typo_replacements: true,
                    list_triggers: true,
                },
            },
        )
        .expect("settings should save");

        let reset = reset_settings_at_path(&path).expect("settings should reset");
        let loaded = load_settings_from_path(&path);
        let raw = std::fs::read_to_string(&path).expect("settings should be readable");

        assert!(!reset.telemetry_enabled);
        assert_eq!(reset.language_tag, FALLBACK_LANGUAGE_TAG);
        assert_eq!(reset.ui_locale, "en-US");
        assert!(!reset.high_contrast);
        assert!(!reset.large_toolbar);
        assert!(!reset.reduced_motion);
        assert!(!reset.low_resource);
        assert!(!reset.smart_typing.capitalize_sentences);
        assert!(!reset.smart_typing.smart_quotes);
        assert!(!reset.smart_typing.smart_dashes);
        assert!(!reset.smart_typing.typo_replacements);
        assert!(!reset.smart_typing.list_triggers);
        assert!(!loaded.telemetry_enabled);
        assert_eq!(loaded.language_tag, FALLBACK_LANGUAGE_TAG);
        assert_eq!(loaded.ui_locale, "en-US");
        assert!(raw.contains("\"telemetry_enabled\": false"));
        assert!(!raw.contains("de-DE"));
        assert!(!raw.contains("es-ES"));
    }

    #[test]
    fn reset_settings_handles_missing_file() {
        let dir = tempfile::tempdir().expect("temp dir should exist");
        let path = dir.path().join("settings.json");

        let reset = reset_settings_at_path(&path).expect("missing settings should reset");

        assert!(path.exists());
        assert!(!reset.telemetry_enabled);
        assert_eq!(reset.language_tag, FALLBACK_LANGUAGE_TAG);
        assert_eq!(reset.ui_locale, "en-US");
        assert!(!reset.high_contrast);
    }

    #[test]
    fn reset_settings_failure_does_not_leak_path_details() {
        let dir = tempfile::tempdir().expect("temp dir should exist");
        let path = dir.path().join("private-client-settings.json");
        std::fs::create_dir(&path).expect("settings directory should be created");

        let err = reset_settings_at_path(&path).expect_err("directory target should fail");

        assert_eq!(err, "settings could not be saved");
        assert!(!err.contains(dir.path().to_string_lossy().as_ref()));
        assert!(!err.contains("private-client-settings"));
        assert!(!err.contains("settings.json"));
    }

    #[test]
    fn reset_settings_unsafe_parent_does_not_leak_path_details() {
        let dir = tempfile::tempdir().expect("temp dir should exist");
        let parent = dir.path().join("private-client-home");
        std::fs::write(&parent, b"not a directory").expect("parent file should write");
        let path = parent.join("settings.json");

        let err = reset_settings_at_path(&path).expect_err("unsafe parent should fail");

        assert_eq!(err, "settings storage is unavailable");
        assert!(!err.contains(dir.path().to_string_lossy().as_ref()));
        assert!(!err.contains("private-client-home"));
        assert!(!err.contains("settings.json"));
    }

    #[cfg(unix)]
    #[test]
    fn reset_settings_rewrite_uses_owner_only_permissions() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().expect("temp dir should exist");
        let path = dir.path().join("settings.json");
        std::fs::write(&path, b"{\"telemetry_enabled\":true}").expect("settings seed should write");
        std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o755))
            .expect("dir permissions should apply");
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644))
            .expect("file permissions should apply");

        reset_settings_at_path(&path).expect("settings should reset");

        let dir_mode = std::fs::metadata(dir.path())
            .expect("dir metadata should exist")
            .permissions()
            .mode()
            & 0o777;
        let file_mode = std::fs::metadata(&path)
            .expect("settings metadata should exist")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(dir_mode, 0o700);
        assert_eq!(file_mode, 0o600);
    }

    #[test]
    fn malformed_settings_fall_back_to_defaults_without_path_details() {
        let dir = tempfile::tempdir().expect("temp dir should exist");
        let path = dir.path().join("private-client-settings.json");
        std::fs::write(&path, "{ not valid settings json")
            .expect("malformed settings should write");

        let loaded = load_settings_from_path(&path);
        let err = try_load_settings_from_path(&path).expect_err("malformed settings should error");

        assert!(!loaded.telemetry_enabled);
        assert_eq!(loaded.language_tag, FALLBACK_LANGUAGE_TAG);
        assert_eq!(loaded.ui_locale, "en-US");
        assert_eq!(err, "settings could not be read");
        assert!(!err.contains(dir.path().to_string_lossy().as_ref()));
        assert!(!err.contains("private-client-settings"));
    }

    #[test]
    fn oversized_settings_file_falls_back_to_defaults() {
        let dir = tempfile::tempdir().expect("temp dir should exist");
        let path = dir.path().join("settings.json");
        std::fs::write(&path, vec![b' '; MAX_SETTINGS_BYTES as usize + 1])
            .expect("oversized settings should write");

        let loaded = load_settings_from_path(&path);
        let direct =
            try_load_settings_from_path(&path).expect("oversized settings should load default");

        assert!(!loaded.telemetry_enabled);
        assert_eq!(loaded.language_tag, FALLBACK_LANGUAGE_TAG);
        assert_eq!(loaded.ui_locale, "en-US");
        assert!(!direct.telemetry_enabled);
        assert_eq!(direct.language_tag, FALLBACK_LANGUAGE_TAG);
        assert_eq!(direct.ui_locale, "en-US");
    }

    #[cfg(unix)]
    #[test]
    fn symlinked_settings_file_falls_back_to_defaults() {
        use std::os::unix::fs::symlink;

        let dir = tempfile::tempdir().expect("temp dir should exist");
        let target = dir.path().join("real-settings.json");
        let symlink_path = dir.path().join("settings.json");
        save_settings_to_path(
            &target,
            Settings {
                telemetry_enabled: true,
                language_tag: "de-DE".to_string(),
                ui_locale: "es-ES".to_string(),
                high_contrast: true,
                large_toolbar: true,
                reduced_motion: true,
                low_resource: true,
                smart_typing: SmartTypingSettings {
                    capitalize_sentences: true,
                    smart_quotes: true,
                    smart_dashes: true,
                    typo_replacements: true,
                    list_triggers: true,
                },
            },
        )
        .expect("target settings should save");
        symlink(&target, &symlink_path).expect("settings symlink should write");

        let loaded = load_settings_from_path(&symlink_path);
        let direct = try_load_settings_from_path(&symlink_path)
            .expect("symlinked settings should load default");

        assert_eq!(loaded.language_tag, FALLBACK_LANGUAGE_TAG);
        assert_eq!(loaded.ui_locale, "en-US");
        assert!(!loaded.high_contrast);
        assert_eq!(direct.language_tag, FALLBACK_LANGUAGE_TAG);
        assert_eq!(direct.ui_locale, "en-US");
        assert!(!direct.high_contrast);
    }

    #[test]
    fn path_like_language_settings_fall_back_before_save() {
        let settings = sanitize_settings(Settings {
            telemetry_enabled: false,
            language_tag: "folder/private-draft.odt".to_string(),
            ui_locale: "settings/private".to_string(),
            high_contrast: false,
            large_toolbar: false,
            reduced_motion: false,
            low_resource: false,
            smart_typing: SmartTypingSettings::default(),
        });

        assert_eq!(settings.language_tag, FALLBACK_LANGUAGE_TAG);
        assert_eq!(settings.ui_locale, "en-US");
    }

    #[cfg(unix)]
    #[test]
    fn settings_save_uses_owner_only_permissions() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().expect("temp dir should exist");
        let path = dir.path().join("settings.json");

        save_settings_to_path(&path, Settings::default()).expect("settings should save");

        let dir_mode = std::fs::metadata(dir.path())
            .expect("dir metadata should exist")
            .permissions()
            .mode()
            & 0o777;
        let file_mode = std::fs::metadata(&path)
            .expect("settings metadata should exist")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(dir_mode, 0o700);
        assert_eq!(file_mode, 0o600);
    }

    #[test]
    fn missing_dictionary_falls_back_without_path_details() {
        let dir = tempfile::tempdir().expect("temp dir should exist");

        let result = check_spelling_with_root("hello qwerty", "zz-ZZ", dir.path())
            .expect("fallback check should succeed");

        assert_eq!(result.language_tag, "en-US");
        assert_eq!(result.issues.len(), 1);
        assert_eq!(result.issues[0].word, "qwerty");
        assert_eq!(result.warnings.len(), 1);
        assert!(!result.warnings[0].contains(dir.path().to_string_lossy().as_ref()));
    }

    #[test]
    fn user_dictionary_check_uses_sanitized_root_boundary() {
        let dir = tempfile::tempdir().expect("temp dir should exist");
        std::fs::write(dir.path().join("de-DE.aff"), "SET UTF-8\n").expect("aff should write");
        std::fs::write(dir.path().join("de-DE.dic"), "2\nhallo\ndokument\n")
            .expect("dic should write");

        let result = check_spelling_with_root("hallo dokument", "de-DE", dir.path())
            .expect("user dictionary check should succeed");

        assert_eq!(result.language_tag, "de-DE");
        assert!(result.issues.is_empty());
    }

    #[test]
    fn personal_dictionary_words_are_used_by_spell_check() {
        let dir = tempfile::tempdir().expect("temp dir should exist");
        word_spell::add_personal_word(dir.path(), "en-US", "qwerty")
            .expect("personal word should write");

        let result = check_spelling_with_root("hello qwerty", "en-US", dir.path())
            .expect("personal dictionary check should succeed");

        assert!(result.issues.is_empty());
    }

    #[test]
    fn personal_dictionary_words_list_plain_normalized_words() {
        let dir = tempfile::tempdir().expect("temp dir should exist");
        word_spell::add_personal_word(dir.path(), "en-US", "Qwerty")
            .expect("personal word should write");
        word_spell::add_personal_word(dir.path(), "en-US", "Alpha")
            .expect("personal word should write");

        let words = list_personal_dictionary_words_with_root("en-US", dir.path())
            .expect("personal words should list");

        assert_eq!(words, vec!["alpha".to_string(), "qwerty".to_string()]);
        assert!(words
            .iter()
            .all(|word| !word.contains('/') && !word.contains('\\')));
    }

    #[test]
    fn personal_dictionary_words_missing_file_is_empty() {
        let dir = tempfile::tempdir().expect("temp dir should exist");

        let words = list_personal_dictionary_words_with_root("en-US", dir.path())
            .expect("missing personal words should be empty");

        assert!(words.is_empty());
    }

    #[test]
    fn removing_personal_dictionary_word_updates_spell_check_boundary() {
        let dir = tempfile::tempdir().expect("temp dir should exist");
        word_spell::add_personal_word(dir.path(), "en-US", "qwerty")
            .expect("personal word should write");

        let remaining = remove_personal_dictionary_word_with_root("qwerty", "en-US", dir.path())
            .expect("personal word should remove");
        let result = check_spelling_with_root("hello qwerty", "en-US", dir.path())
            .expect("spell check should still run");

        assert!(remaining.is_empty());
        assert_eq!(result.issues.len(), 1);
        assert_eq!(result.issues[0].word, "qwerty");
    }

    #[test]
    fn removing_invalid_personal_dictionary_word_returns_generic_error() {
        let dir = tempfile::tempdir().expect("temp dir should exist");
        let invalid_word = "!";

        let err = remove_personal_dictionary_word_with_root(invalid_word, "en-US", dir.path())
            .expect_err("invalid personal word should fail");

        assert_eq!(err, "personal dictionary word is invalid");
        assert!(!err.contains(invalid_word));
        assert!(!err.contains(dir.path().to_string_lossy().as_ref()));
    }

    #[test]
    fn invalid_personal_dictionary_language_returns_generic_error() {
        let dir = tempfile::tempdir().expect("temp dir should exist");
        let invalid_language = "!";

        let err = list_personal_dictionary_words_with_root(invalid_language, dir.path())
            .expect_err("bad tag should fail");

        assert_eq!(err, "personal dictionary is unavailable");
        assert!(!err.contains(invalid_language));
        assert!(!err.contains(dir.path().to_string_lossy().as_ref()));
    }

    #[test]
    fn install_user_dictionary_helper_returns_installed_dictionary() {
        let user_dir = tempfile::tempdir().expect("user dir should exist");
        let source_dir = tempfile::tempdir().expect("source dir should exist");
        write_test_dictionary(source_dir.path(), "sv-SE", &["hej", "dokument"]);

        let installed = install_user_dictionary_with_root(
            "sv-SE",
            source_dir
                .path()
                .join("sv-SE.aff")
                .to_string_lossy()
                .as_ref(),
            source_dir
                .path()
                .join("sv-SE.dic")
                .to_string_lossy()
                .as_ref(),
            user_dir.path(),
        )
        .expect("dictionary should install");

        assert_eq!(installed.language_tag, "sv-SE");
        assert!(installed.user);
        let dictionaries = word_spell::list_dictionaries_with_user_root(user_dir.path());
        assert!(dictionaries
            .iter()
            .any(|dictionary| dictionary.language_tag == "sv-SE" && dictionary.user));
    }

    #[test]
    fn install_user_dictionary_helper_sanitizes_invalid_language_error() {
        let user_dir = tempfile::tempdir().expect("user dir should exist");
        let source_dir = tempfile::tempdir().expect("source dir should exist");
        write_test_dictionary(source_dir.path(), "sv-SE", &["hej"]);
        let invalid_language = "privateclient";

        let err = install_user_dictionary_with_root(
            invalid_language,
            source_dir
                .path()
                .join("sv-SE.aff")
                .to_string_lossy()
                .as_ref(),
            source_dir
                .path()
                .join("sv-SE.dic")
                .to_string_lossy()
                .as_ref(),
            user_dir.path(),
        )
        .expect_err("invalid language should fail");

        assert_eq!(err, "invalid language");
        assert!(!err.contains(invalid_language));
        assert!(!err.contains(user_dir.path().to_string_lossy().as_ref()));
        assert!(!err.contains(source_dir.path().to_string_lossy().as_ref()));
    }

    #[test]
    fn install_user_dictionary_helper_sanitizes_source_path_errors() {
        let user_dir = tempfile::tempdir().expect("user dir should exist");
        let private_path = "private-client-name.txt";

        let err = install_user_dictionary_with_root(
            "sv-SE",
            private_path,
            "dictionary.dic",
            user_dir.path(),
        )
        .expect_err("wrong extension should fail");

        assert_eq!(err, "unsupported file");
        assert!(!err.contains(private_path));
        assert!(!err.contains(user_dir.path().to_string_lossy().as_ref()));
    }

    #[test]
    fn remove_user_dictionary_helper_removes_local_pair() {
        let user_dir = tempfile::tempdir().expect("user dir should exist");
        write_test_dictionary(user_dir.path(), "sv-SE", &["hej", "dokument"]);

        remove_user_dictionary_with_root("sv-SE", user_dir.path())
            .expect("dictionary should remove");

        assert!(!user_dir.path().join("sv-SE.aff").exists());
        assert!(!user_dir.path().join("sv-SE.dic").exists());
        assert!(
            word_spell::list_dictionaries_with_user_root(user_dir.path())
                .iter()
                .all(|dictionary| dictionary.language_tag != "sv-SE")
        );
    }

    #[test]
    fn remove_user_dictionary_helper_sanitizes_invalid_language_error() {
        let user_dir = tempfile::tempdir().expect("user dir should exist");
        let invalid_language = "privateclient";

        let err = remove_user_dictionary_with_root(invalid_language, user_dir.path())
            .expect_err("invalid language should fail");

        assert_eq!(err, "invalid language");
        assert!(!err.contains(invalid_language));
        assert!(!err.contains(user_dir.path().to_string_lossy().as_ref()));
    }

    #[test]
    fn remove_user_dictionary_helper_keeps_bundled_fallback_available() {
        let user_dir = tempfile::tempdir().expect("user dir should exist");
        write_test_dictionary(user_dir.path(), "en-US", &["localonly"]);

        remove_user_dictionary_with_root("en-US", user_dir.path())
            .expect("user override should remove");

        let result = check_spelling_with_root("localonly", "en-US", user_dir.path())
            .expect("bundled fallback should check");
        assert_eq!(result.language_tag, "en-US");
        assert_eq!(result.issues.len(), 1);
    }

    #[cfg(unix)]
    #[test]
    fn removing_personal_dictionary_word_preserves_owner_only_file() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().expect("temp dir should exist");
        word_spell::add_personal_word(dir.path(), "en-US", "qwerty")
            .expect("personal word should write");
        word_spell::add_personal_word(dir.path(), "en-US", "zebra")
            .expect("personal word should write");
        let path = only_regular_file_in(dir.path());
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644))
            .expect("test permissions should apply");

        remove_personal_dictionary_word_with_root("qwerty", "en-US", dir.path())
            .expect("personal word should remove");

        let mode = std::fs::metadata(&path)
            .expect("personal dictionary metadata should exist")
            .permissions()
            .mode()
            & 0o777;

        assert_eq!(mode, 0o600);
    }

    #[cfg(unix)]
    #[test]
    fn user_dictionary_dir_is_owner_only_when_created() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().expect("temp dir should exist");
        let dictionary_dir = dir.path().join("dictionaries");

        ensure_user_dictionary_dir(&dictionary_dir).expect("dictionary dir should be created");

        let mode = std::fs::metadata(&dictionary_dir)
            .expect("dictionary dir metadata should exist")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o700);
    }

    #[cfg(unix)]
    #[test]
    fn user_dictionary_dir_rejects_symlink_root() {
        use std::os::unix::fs::symlink;

        let dir = tempfile::tempdir().expect("temp dir should exist");
        let external = tempfile::tempdir().expect("external temp dir should exist");
        let dictionary_dir = dir.path().join("dictionaries");
        symlink(external.path(), &dictionary_dir).expect("symlink should write");

        let err = ensure_user_dictionary_dir(&dictionary_dir)
            .expect_err("dictionary dir symlink should fail");

        assert_eq!(err, "dictionary directory is unavailable");
    }

    #[test]
    fn frontend_startup_sources_do_not_use_network_primitives() {
        let manifest_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let startup_files = [
            "../src/App.svelte",
            "../src/main.ts",
            "../src/lib/editor.ts",
            "../src/lib/documentProjection.ts",
        ];
        let blocked_tokens = [
            "fetch(",
            "XMLHttpRequest",
            "WebSocket",
            "EventSource",
            "sendBeacon",
        ];

        for file in startup_files {
            let source = std::fs::read_to_string(manifest_dir.join(file))
                .unwrap_or_else(|error| panic!("failed to read {file}: {error}"));
            for token in blocked_tokens {
                assert!(
                    !source.contains(token),
                    "{file} must not use startup network primitive {token}"
                );
            }
        }
    }

    #[test]
    fn track_changes_privacy_and_format_docs_state_boundaries() {
        let manifest_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let privacy = std::fs::read_to_string(manifest_dir.join("../../../docs/PRIVACY.md"))
            .expect("privacy doc must be readable");
        let privacy_model =
            std::fs::read_to_string(manifest_dir.join("../../../docs/PRIVACY_MODEL.md"))
                .expect("privacy model doc must be readable");
        let file_formats =
            std::fs::read_to_string(manifest_dir.join("../../../docs/FILE_FORMATS.md"))
                .expect("file formats doc must be readable");

        assert!(privacy.contains("Tracked changes can reveal edit history and deleted text"));
        assert!(
            privacy.contains("local table-of-contents generation from supported document headings")
        );
        assert!(privacy_model.contains("The default author string is `Local User`"));
        assert!(privacy_model.contains("no operating-system username"));
        assert!(
            privacy_model.contains("generated bookmark IDs are compact document-local identifiers")
        );
        assert!(file_formats.contains("900Word-authored text-only tracked changes"));
        assert!(file_formats.contains("generated table-of-contents blocks"));
        assert!(file_formats.contains("`word900` metadata"));
        assert!(file_formats.contains("simple DOCX insertion/deletion conversion"));
        assert!(file_formats.contains("full Word review fidelity"));
    }

    #[test]
    fn default_capability_keeps_shell_access_out_of_core() {
        let manifest_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let capability = std::fs::read_to_string(manifest_dir.join("capabilities/default.json"))
            .expect("default capability must be readable");

        assert!(capability.contains("\"core:default\""));
        assert!(!capability.contains("shell"));
        assert!(!capability.contains("http:"));
        assert!(!capability.contains("https:"));
    }

    fn tiny_png() -> Vec<u8> {
        vec![
            0x89, b'P', b'N', b'G', b'\r', b'\n', 0x1a, b'\n', 0x00, 0x00, 0x00, 0x0d, b'I', b'H',
            b'D', b'R', 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00,
            0x00, 0x1f, 0x15, 0xc4, 0x89,
        ]
    }

    fn tiny_jpeg() -> Vec<u8> {
        vec![
            0xff, 0xd8, 0xff, 0xdb, 0x00, 0x04, 0x00, 0x00, 0xff, 0xc0, 0x00, 0x0b, 0x08, 0x00,
            0x01, 0x00, 0x01, 0x01, 0x01, 0x11, 0x00, 0xff, 0xda, 0x00, 0x08, 0x01, 0x01, 0x00,
            0x00, 0x3f, 0x00, 0x11, 0x22, 0xff, 0x00, 0x33, 0xff, 0xd9,
        ]
    }

    fn jpeg_with_metadata_segment(jpeg: &[u8], marker: u8, payload: &[u8]) -> Vec<u8> {
        assert!(jpeg.starts_with(b"\xff\xd8"));
        assert!((0xe0..=0xef).contains(&marker) || marker == 0xfe);
        let segment_length = payload.len() + 2;
        assert!(segment_length <= u16::MAX as usize);

        let mut output = Vec::with_capacity(jpeg.len() + payload.len() + 4);
        output.extend_from_slice(&jpeg[..2]);
        output.extend_from_slice(&[0xff, marker]);
        output.extend_from_slice(&(segment_length as u16).to_be_bytes());
        output.extend_from_slice(payload);
        output.extend_from_slice(&jpeg[2..]);
        output
    }

    fn png_with_dimensions(width: u32, height: u32) -> Vec<u8> {
        let mut bytes = tiny_png();
        bytes[16..20].copy_from_slice(&width.to_be_bytes());
        bytes[20..24].copy_from_slice(&height.to_be_bytes());
        bytes
    }

    fn jpeg_with_dimensions(width: u16, height: u16) -> Vec<u8> {
        vec![
            0xff,
            0xd8,
            0xff,
            0xc0,
            0x00,
            0x0b,
            0x08,
            (height >> 8) as u8,
            (height & 0xff) as u8,
            (width >> 8) as u8,
            (width & 0xff) as u8,
            0x01,
            0x01,
            0x11,
            0x00,
            0xff,
            0xd9,
        ]
    }

    fn webp_with_chunk(chunk_type: &[u8; 4], payload: &[u8]) -> Vec<u8> {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(b"RIFF");
        let riff_length = (4 + 8 + payload.len() + payload.len() % 2) as u32;
        bytes.extend_from_slice(&riff_length.to_le_bytes());
        bytes.extend_from_slice(b"WEBP");
        bytes.extend_from_slice(chunk_type);
        bytes.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        bytes.extend_from_slice(payload);
        if payload.len() % 2 == 1 {
            bytes.push(0);
        }
        bytes
    }

    fn vp8x_payload(width: u32, height: u32) -> Vec<u8> {
        let width_minus_one = width - 1;
        let height_minus_one = height - 1;
        vec![
            0,
            0,
            0,
            0,
            (width_minus_one & 0xff) as u8,
            ((width_minus_one >> 8) & 0xff) as u8,
            ((width_minus_one >> 16) & 0xff) as u8,
            (height_minus_one & 0xff) as u8,
            ((height_minus_one >> 8) & 0xff) as u8,
            ((height_minus_one >> 16) & 0xff) as u8,
        ]
    }
}
