//! Desktop UI built on `iced` + `cosmic-text`: distraction-free editor,
//! Scrivener-style binder, scene metadata inspector, manuscript search, and
//! multi-scene scrivenings view.
//!
//! M4 provides binder tree management, scene metadata (title, synopsis, status,
//! label), highlighted manuscript search, and continuous multi-scene editing
//! with protected scene-break separators. M5 adds the in-app theme editor with
//! live preview, system/custom font pickers and font importing, and the
//! general settings dialog. M6 adds the recent files library, focus mode with
//! non-active line dimming, and application icons. M7 adds unsaved in-memory
//! startup with guarded Save As, replace, zoom, Tab indentation and simplified
//! theme, font and general settings.

mod editor;
mod fonts;
mod highlight;
mod library;
mod library_view;
mod panels;
mod settings;
mod settings_view;
mod style;

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use iced::futures::Stream;
use iced::keyboard::{key, Key};
use iced::widget::text::{LineHeight, Wrapping};
use iced::widget::{column, container, operation, row, text, text_editor, Space, Stack};
use iced::{window, Center, Element, Event, Fill, Settings, Subscription, Task};
use tuxcriba_core::{
    byte_offset_to_position, count_words, find_matches, normalize_newlines,
    position_to_byte_offset, reconcile_edit, search_project, AppConfig, BinderNode, Paths, Project,
    QuoteStyle, SceneSpan, Scrivening, ScriveningScope, SearchHit, TextPosition,
};
use tuxcriba_storage::{
    load_project, recover_project, AutosaveHandle, ProjectStore, RecentFiles, RecoveryOutcome,
    SaveState,
};
use tuxcriba_theme::theme::sanitize_name;
use tuxcriba_theme::{Theme, ThemeRegistry};

use editor::EditorState;
use highlight::{format_match, SearchHighlightSettings, SearchHighlighter};
use library::LibraryUiState;
use panels::{
    collect_folder_scopes, display_title, NODE_TITLE_INPUT_ID, PROSE_EDITOR_ID, SEARCH_INPUT_ID,
};
use style::{editor_style, font_from_family, iced_theme, surface_container, text_color};

const STATUS_TICK: Duration = Duration::from_millis(400);
const SEPARATOR_NOTICE: &str = "Scene separators are protected - click inside a scene to edit it";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditorMode {
    Scene,
    Scrivenings,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Message {
    Edit(text_editor::Action),
    Typed(char),
    SmartEnter,
    SmartBackspace,
    Undo,
    Redo,
    IndentTab,
    OutdentTab,
    ZoomIn,
    ZoomOut,
    ZoomReset,
    Save,
    SaveAs,
    SaveAsPicked(Option<PathBuf>),
    Open,
    OpenPicked(Option<PathBuf>),
    New,
    CloseRequested(iced::window::Id),
    Tick,
    // Binder
    SelectNode(String),
    ToggleNodeCollapsed(String),
    NewScene,
    NewFolder,
    MoveNodeUp,
    MoveNodeDown,
    IndentNode,
    OutdentNode,
    RequestDeleteNode,
    ConfirmDeleteNode,
    CancelDeleteNode,
    // Metadata
    RenameNodeTitle(String),
    NodeStatusChanged(String),
    NodeLabelChanged(String),
    SynopsisEdited(text_editor::Action),
    // Mode & scope
    SetEditorMode(EditorMode),
    SetScriveningScope(ScriveningScope),
    // Search & replace
    OpenSearch,
    OpenReplace,
    CloseSearch,
    ToggleSearch,
    SearchQueryChanged(String),
    ReplaceTextChanged(String),
    ReplaceCurrent,
    ReplaceAll,
    SearchCaseToggled,
    SearchNext,
    SearchPrev,
    SearchResultClicked(usize),
    // Panels
    ToggleBinder,
    ToggleInspector,
    // Settings & theme editor (M5, simplified in M7)
    OpenSettings,
    CloseSettings,
    ToggleSettings,
    SettingsTabSelected(settings::SettingsTab),
    ThemeSubTabSelected(settings::ThemeSubTab),
    ThemeSelected(String),
    ThemeNameInput(String),
    ThemeColorInput(settings::ColorKey, String),
    ThemeColorSubmit(settings::ColorKey),
    ThemeSliderChanged(settings::ThemeSlider, f32),
    FontSizeInputChanged(String),
    FontSizeSubmitted,
    FirstLineIndentInput(String),
    FirstLineIndentPreset(settings::IndentPreset),
    ThemeStatusBarToggled(bool),
    ThemeNew,
    ThemeSave,
    ThemeSavePicked(Option<PathBuf>),
    ThemeRevert,
    FontFilterChanged(String),
    FontFamilyInputChanged(String),
    FontFamilyPicked(String),
    FontImport,
    FontFilePicked(Option<PathBuf>),
    FontReload,
    FontLoaded {
        path: PathBuf,
        label: String,
        result: Result<(), iced::font::Error>,
    },
    TabUnitSelected(bool),
    TabSizeInput(String),
    StripIndentDefaultToggled(bool),
    WritingToggleSet(settings::WritingToggle, bool),
    QuoteStyleSelected(QuoteStyle),
    // Focus mode & recent files library (M6)
    ToggleFocusMode,
    ThemeFocusModeToggled(bool),
    FocusModeDefaultToggled(bool),
    OpenLibrary,
    CloseLibrary,
    ToggleLibrary,
    LibraryFilterChanged(String),
    LibraryOpenIndex(usize),
    LibraryOpenSelected,
    LibrarySelectPrev,
    LibrarySelectNext,
    LibraryRemoveIndex(usize),
    LibraryOpenDialog,
    LibraryNewDialog,
}

#[derive(Debug, Clone)]
enum PendingAction {
    New,
    OpenPath(PathBuf),
    OpenLibraryIndex(usize),
    LibraryOpenDialog,
    CloseWindow(iced::window::Id),
}

pub struct State {
    paths: Paths,
    config: AppConfig,
    theme: Theme,
    editor: EditorState,
    project: Arc<Mutex<Project>>,
    tux_path: Option<PathBuf>,
    title: String,
    active_doc_id: String,
    autosave: Option<AutosaveHandle>,
    save_state: SaveState,
    words: usize,
    chars: usize,
    notice: Option<String>,
    startup_error: Option<String>,
    mode: EditorMode,
    scope: ScriveningScope,
    scrivening: Scrivening,
    selected_node_id: Option<String>,
    synopsis: text_editor::Content,
    show_binder: bool,
    show_inspector: bool,
    search_open: bool,
    replace_open: bool,
    replace_text: String,
    search_query: String,
    case_sensitive: bool,
    search_hits: Vec<SearchHit>,
    search_index: Option<usize>,
    pending_delete_id: Option<String>,
    pending_after_save: Option<PendingAction>,
    settings: settings::SettingsUiState,
    loaded_font_paths: Vec<PathBuf>,
    focus_mode: bool,
    library: LibraryUiState,
}

/// Launch the Tuxcriba GUI with the given application paths and an optional
/// project file to open on startup.
pub fn run(paths: Paths, initial_file: Option<PathBuf>) -> iced::Result {
    let config = AppConfig::load(&paths.config_file()).unwrap_or_default();
    let mut theme = ThemeRegistry::with_user_dir(&paths.themes_dir())
        .map(|registry| registry.get_or_default(&config.theme).clone())
        .unwrap_or_default();
    if let Some(size) = config.editor_font_size {
        theme.typography.font_size = size.clamp(8.0, 48.0);
    }

    let mut settings = Settings {
        default_font: font_from_family(&theme.typography.font_family),
        default_text_size: theme.typography.font_size.into(),
        ..Settings::default()
    };
    for path in fonts::font_file_paths(&paths.fonts_dir()) {
        if let Ok(bytes) = std::fs::read(&path) {
            settings.fonts.push(bytes.into());
        }
    }

    let boot_paths = paths.clone();
    iced::application(
        move || boot_state(boot_paths.clone(), initial_file.clone()),
        update,
        view,
    )
    .settings(settings)
    .theme(|state: &State| iced_theme(&state.theme))
    .title(|state: &State| format!("Tuxcriba — {}", state.title))
    .window(window::Settings {
        icon: window::icon::from_rgba(include_bytes!("../../../assets/icon.rgba").to_vec(), 64, 64)
            .ok(),
        size: (1180.0, 820.0).into(),
        exit_on_close_request: false,
        ..window::Settings::default()
    })
    .subscription(subscription)
    .run()
}

fn subscription(_state: &State) -> Subscription<Message> {
    Subscription::batch([
        Subscription::run(StatusTicker::new),
        iced::window::close_requests().map(Message::CloseRequested),
        iced::event::listen_with(global_key_event),
    ])
}

fn global_key_event(
    event: Event,
    _status: iced::event::Status,
    _window: iced::window::Id,
) -> Option<Message> {
    let Event::Keyboard(iced::keyboard::Event::KeyPressed {
        key,
        physical_key,
        modifiers,
        ..
    }) = event
    else {
        return None;
    };

    if modifiers.command() && !modifiers.alt() && key.to_latin(physical_key) == Some('f') {
        return Some(if modifiers.shift() {
            Message::ToggleFocusMode
        } else {
            Message::OpenSearch
        });
    }
    if modifiers.command()
        && !modifiers.alt()
        && !modifiers.shift()
        && key.to_latin(physical_key) == Some('l')
    {
        return Some(Message::ToggleLibrary);
    }
    if modifiers.command()
        && !modifiers.alt()
        && (key.to_latin(physical_key) == Some(',')
            || physical_key == key::Physical::Code(key::Code::Comma))
    {
        return Some(Message::OpenSettings);
    }
    if modifiers.command()
        && !modifiers.alt()
        && !modifiers.shift()
        && key.to_latin(physical_key) == Some('h')
    {
        return Some(Message::OpenReplace);
    }
    if modifiers.command() && !modifiers.alt() {
        let code = match physical_key {
            key::Physical::Code(code) => Some(code),
            _ => None,
        };
        let latin = key.to_latin(physical_key);
        if latin == Some('=')
            || latin == Some('+')
            || matches!(code, Some(key::Code::Equal) | Some(key::Code::NumpadAdd))
        {
            return Some(Message::ZoomIn);
        }
        if !modifiers.shift() {
            if latin == Some('-')
                || matches!(
                    code,
                    Some(key::Code::Minus) | Some(key::Code::NumpadSubtract)
                )
            {
                return Some(Message::ZoomOut);
            }
            if latin == Some('0')
                || matches!(code, Some(key::Code::Digit0) | Some(key::Code::Numpad0))
            {
                return Some(Message::ZoomReset);
            }
        }
    }
    if !modifiers.command() && !modifiers.alt() {
        if key == Key::Named(key::Named::Escape) {
            return Some(Message::CloseSearch);
        }
        if key == Key::Named(key::Named::F3) {
            return Some(if modifiers.shift() {
                Message::SearchPrev
            } else {
                Message::SearchNext
            });
        }
        if !modifiers.shift() {
            // Broadcast only: prose keeps ArrowUp/Down when the library is
            // closed (update ignores these unless `library.open` is true).
            if key == Key::Named(key::Named::ArrowUp) {
                return Some(Message::LibrarySelectPrev);
            }
            if key == Key::Named(key::Named::ArrowDown) {
                return Some(Message::LibrarySelectNext);
            }
        }
    }
    None
}

/// Timer stream for autosave status that yields `Poll::Pending` between ticks so
/// the executor stays responsive and the subscription cancels immediately.
struct StatusTicker {
    deadline: Option<std::time::Instant>,
}

impl StatusTicker {
    fn new() -> Self {
        Self { deadline: None }
    }
}

impl Stream for StatusTicker {
    type Item = Message;

    fn poll_next(
        self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Option<Self::Item>> {
        let this = self.get_mut();
        let deadline = *this
            .deadline
            .get_or_insert_with(|| std::time::Instant::now() + STATUS_TICK);
        let now = std::time::Instant::now();
        if now >= deadline {
            this.deadline = Some(now + STATUS_TICK);
            return std::task::Poll::Ready(Some(Message::Tick));
        }

        let wait = deadline.saturating_duration_since(now);
        let waker = cx.waker().clone();
        std::thread::spawn(move || {
            std::thread::sleep(wait);
            waker.wake();
        });
        std::task::Poll::Pending
    }
}

fn boot_state(paths: Paths, initial_file: Option<PathBuf>) -> State {
    match init_state(paths.clone(), initial_file) {
        Ok(state) => state,
        Err(error) => {
            tracing::error!(error = %error, "could not initialize workspace");
            State::fallback(paths, error.to_string())
        }
    }
}

fn init_state(
    paths: Paths,
    initial_file: Option<PathBuf>,
) -> Result<State, Box<dyn std::error::Error>> {
    paths.ensure_dirs()?;
    let config = AppConfig::load(&paths.config_file())?;
    let registry = ThemeRegistry::with_user_dir(&paths.themes_dir())?;
    let mut theme = registry.get_or_default(&config.theme).clone();
    if let Some(size) = config.editor_font_size {
        theme.typography.font_size = size.clamp(8.0, 48.0);
    }
    let mut recent = RecentFiles::load(&paths.recent_file())?;
    recent.refresh_missing();

    // Never create an Untitled.tux on startup: open the explicit CLI file or
    // the most recent surviving manuscript when present, otherwise start with
    // an empty unsaved in-memory project.
    let target = initial_file.or_else(|| {
        recent
            .entries
            .iter()
            .find(|e| !e.missing && e.path.is_file())
            .map(|e| e.path.clone())
    });

    let mut state = State::new(paths, config, theme);
    if let Some(target) = target.filter(|t| t.is_file()) {
        let outcome = recover_project(&target, &state.paths, &state.config)?;
        state.notice = recovery_notice(&outcome);
        let (project, report) = load_project(&target)?;
        if report.twin_status != tuxcriba_storage::TwinStatus::Match {
            let note = format!("Plain-text twin was {:?}", report.twin_status);
            state.notice = Some(match state.notice {
                Some(existing) => format!("{existing}; {note}"),
                None => note,
            });
        }
        load_into_state(&mut state, project, target)?;
    }
    Ok(state)
}

fn recovery_notice(outcome: &RecoveryOutcome) -> Option<String> {
    match outcome {
        RecoveryOutcome::Healthy => None,
        RecoveryOutcome::RecoveredFromTux {
            twin_repaired,
            interrupted_save,
        } => Some(format!(
            "Recovered from .tux (interrupted save: {interrupted_save}, twin repaired: {twin_repaired})"
        )),
        RecoveryOutcome::RestoredFromBackup { backup_id } => {
            Some(format!("Restored backup {backup_id}"))
        }
        RecoveryOutcome::RebuiltFromPlainText { txt_path } => Some(format!(
            "Rebuilt from {}",
            txt_path.display()
        )),
    }
}

fn editor_pos(pos: TextPosition) -> text_editor::Position {
    text_editor::Position {
        line: pos.line,
        column: pos.column,
    }
}

fn lock_project(project: &Arc<Mutex<Project>>) -> std::sync::MutexGuard<'_, Project> {
    project.lock().unwrap_or_else(|e| e.into_inner())
}

fn normalized_scrivening_scope(project: &Project, scope: &ScriveningScope) -> ScriveningScope {
    match scope {
        ScriveningScope::Manuscript => ScriveningScope::Manuscript,
        ScriveningScope::Folder(id) => match project.node(id) {
            Some(BinderNode::Folder(folder)) if !folder.documents().is_empty() => scope.clone(),
            _ => ScriveningScope::Manuscript,
        },
    }
}

pub(crate) fn inspector_target_id(
    project: &Project,
    selected: Option<&str>,
    active_doc_id: &str,
) -> Option<String> {
    if let Some(id) = selected {
        if project.node(id).is_some() {
            return Some(id.to_string());
        }
    }
    if project.document(active_doc_id).is_some() {
        return Some(active_doc_id.to_string());
    }
    project.documents().next().map(|d| d.id.clone())
}

impl State {
    fn new(paths: Paths, config: AppConfig, mut theme: Theme) -> Self {
        let mut project = Project::new("Untitled");
        project.settings.plain_text.strip_indent = config.strip_indent_in_plain_text;
        if let Some(size) = config.editor_font_size {
            theme.typography.font_size = size.clamp(8.0, 48.0);
        }
        let (active_doc_id, body, synopsis) = project
            .documents()
            .next()
            .map(|d| (d.id.clone(), d.body.clone(), d.synopsis.clone()))
            .unwrap_or_default();
        let scrivening = Scrivening::compose_from_project(&project, &ScriveningScope::Manuscript);
        let selected_node_id = (!active_doc_id.is_empty()).then(|| active_doc_id.clone());
        let settings_state = settings::SettingsUiState::new(&theme, &config, &paths);
        let loaded_font_paths = fonts::font_file_paths(&paths.fonts_dir());
        let focus_mode = config.focus_mode_by_default || theme.ui.focus_mode;
        Self {
            paths,
            config,
            theme,
            editor: EditorState::from_text(&body),
            project: Arc::new(Mutex::new(project)),
            tux_path: None,
            title: "Untitled".into(),
            active_doc_id,
            autosave: None,
            save_state: SaveState::Clean,
            words: count_words(&body),
            chars: body.chars().count(),
            notice: None,
            startup_error: None,
            mode: EditorMode::Scene,
            scope: ScriveningScope::Manuscript,
            scrivening,
            selected_node_id,
            synopsis: text_editor::Content::with_text(&synopsis),
            show_binder: true,
            show_inspector: true,
            search_open: false,
            replace_open: false,
            replace_text: String::new(),
            search_query: String::new(),
            case_sensitive: false,
            search_hits: Vec::new(),
            search_index: None,
            pending_delete_id: None,
            pending_after_save: None,
            settings: settings_state,
            loaded_font_paths,
            focus_mode,
            library: LibraryUiState::new(),
        }
    }

    fn fallback(paths: Paths, error: String) -> Self {
        let mut state = Self::new(paths, AppConfig::default(), Theme::default());
        state.startup_error = Some(error);
        state
    }

    fn mark_dirty(&mut self) {
        self.save_state = SaveState::Dirty;
        if let Some(autosave) = &self.autosave {
            autosave.mark_dirty();
        }
    }

    fn refresh_counts(&mut self) {
        let text = self.editor.text();
        self.words = count_words(&text);
        self.chars = text.chars().count();
    }

    fn clear_separator_notice(&mut self) {
        if self.notice.as_deref() == Some(SEPARATOR_NOTICE) {
            self.notice = None;
        }
    }

    fn refresh_search(&mut self) {
        if self.search_query.is_empty() {
            self.search_hits.clear();
            self.search_index = None;
            return;
        }
        let hits = {
            let project = lock_project(&self.project);
            search_project(&project, &self.search_query, self.case_sensitive)
        };
        self.search_hits = hits;
        if self.search_hits.is_empty() {
            self.search_index = None;
        } else {
            self.search_index = Some(
                self.search_index
                    .unwrap_or(0)
                    .min(self.search_hits.len() - 1),
            );
        }
    }

    fn refresh_search_if_open(&mut self) {
        if self.search_open {
            self.refresh_search();
        }
    }

    /// Write current editor contents back to the project model (only on real
    /// changes) and refresh counts and open search results.
    fn sync_current_view(&mut self) {
        let editor_text = self.editor.text();
        match self.mode {
            EditorMode::Scene => {
                let mut changed = false;
                {
                    let mut project = lock_project(&self.project);
                    if let Some(doc) = project.document_mut(&self.active_doc_id) {
                        if doc.body != editor_text {
                            doc.body = editor_text;
                            changed = true;
                        }
                    }
                    if changed {
                        project.touch();
                    }
                }
                if changed {
                    self.mark_dirty();
                }
            }
            EditorMode::Scrivenings => {
                if editor_text != self.scrivening.text {
                    if let Some(changes) = reconcile_edit(&self.scrivening, &editor_text) {
                        let mut changed = false;
                        if !changes.is_empty() {
                            {
                                let mut project = lock_project(&self.project);
                                for (doc_id, body) in &changes {
                                    if let Some(doc) = project.document_mut(doc_id) {
                                        if doc.body != *body {
                                            doc.body = body.clone();
                                            changed = true;
                                        }
                                    }
                                }
                                if changed {
                                    project.touch();
                                }
                            }
                        }
                        let recomposed = {
                            let project = lock_project(&self.project);
                            Scrivening::compose_from_project(&project, &self.scope)
                        };
                        self.scrivening = recomposed;
                        if self.scrivening.text != editor_text {
                            self.editor = EditorState::from_text(&self.scrivening.text);
                        }
                        if changed {
                            self.mark_dirty();
                            self.clear_separator_notice();
                        }
                    } else {
                        self.editor = EditorState::from_text(&self.scrivening.text);
                        self.notice = Some(SEPARATOR_NOTICE.to_string());
                    }
                }
            }
        }
        self.refresh_counts();
        self.refresh_search_if_open();
    }

    fn flush_autosave(&mut self) {
        if let Some(mut autosave) = self.autosave.take() {
            autosave.shutdown();
        }
    }

    fn reload_synopsis_for_inspector(&mut self) {
        let synopsis = {
            let project = lock_project(&self.project);
            inspector_target_id(
                &project,
                self.selected_node_id.as_deref(),
                &self.active_doc_id,
            )
            .and_then(|id| project.document(&id).map(|d| d.synopsis.clone()))
            .unwrap_or_default()
        };
        self.synopsis = text_editor::Content::with_text(&synopsis);
    }

    fn rebuild_scrivening(&mut self, preferred_doc: Option<&str>, caret_offset: Option<usize>) {
        let (scope, scriv) = {
            let project = lock_project(&self.project);
            let scope = normalized_scrivening_scope(&project, &self.scope);
            let scriv = Scrivening::compose_from_project(&project, &scope);
            (scope, scriv)
        };
        self.scope = scope;
        self.scrivening = scriv;

        let mut editor = EditorState::from_text(&self.scrivening.text);
        let target_offset = preferred_doc
            .and_then(|id| self.scrivening.span_for_doc(id).map(|s| s.start))
            .or(caret_offset);
        if let Some(offset) = target_offset {
            let offset = offset.min(self.scrivening.text.len());
            let pos = byte_offset_to_position(&self.scrivening.text, offset);
            editor.move_caret(editor_pos(pos));
        }
        self.editor = editor;
    }

    fn apply_prose_actions(&mut self, actions: Vec<text_editor::Action>) {
        match self.mode {
            EditorMode::Scene => {
                if self.editor.apply(actions) {
                    self.sync_current_view();
                }
            }
            EditorMode::Scrivenings => {
                let scriv_ref = &self.scrivening;
                let mut changes: Option<Vec<(String, String)>> = None;
                let mut rejected = false;
                self.editor.apply_if(actions, |_before, after| {
                    match reconcile_edit(scriv_ref, after) {
                        Some(c) => {
                            changes = Some(c);
                            true
                        }
                        None => {
                            rejected = true;
                            false
                        }
                    }
                });
                if rejected {
                    self.notice = Some(SEPARATOR_NOTICE.to_string());
                    return;
                }
                if let Some(changes) = changes {
                    let mut changed = false;
                    if !changes.is_empty() {
                        {
                            let mut project = lock_project(&self.project);
                            for (doc_id, body) in &changes {
                                if let Some(doc) = project.document_mut(doc_id) {
                                    if doc.body != *body {
                                        doc.body = body.clone();
                                        changed = true;
                                    }
                                }
                            }
                            if changed {
                                project.touch();
                            }
                        }
                    }
                    let recomposed = {
                        let project = lock_project(&self.project);
                        Scrivening::compose_from_project(&project, &self.scope)
                    };
                    self.scrivening = recomposed;
                    if self.scrivening.text == self.editor.text() {
                        self.clear_separator_notice();
                        if changed {
                            self.mark_dirty();
                            self.refresh_counts();
                        }
                        self.refresh_search_if_open();
                    } else {
                        self.editor = EditorState::from_text(&self.scrivening.text);
                        self.refresh_counts();
                    }
                }
            }
        }
    }

    /// Apply non-overlapping byte-range edits on the current view as one undo
    /// step, writing changes back to scene bodies. Scrivenings separators are
    /// never modified: edits crossing separator boundaries are dropped and
    /// Scrivenings edits carry exact per-scene before/after body snapshots.
    fn apply_prose_range_edits(&mut self, edits: Vec<editor::RangeEdit>) -> bool {
        let clean: Vec<editor::RangeEdit> = edits
            .into_iter()
            .map(|e| editor::RangeEdit {
                start: e.start,
                end: e.end,
                insert: normalize_newlines(&e.insert).replace('\0', ""),
            })
            .collect();
        match self.mode {
            EditorMode::Scene => {
                let text = self.editor.text();
                let normalized = editor::normalize_range_edits(&text, &clean);
                if normalized.is_empty() {
                    return false;
                }
                if self.editor.apply_range_edits(&normalized) {
                    self.clear_separator_notice();
                    self.sync_current_view();
                    true
                } else {
                    false
                }
            }
            EditorMode::Scrivenings => {
                self.sync_current_view();
                let spans = &self.scrivening.spans;
                let mut local_by_span: Vec<Vec<editor::RangeEdit>> = vec![Vec::new(); spans.len()];
                let mut any = false;
                for edit in clean {
                    if let Some(idx) = spans
                        .iter()
                        .position(|s| s.start <= edit.start && edit.end <= s.end)
                    {
                        if edit.start == edit.end && edit.insert.is_empty() {
                            continue;
                        }
                        local_by_span[idx].push(editor::RangeEdit {
                            start: edit.start - spans[idx].start,
                            end: edit.end - spans[idx].start,
                            insert: edit.insert,
                        });
                        any = true;
                    }
                }
                if !any {
                    return false;
                }
                let mut before_scenes = Vec::with_capacity(spans.len());
                let mut new_scenes = Vec::with_capacity(spans.len());
                for (idx, span) in spans.iter().enumerate() {
                    let old_body = self.scrivening.text[span.start..span.end].to_string();
                    let normalized = editor::normalize_range_edits(&old_body, &local_by_span[idx]);
                    let new_body = if normalized.is_empty() {
                        old_body.clone()
                    } else {
                        editor::apply_edits_to_string(&old_body, &normalized)
                    };
                    before_scenes.push((span.doc_id.clone(), old_body));
                    new_scenes.push((span.doc_id.clone(), new_body));
                }
                let new_text =
                    Scrivening::compose(new_scenes.iter().map(|(id, b)| (id.as_str(), b.as_str())))
                        .text;
                if new_text == self.editor.text() {
                    return false;
                }
                if !self
                    .editor
                    .apply_scene_bodies(&new_text, before_scenes, new_scenes.clone())
                {
                    return false;
                }
                let mut changed = false;
                {
                    let mut project = lock_project(&self.project);
                    for (doc_id, body) in &new_scenes {
                        if let Some(doc) = project.document_mut(doc_id) {
                            if doc.body != *body {
                                doc.body = body.clone();
                                changed = true;
                            }
                        }
                    }
                    if changed {
                        project.touch();
                    }
                }
                let recomposed = {
                    let project = lock_project(&self.project);
                    Scrivening::compose_from_project(&project, &self.scope)
                };
                self.scrivening = recomposed;
                if self.scrivening.text == new_text {
                    self.clear_separator_notice();
                    if changed {
                        self.mark_dirty();
                    }
                    self.refresh_counts();
                    self.refresh_search_if_open();
                } else {
                    let offset = self.editor.cursor_offset();
                    self.rebuild_scrivening(None, Some(offset));
                }
                changed
            }
        }
    }

    fn apply_tab_indent(&mut self, outdent: bool) {
        let text = self.editor.text();
        let selection = self.editor.selected_byte_range();
        let caret = self.editor.cursor_offset();
        let allowed_spans: Option<Vec<(usize, usize)>> = match self.mode {
            EditorMode::Scene => None,
            EditorMode::Scrivenings => Some(
                self.scrivening
                    .spans
                    .iter()
                    .map(|s| (s.start, s.end))
                    .collect(),
            ),
        };
        let edits = if outdent {
            editor::outdent_range_edits(
                &text,
                selection,
                caret,
                self.config.tab_width,
                allowed_spans.as_deref(),
            )
        } else {
            editor::indent_range_edits(
                &text,
                selection,
                caret,
                &self.config.tab_unit(),
                allowed_spans.as_deref(),
            )
        };
        self.apply_prose_range_edits(edits);
    }

    fn undo_or_redo(&mut self, is_undo: bool) {
        let did = if is_undo {
            self.editor.undo()
        } else {
            self.editor.redo()
        };
        if !did {
            return;
        }
        match self.mode {
            EditorMode::Scene => self.sync_current_view(),
            EditorMode::Scrivenings => {
                if let Some(bodies) = self.editor.scene_bodies().map(|b| b.to_vec()) {
                    let mut changed = false;
                    {
                        let mut project = lock_project(&self.project);
                        for (doc_id, body) in &bodies {
                            if let Some(doc) = project.document_mut(doc_id) {
                                if doc.body != *body {
                                    doc.body = body.clone();
                                    changed = true;
                                }
                            }
                        }
                        if changed {
                            project.touch();
                        }
                    }
                    let recomposed = {
                        let project = lock_project(&self.project);
                        Scrivening::compose_from_project(&project, &self.scope)
                    };
                    self.scrivening = recomposed;
                    if self.scrivening.text == self.editor.text() {
                        self.clear_separator_notice();
                        if changed {
                            self.mark_dirty();
                        }
                        self.refresh_counts();
                        self.refresh_search_if_open();
                        return;
                    }
                }
                let after_text = self.editor.text();
                if after_text == self.scrivening.text {
                    self.refresh_counts();
                    return;
                }
                if let Some(changes) = reconcile_edit(&self.scrivening, &after_text) {
                    let mut changed = false;
                    if !changes.is_empty() {
                        {
                            let mut project = lock_project(&self.project);
                            for (doc_id, body) in &changes {
                                if let Some(doc) = project.document_mut(doc_id) {
                                    if doc.body != *body {
                                        doc.body = body.clone();
                                        changed = true;
                                    }
                                }
                            }
                            if changed {
                                project.touch();
                            }
                        }
                    }
                    let recomposed = {
                        let project = lock_project(&self.project);
                        Scrivening::compose_from_project(&project, &self.scope)
                    };
                    self.scrivening = recomposed;
                    if self.scrivening.text == after_text {
                        self.clear_separator_notice();
                        if changed {
                            self.mark_dirty();
                        }
                        self.refresh_counts();
                        self.refresh_search_if_open();
                    } else if is_undo {
                        let _ = self.editor.redo();
                    } else {
                        let _ = self.editor.undo();
                    }
                } else {
                    if is_undo {
                        let _ = self.editor.redo();
                    } else {
                        let _ = self.editor.undo();
                    }
                    self.notice = Some(SEPARATOR_NOTICE.to_string());
                }
            }
        }
    }
}

/// Switch the active project, flushing pending edits to the previous file first.
fn load_into_state(
    state: &mut State,
    project: Project,
    tux_path: PathBuf,
) -> tuxcriba_storage::Result<()> {
    state.flush_autosave();

    let doc = project.documents().next();
    let body = doc.map(|d| d.body.clone()).unwrap_or_default();
    let synopsis = doc.map(|d| d.synopsis.clone()).unwrap_or_default();
    let active_doc_id = doc.map(|d| d.id.clone()).unwrap_or_default();
    let words = count_words(&body);
    let chars = body.chars().count();
    let scope = ScriveningScope::Manuscript;
    let scrivening = Scrivening::compose_from_project(&project, &scope);

    state.title = project.title.clone();
    state.active_doc_id = active_doc_id.clone();
    state.selected_node_id = if active_doc_id.is_empty() {
        None
    } else {
        Some(active_doc_id)
    };
    state.mode = EditorMode::Scene;
    state.scope = scope;
    state.scrivening = scrivening;
    state.editor = EditorState::from_text(&body);
    state.synopsis = text_editor::Content::with_text(&synopsis);
    state.words = words;
    state.chars = chars;
    state.save_state = SaveState::Clean;
    state.startup_error = None;
    state.pending_delete_id = None;
    state.search_open = false;
    state.replace_open = false;
    state.search_query.clear();
    state.search_hits.clear();
    state.search_index = None;

    {
        let mut shared = lock_project(&state.project);
        *shared = project.clone();
    }

    let mut recent = RecentFiles::load(&state.paths.recent_file()).unwrap_or_default();
    recent.record(&project, &tux_path, state.config.recent_files_limit)?;
    recent.save(&state.paths.recent_file())?;

    state.tux_path = Some(tux_path.clone());
    let store = ProjectStore::new(tux_path, state.paths.clone(), state.config.clone());
    state.autosave = Some(AutosaveHandle::spawn(
        store,
        Arc::clone(&state.project),
        state.config.clone(),
    ));
    Ok(())
}

/// Attach a newly written `.tux` path to the *current* in-memory session after
/// Save / Save As without reloading the project or resetting editor text,
/// cursor, selection, mode or undo history. Records the recent entry and starts
/// autosave for the new path.
fn attach_saved_project_path(
    state: &mut State,
    project: &Project,
    tux_path: PathBuf,
) -> tuxcriba_storage::Result<()> {
    state.flush_autosave();
    let mut recent = RecentFiles::load(&state.paths.recent_file()).unwrap_or_default();
    recent.record(project, &tux_path, state.config.recent_files_limit)?;
    recent.save(&state.paths.recent_file())?;

    state.tux_path = Some(tux_path.clone());
    state.save_state = SaveState::Clean;
    let store = ProjectStore::new(tux_path, state.paths.clone(), state.config.clone());
    state.autosave = Some(AutosaveHandle::spawn(
        store,
        Arc::clone(&state.project),
        state.config.clone(),
    ));
    Ok(())
}

fn ensure_autosave(state: &mut State) {
    if state.autosave.is_none() {
        if let Some(tux_path) = &state.tux_path {
            let store =
                ProjectStore::new(tux_path.clone(), state.paths.clone(), state.config.clone());
            state.autosave = Some(AutosaveHandle::spawn(
                store,
                Arc::clone(&state.project),
                state.config.clone(),
            ));
        }
    }
}

/// Synchronously save `.tux` + `.txt` (with a safety backup) and resume autosave.
/// Must be called without holding a `project` lock because joining the worker
/// can block on the project mutex.
fn save_project_now(state: &mut State, reason: &str) -> Result<(), String> {
    state.sync_current_view();
    let Some(tux_path) = state.tux_path.clone() else {
        return Err("Project has no file location yet".to_string());
    };
    state.flush_autosave();
    let project = {
        let guard = lock_project(&state.project);
        guard.clone()
    };
    let result = ProjectStore::new(tux_path, state.paths.clone(), state.config.clone())
        .save(&project, reason);
    ensure_autosave(state);
    match result {
        Ok(record) => {
            state.save_state = SaveState::Saved(record.backup_id);
            Ok(())
        }
        Err(e) => {
            let msg = e.to_string();
            state.save_state = SaveState::Error(msg.clone());
            Err(msg)
        }
    }
}

fn is_background_message(message: &Message) -> bool {
    match message {
        Message::Edit(action) | Message::SynopsisEdited(action) => action.is_edit(),
        Message::Typed(_)
        | Message::SmartEnter
        | Message::SmartBackspace
        | Message::Undo
        | Message::Redo
        | Message::IndentTab
        | Message::OutdentTab
        | Message::ZoomIn
        | Message::ZoomOut
        | Message::ZoomReset
        | Message::Save
        | Message::SaveAs
        | Message::SaveAsPicked(_)
        | Message::Open
        | Message::OpenPicked(_)
        | Message::New
        | Message::NewScene
        | Message::NewFolder
        | Message::MoveNodeUp
        | Message::MoveNodeDown
        | Message::IndentNode
        | Message::OutdentNode
        | Message::RequestDeleteNode
        | Message::ConfirmDeleteNode
        | Message::CancelDeleteNode
        | Message::RenameNodeTitle(_)
        | Message::NodeStatusChanged(_)
        | Message::NodeLabelChanged(_)
        | Message::SelectNode(_)
        | Message::ToggleNodeCollapsed(_)
        | Message::SetEditorMode(_)
        | Message::SetScriveningScope(_)
        | Message::ToggleBinder
        | Message::ToggleInspector
        | Message::OpenSearch
        | Message::OpenReplace
        | Message::ToggleSearch
        | Message::SearchQueryChanged(_)
        | Message::ReplaceTextChanged(_)
        | Message::ReplaceCurrent
        | Message::ReplaceAll
        | Message::SearchCaseToggled
        | Message::SearchNext
        | Message::SearchPrev
        | Message::SearchResultClicked(_)
        | Message::ToggleFocusMode => true,
        // NOTE: Library modal messages (`LibraryFilterChanged`, `Library*`,
        // `ToggleLibrary`, `CloseLibrary`) are intentionally NOT here: this
        // predicate blocks whenever *either* modal is open. Library messages
        // guard on `state.library.open` in their own arms instead.
        _ => false,
    }
}

fn update(state: &mut State, message: Message) -> Task<Message> {
    if (state.settings.open || state.library.open) && is_background_message(&message) {
        // A Save As prompt opened to protect unsaved work before a pending
        // action (e.g. Library open -> Open entry) must still be answered
        // while that modal is open.
        let pending_save_reply =
            matches!(message, Message::SaveAsPicked(_)) && state.pending_after_save.is_some();
        if !pending_save_reply {
            return Task::none();
        }
    }
    let indent = state.theme.typography.first_line_indent.clone();

    match message {
        Message::Edit(action) => {
            if action.is_edit() {
                let action = match action {
                    text_editor::Action::Edit(text_editor::Edit::Paste(content)) => {
                        let clean = normalize_newlines(content.as_str()).replace('\0', "");
                        text_editor::Action::Edit(text_editor::Edit::Paste(Arc::new(clean)))
                    }
                    other => other,
                };
                state.apply_prose_actions(vec![action]);
            } else {
                state.editor.perform_motion(action);
            }
        }
        Message::Typed(typed) => {
            let (before, after) = state.editor.line_context();
            let actions = if state.editor.has_selection() {
                editor::plain_insert(typed)
            } else {
                editor::typing_actions(&before, &after, typed, &state.config.writing)
            };
            state.apply_prose_actions(actions);
        }
        Message::SmartEnter => {
            let (before, _) = state.editor.line_context();
            let actions = if state.editor.has_selection() {
                vec![text_editor::Action::Edit(text_editor::Edit::Enter)]
            } else {
                editor::enter_actions(&before, &indent)
            };
            state.apply_prose_actions(actions);
        }
        Message::IndentTab => {
            state.apply_tab_indent(false);
            return Task::none();
        }
        Message::OutdentTab => {
            state.apply_tab_indent(true);
            return Task::none();
        }
        Message::SmartBackspace => {
            let (before, _) = state.editor.line_context();
            let actions = if state.editor.has_selection() {
                vec![text_editor::Action::Edit(text_editor::Edit::Backspace)]
            } else {
                editor::backspace_actions(&before, &indent)
            };
            state.apply_prose_actions(actions);
        }
        Message::Undo => state.undo_or_redo(true),
        Message::Redo => state.undo_or_redo(false),
        Message::Save => {
            if state.tux_path.is_some() {
                if let Err(e) = save_project_now(state, "manual") {
                    state.notice = Some(e);
                }
            } else {
                state.pending_after_save = None;
                return pick_save_as(state);
            }
        }
        Message::SaveAs => {
            state.pending_after_save = None;
            return pick_save_as(state);
        }
        Message::Open => return pick_open(),
        Message::New => return guard_unsaved_before(state, PendingAction::New),
        Message::SaveAsPicked(Some(path)) => {
            state.sync_current_view();
            state.flush_autosave();
            let mut path = path;
            if path.extension().and_then(|e| e.to_str()) != Some("tux") {
                path.set_extension("tux");
            }
            let project = {
                let guard = lock_project(&state.project);
                guard.clone()
            };
            let pending = state.pending_after_save.take();
            match ProjectStore::new(&path, state.paths.clone(), state.config.clone())
                .save(&project, "manual")
            {
                Ok(_) => match attach_saved_project_path(state, &project, path.clone()) {
                    Ok(()) => {
                        if let Some(action) = pending {
                            return run_pending_action(state, action);
                        }
                        state.notice = Some(format!("Saved to {}", path.display()));
                    }
                    Err(e) => {
                        ensure_autosave(state);
                        state.notice = Some(e.to_string());
                    }
                },
                Err(e) => {
                    ensure_autosave(state);
                    state.notice = Some(e.to_string());
                }
            }
        }
        Message::OpenPicked(Some(path)) => {
            return guard_unsaved_before(state, PendingAction::OpenPath(path));
        }
        Message::CloseRequested(id) => {
            if has_unsaved_unstored_content(state) {
                state.pending_after_save = Some(PendingAction::CloseWindow(id));
                return pick_save_as(state);
            }
            state.pending_after_save = None;
            return run_pending_action(state, PendingAction::CloseWindow(id));
        }
        Message::SaveAsPicked(None) => {
            if state.pending_after_save.take().is_some() {
                state.notice = Some("Save cancelled - nothing was closed or replaced".to_string());
            }
        }
        Message::OpenPicked(None) => {}

        Message::Tick => {
            if let Some(autosave) = &state.autosave {
                state.save_state = autosave.state();
            }
        }

        // ---- Binder ----
        Message::SelectNode(id) => {
            state.sync_current_view();
            let info = {
                let mut project = lock_project(&state.project);
                match project.node(&id) {
                    None => None,
                    Some(BinderNode::Folder(_)) => {
                        Some((true, String::new(), String::new(), false))
                    }
                    Some(BinderNode::Document(_)) => {
                        let expanded = project.expand_ancestors(&id);
                        let (body, synopsis) = project
                            .document(&id)
                            .map(|d| (d.body.clone(), d.synopsis.clone()))
                            .unwrap_or_default();
                        Some((false, body, synopsis, expanded))
                    }
                }
            };
            let Some((is_folder, body, synopsis, expanded)) = info else {
                return Task::none();
            };
            if expanded {
                state.mark_dirty();
            }
            state.pending_delete_id = None;
            state.selected_node_id = Some(id.clone());
            if is_folder {
                state.reload_synopsis_for_inspector();
                return Task::none();
            }

            let prev_active = state.active_doc_id.clone();
            state.active_doc_id = id.clone();
            state.synopsis = text_editor::Content::with_text(&synopsis);
            match state.mode {
                EditorMode::Scene => {
                    if prev_active != id {
                        state.editor = EditorState::from_text(&body);
                        state
                            .editor
                            .move_caret(text_editor::Position { line: 0, column: 0 });
                    }
                    state.refresh_counts();
                    state.refresh_search_if_open();
                }
                EditorMode::Scrivenings => {
                    if state.scrivening.span_for_doc(&id).is_some() {
                        if let Some(span) = state.scrivening.span_for_doc(&id) {
                            let start = span.start;
                            let text = state.scrivening.text.clone();
                            let pos = byte_offset_to_position(&text, start);
                            state.editor.move_caret(editor_pos(pos));
                        }
                        state.refresh_counts();
                        state.refresh_search_if_open();
                    } else {
                        state.scope = ScriveningScope::Manuscript;
                        state.rebuild_scrivening(Some(&id), None);
                        state.refresh_counts();
                        state.refresh_search_if_open();
                    }
                }
            }
            return operation::focus(PROSE_EDITOR_ID);
        }
        Message::ToggleNodeCollapsed(id) => {
            state.sync_current_view();
            let changed = {
                let mut project = lock_project(&state.project);
                project.toggle_collapsed(&id)
            };
            if changed {
                state.mark_dirty();
            }
        }
        Message::NewScene => {
            state.sync_current_view();
            let anchor = anchor_node_id(state);
            let (new_id, body, synopsis, scope, scriv) = {
                let mut project = lock_project(&state.project);
                let new_id = project.create_scene_near(anchor.as_deref());
                project.expand_ancestors(&new_id);
                let (body, synopsis) = project
                    .document(&new_id)
                    .map(|d| (d.body.clone(), d.synopsis.clone()))
                    .unwrap_or_default();
                let scope = normalized_scrivening_scope(&project, &state.scope);
                let scriv = Scrivening::compose_from_project(&project, &scope);
                (new_id, body, synopsis, scope, scriv)
            };
            state.mark_dirty();
            state.pending_delete_id = None;
            state.mode = EditorMode::Scene;
            state.scope = scope;
            state.scrivening = scriv;
            state.active_doc_id = new_id.clone();
            state.selected_node_id = Some(new_id);
            state.editor = EditorState::from_text(&body);
            state
                .editor
                .move_caret(text_editor::Position { line: 0, column: 0 });
            state.synopsis = text_editor::Content::with_text(&synopsis);
            state.refresh_counts();
            state.refresh_search_if_open();
            return operation::focus(PROSE_EDITOR_ID);
        }
        Message::NewFolder => {
            state.sync_current_view();
            let anchor = anchor_node_id(state);
            let (new_id, scope, scriv) = {
                let mut project = lock_project(&state.project);
                let new_id = project.create_folder_near(anchor.as_deref());
                let scope = normalized_scrivening_scope(&project, &state.scope);
                let scriv = Scrivening::compose_from_project(&project, &scope);
                (new_id, scope, scriv)
            };
            state.mark_dirty();
            state.show_binder = true;
            state.pending_delete_id = None;
            state.selected_node_id = Some(new_id);
            state.scope = scope;
            state.scrivening = scriv;
            state.refresh_search_if_open();
            if state.show_inspector {
                return operation::focus(NODE_TITLE_INPUT_ID);
            }
            return Task::none();
        }
        Message::MoveNodeUp => move_selected_node(state, |p, id| p.move_up(id)),
        Message::MoveNodeDown => move_selected_node(state, |p, id| p.move_down(id)),
        Message::IndentNode => move_selected_node(state, |p, id| p.indent_node(id)),
        Message::OutdentNode => move_selected_node(state, |p, id| p.outdent_node(id)),
        Message::RequestDeleteNode => {
            let selected = state.selected_node_id.clone();
            let valid = {
                let project = lock_project(&state.project);
                selected
                    .as_deref()
                    .is_some_and(|id| project.node(id).is_some())
            };
            state.pending_delete_id = if valid { selected } else { None };
        }
        Message::CancelDeleteNode => {
            state.pending_delete_id = None;
        }
        Message::ConfirmDeleteNode => {
            let Some(id) = state.pending_delete_id.take() else {
                return Task::none();
            };
            state.sync_current_view();
            if state.tux_path.is_some() {
                if let Err(e) = save_project_now(state, "before-delete") {
                    state.notice = Some(format!(
                        "Delete cancelled - could not save safety backup: {e}"
                    ));
                    return Task::none();
                }
            } else {
                state.mark_dirty();
            }

            let prev_active = state.active_doc_id.clone();
            let selection = {
                let mut project = lock_project(&state.project);
                let removed = project.remove_node(&id).is_some();
                let scope = normalized_scrivening_scope(&project, &state.scope);
                let scriv = Scrivening::compose_from_project(&project, &scope);
                let scope_doc_ids: Vec<String> = project
                    .documents_in_scope(&scope)
                    .into_iter()
                    .map(|d| d.id.clone())
                    .collect();

                let next_active = if scope_doc_ids.contains(&state.active_doc_id) {
                    state.active_doc_id.clone()
                } else {
                    scope_doc_ids
                        .first()
                        .cloned()
                        .unwrap_or_else(|| state.active_doc_id.clone())
                };
                let next_selected = if removed
                    || state.selected_node_id.as_deref() == Some(id.as_str())
                    || !state
                        .selected_node_id
                        .as_deref()
                        .is_some_and(|sid| project.node(sid).is_some())
                {
                    Some(next_active.clone())
                } else {
                    state.selected_node_id.clone()
                };
                let (body, synopsis) = project
                    .document(&next_active)
                    .map(|d| (d.body.clone(), d.synopsis.clone()))
                    .unwrap_or_default();
                (scope, scriv, next_active, next_selected, body, synopsis)
            };
            let (scope, scriv, next_active, next_selected, body, synopsis) = selection;
            state.scope = scope;
            state.scrivening = scriv;
            state.active_doc_id = next_active.clone();
            state.selected_node_id = next_selected;
            state.synopsis = text_editor::Content::with_text(&synopsis);
            match state.mode {
                EditorMode::Scene => {
                    if prev_active != next_active || state.editor.text() != body {
                        state.editor = EditorState::from_text(&body);
                    }
                }
                EditorMode::Scrivenings => {
                    state.rebuild_scrivening(Some(&next_active), None);
                }
            }
            state.refresh_counts();
            state.refresh_search_if_open();
            if state.tux_path.is_some() {
                if let Err(e) = save_project_now(state, "after-delete") {
                    state.mark_dirty();
                    state.notice = Some(format!("Deleted, but saving failed: {e}"));
                }
            } else {
                state.mark_dirty();
            }
        }

        // ---- Metadata (never touches the prose editor) ----
        Message::RenameNodeTitle(value) => {
            let target = inspector_target(state);
            if let Some(id) = target {
                let changed = {
                    let mut project = lock_project(&state.project);
                    project.set_node_title(&id, value)
                };
                if changed {
                    state.mark_dirty();
                }
            }
        }
        Message::NodeStatusChanged(value) => {
            let target = inspector_target(state);
            if let Some(id) = target {
                let mut changed = false;
                {
                    let mut project = lock_project(&state.project);
                    if let Some(doc) = project.document_mut(&id) {
                        if doc.status != value {
                            doc.status = value;
                            changed = true;
                        }
                    }
                    if changed {
                        project.touch();
                    }
                }
                if changed {
                    state.mark_dirty();
                }
            }
        }
        Message::NodeLabelChanged(value) => {
            let target = inspector_target(state);
            if let Some(id) = target {
                let mut changed = false;
                {
                    let mut project = lock_project(&state.project);
                    if let Some(doc) = project.document_mut(&id) {
                        if doc.label != value {
                            doc.label = value;
                            changed = true;
                        }
                    }
                    if changed {
                        project.touch();
                    }
                }
                if changed {
                    state.mark_dirty();
                }
            }
        }
        Message::SynopsisEdited(action) => {
            let is_edit = action.is_edit();
            state.synopsis.perform(action);
            if is_edit {
                let text = state.synopsis.text();
                let target = inspector_target(state);
                if let Some(id) = target {
                    let mut changed = false;
                    {
                        let mut project = lock_project(&state.project);
                        if let Some(doc) = project.document_mut(&id) {
                            if doc.synopsis != text {
                                doc.synopsis = text;
                                changed = true;
                            }
                        }
                        if changed {
                            project.touch();
                        }
                    }
                    if changed {
                        state.mark_dirty();
                    }
                }
            }
        }

        // ---- Mode & scope ----
        Message::SetEditorMode(mode) => {
            state.sync_current_view();
            if state.mode != mode {
                match mode {
                    EditorMode::Scene => switch_to_scene_mode(state),
                    EditorMode::Scrivenings => switch_to_scrivenings_mode(state, None),
                }
            }
            return operation::focus(PROSE_EDITOR_ID);
        }
        Message::SetScriveningScope(scope) => {
            state.sync_current_view();
            switch_to_scrivenings_mode(state, Some(scope));
            return operation::focus(PROSE_EDITOR_ID);
        }

        // ---- Search ----
        Message::OpenSearch => return open_search(state),
        Message::OpenReplace => {
            state.search_open = true;
            state.replace_open = true;
            state.refresh_search();
            return operation::focus(SEARCH_INPUT_ID);
        }
        Message::ToggleSearch => {
            if state.search_open {
                state.search_open = false;
                state.replace_open = false;
                return operation::focus(PROSE_EDITOR_ID);
            }
            return open_search(state);
        }
        Message::CloseSearch => {
            // Esc ladder: Settings -> Library -> Find -> Focus mode.
            if state.settings.open {
                state.settings.close();
                return operation::focus(PROSE_EDITOR_ID);
            }
            if state.library.open {
                state.library.close();
                return operation::focus(PROSE_EDITOR_ID);
            }
            if state.search_open {
                state.search_open = false;
                state.replace_open = false;
                return operation::focus(PROSE_EDITOR_ID);
            }
            if state.focus_mode {
                state.focus_mode = false;
                return operation::focus(PROSE_EDITOR_ID);
            }
            return Task::none();
        }
        Message::SearchQueryChanged(query) => {
            state.search_query = query;
            state.search_index = None;
            state.refresh_search();
            if !state.search_hits.is_empty() {
                jump_to_hit(state, 0);
            }
            return Task::none();
        }
        Message::SearchCaseToggled => {
            state.case_sensitive = !state.case_sensitive;
            state.refresh_search();
            if !state.search_hits.is_empty() {
                let idx = state.search_index.unwrap_or(0);
                jump_to_hit(state, idx);
            }
            return Task::none();
        }
        Message::SearchNext | Message::SearchPrev => {
            if !state.search_open || state.search_hits.is_empty() {
                return Task::none();
            }
            let len = state.search_hits.len();
            let forward = matches!(message, Message::SearchNext);
            let next = match (state.search_index, forward) {
                (None, _) => 0,
                (Some(i), true) => (i + 1) % len,
                (Some(0), false) => len - 1,
                (Some(i), false) => i - 1,
            };
            jump_to_hit(state, next);
            return Task::none();
        }
        Message::SearchResultClicked(index) => {
            if state.search_open && index < state.search_hits.len() {
                jump_to_hit(state, index);
            }
            return operation::focus(PROSE_EDITOR_ID);
        }
        Message::ReplaceTextChanged(value) => state.replace_text = value,
        Message::ReplaceCurrent => {
            replace_current(state);
            return Task::none();
        }
        Message::ReplaceAll => {
            replace_all(state);
            return Task::none();
        }

        // ---- Panels ----
        Message::ToggleBinder => {
            if state.focus_mode {
                state.focus_mode = false;
                state.show_binder = true;
            } else {
                state.show_binder = !state.show_binder;
            }
        }
        Message::ToggleInspector => {
            if state.focus_mode {
                state.focus_mode = false;
                state.show_inspector = true;
            } else {
                state.show_inspector = !state.show_inspector;
            }
        }
        Message::ToggleFocusMode => {
            state.focus_mode = !state.focus_mode;
            return operation::focus(PROSE_EDITOR_ID);
        }
        Message::ZoomIn | Message::ZoomOut | Message::ZoomReset => {
            let current = state.theme.typography.font_size;
            let next = match message {
                Message::ZoomIn => (current + 1.0).round().clamp(8.0, 48.0),
                Message::ZoomOut => (current - 1.0).round().clamp(8.0, 48.0),
                _ => Theme::default().typography.font_size.clamp(8.0, 48.0),
            };
            state
                .settings
                .set_slider(settings::ThemeSlider::FontSize, next, &mut state.theme);
            sync_editor_font_size_config(state);
            return Task::none();
        }

        // ---- Settings & theme editor (M5) ----
        Message::OpenSettings => return open_settings(state),
        Message::CloseSettings => return close_settings(state),
        Message::ToggleSettings => {
            return if state.settings.open {
                close_settings(state)
            } else {
                open_settings(state)
            };
        }
        Message::SettingsTabSelected(tab) => {
            state.settings.select_tab(tab, &state.paths);
            if tab == settings::SettingsTab::General {
                state.settings.sync_config_buffers(&state.config);
            }
            return operation::focus(state.settings.initial_input_id());
        }
        Message::ThemeSubTabSelected(sub) => {
            state.settings.theme_sub_tab = sub;
        }
        Message::ThemeSelected(name) => {
            state.config.editor_font_size = None;
            let _ = state.settings.select_theme(
                &name,
                &mut state.theme,
                &mut state.config,
                &state.paths,
            );
            if state.theme.ui.focus_mode {
                state.focus_mode = true;
            }
        }
        Message::ThemeNameInput(value) => state.settings.set_name_input(value),
        Message::ThemeColorInput(key, value) => {
            state.settings.set_color_input(key, value, &mut state.theme);
        }
        Message::ThemeColorSubmit(key) => {
            state.settings.submit_color(key, &mut state.theme);
        }
        Message::ThemeSliderChanged(kind, value) => {
            state.settings.set_slider(kind, value, &mut state.theme);
            if kind == settings::ThemeSlider::FontSize {
                sync_editor_font_size_config(state);
            }
        }
        Message::FontSizeInputChanged(value) => {
            state
                .settings
                .set_font_size_input(value.clone(), &mut state.theme);
            if value
                .trim()
                .parse::<f32>()
                .is_ok_and(|v| v.is_finite() && (8.0..=48.0).contains(&v))
            {
                sync_editor_font_size_config(state);
            }
        }
        Message::FontSizeSubmitted => {
            state.settings.submit_font_size(&mut state.theme);
            sync_editor_font_size_config(state);
        }
        Message::FirstLineIndentInput(value) => {
            state.settings.set_indent_input(value, &mut state.theme);
        }
        Message::FirstLineIndentPreset(preset) => {
            state.settings.set_indent_preset(preset, &mut state.theme);
        }
        Message::ThemeStatusBarToggled(visible) => {
            state
                .settings
                .set_status_bar_visible(visible, &mut state.theme);
        }
        Message::ThemeSave => {
            let name = match state.settings.validated_theme_name() {
                Ok(name) => name,
                Err(msg) => {
                    state.settings.status = Some(msg);
                    return Task::none();
                }
            };
            if let Some(path) = state.settings.theme_file_path.clone() {
                let _ = state.settings.save_theme_to(
                    &path,
                    &mut state.theme,
                    &mut state.config,
                    &state.paths,
                );
                return Task::none();
            }
            let themes_dir = state.paths.themes_dir();
            let file_name = format!("{}.toml", sanitize_name(&name));
            return Task::perform(
                async move {
                    rfd::FileDialog::new()
                        .add_filter("Theme TOML", &["toml"])
                        .set_directory(themes_dir)
                        .set_file_name(file_name)
                        .save_file()
                },
                Message::ThemeSavePicked,
            );
        }
        Message::ThemeSavePicked(picked) => {
            let Some(mut path) = picked else {
                return Task::none();
            };
            if !path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|ext| ext.eq_ignore_ascii_case("toml"))
            {
                path.set_extension("toml");
            }
            let _ = state.settings.save_theme_to(
                &path,
                &mut state.theme,
                &mut state.config,
                &state.paths,
            );
            return Task::none();
        }
        Message::ThemeNew => {
            state
                .settings
                .new_theme_draft(&mut state.theme, &state.paths);
        }
        Message::ThemeRevert => {
            let _ = state
                .settings
                .revert_theme(&state.paths, &mut state.theme, &mut state.config);
            state.config.editor_font_size = Some(state.theme.typography.font_size);
            let _ = state.config.save(&state.paths.config_file());
            if state.theme.ui.focus_mode {
                state.focus_mode = true;
            }
        }
        Message::FontFilterChanged(value) => state.settings.font_filter = value,
        Message::FontFamilyInputChanged(value) => {
            state
                .settings
                .set_font_family_input(value, &mut state.theme);
        }
        Message::FontFamilyPicked(family) => {
            state.settings.pick_font_family(&family, &mut state.theme);
        }
        Message::FontImport => {
            return Task::perform(
                async {
                    rfd::FileDialog::new()
                        .add_filter("Fonts", &["ttf", "otf", "ttc", "otc"])
                        .pick_file()
                },
                Message::FontFilePicked,
            );
        }
        Message::FontFilePicked(picked) => return handle_font_file_picked(state, picked),
        Message::FontReload => return handle_font_reload(state),
        Message::FontLoaded {
            path,
            label,
            result,
        } => {
            match result {
                Ok(()) => {
                    tracing::debug!(path = %path.display(), "font loaded into compositor");
                    state.settings.status = Some(format!("Font loaded and active: {label}"));
                }
                Err(err) => match err {},
            }
            return Task::none();
        }
        Message::TabUnitSelected(spaces) => {
            state
                .settings
                .set_tab_insert_spaces(spaces, &mut state.config, &state.paths);
        }
        Message::TabSizeInput(value) => {
            state
                .settings
                .set_tab_width_input(value, &mut state.config, &state.paths);
        }
        Message::StripIndentDefaultToggled(enabled) => {
            state
                .settings
                .set_strip_indent_default(enabled, &mut state.config, &state.paths);
        }
        Message::ThemeFocusModeToggled(enabled) => {
            state.settings.set_focus_mode(enabled, &mut state.theme);
            state.focus_mode = enabled;
        }
        Message::FocusModeDefaultToggled(enabled) => {
            state
                .settings
                .set_focus_default(enabled, &mut state.config, &state.paths);
        }
        Message::WritingToggleSet(field, enabled) => {
            state
                .settings
                .set_writing_toggle(field, enabled, &mut state.config, &state.paths);
        }
        Message::QuoteStyleSelected(style) => {
            state
                .settings
                .set_quote_style(style, &mut state.config, &state.paths);
        }

        // ---- Recent files library (M6) ----
        Message::OpenLibrary => return open_library(state),
        Message::CloseLibrary => {
            state.library.close();
            return operation::focus(PROSE_EDITOR_ID);
        }
        Message::ToggleLibrary => {
            return if state.library.open {
                state.library.close();
                operation::focus(PROSE_EDITOR_ID)
            } else {
                open_library(state)
            };
        }
        Message::LibraryFilterChanged(value) => {
            if state.library.open {
                state.library.set_filter(value);
            }
        }
        Message::LibraryOpenIndex(index) => {
            return open_library_entry(state, index);
        }
        Message::LibraryOpenSelected => {
            if state.library.open {
                if let Some(index) = state.library.selected_entry_index() {
                    return open_library_entry(state, index);
                }
            }
        }
        Message::LibrarySelectPrev => {
            if state.library.open {
                state.library.move_selection(-1);
            }
        }
        Message::LibrarySelectNext => {
            if state.library.open {
                state.library.move_selection(1);
            }
        }
        Message::LibraryRemoveIndex(index) => {
            if state.library.open {
                match state
                    .library
                    .remove_entry_index(index, &state.paths.recent_file())
                {
                    Ok(title) => {
                        state.library.status = Some(format!(
                            "Forgot '{title}' from recent.json (manuscript file kept on disk)"
                        ));
                    }
                    Err(e) => state.library.status = Some(e),
                }
            }
        }
        Message::LibraryOpenDialog => {
            if state.library.open {
                return guard_unsaved_before(state, PendingAction::LibraryOpenDialog);
            }
        }
        Message::LibraryNewDialog => {
            if state.library.open {
                return guard_unsaved_before(state, PendingAction::New);
            }
        }
    }

    Task::none()
}

fn open_settings(state: &mut State) -> Task<Message> {
    state.library.close();
    state
        .settings
        .open_settings(&state.theme, &state.config, &state.paths);
    operation::focus(state.settings.initial_input_id())
}

fn open_library(state: &mut State) -> Task<Message> {
    state.settings.close();
    state.library.open_library(&state.paths.recent_file());
    operation::focus(library::LIBRARY_FILTER_INPUT_ID)
}

/// Open a `.tux` manuscript path from the library, flushing the current
/// project's autosave first. Never creates a missing file.
fn open_library_entry(state: &mut State, index: usize) -> Task<Message> {
    if !state.library.open {
        return Task::none();
    }
    guard_unsaved_before(state, PendingAction::OpenLibraryIndex(index))
}

/// Open a `.tux` manuscript from the library without re-running the unsaved
/// prompt (already handled by `guard_unsaved_before` before calling this).
fn open_library_entry_now(state: &mut State, index: usize) -> Task<Message> {
    if !state.library.open {
        return Task::none();
    }
    let Some(entry) = state.library.entries.get(index).cloned() else {
        return Task::none();
    };
    state.library.select_entry_index(index);
    let path = entry.path;
    if !path.is_file() {
        // Refresh missing badges from disk and surface a clear explanation.
        // Do not flush/close the current manuscript or create any file.
        state.library.refresh(&state.paths.recent_file());
        state.library.status = Some(format!(
            "File no longer exists at {} - nothing was opened or created. Use Remove to forget it.",
            path.display()
        ));
        return Task::none();
    }

    match open_project_path(state, path) {
        Ok(()) => {
            state.library.close();
            operation::focus(PROSE_EDITOR_ID)
        }
        Err(e) => {
            state.library.status = Some(format!("Could not open manuscript: {e}"));
            Task::none()
        }
    }
}

/// Shared safe project-open path used by Open... and the recent files library.
/// Flushes pending edits to the current manuscript before loading from disk;
/// on failure restarts autosave for the still-open current manuscript.
fn open_project_path(state: &mut State, path: PathBuf) -> Result<(), String> {
    state.notice = None;
    // Flush the active document before reading the target from disk so
    // reopening the current file cannot overwrite newer unsaved edits.
    state.sync_current_view();
    state.flush_autosave();
    match recover_project(&path, &state.paths, &state.config)
        .and_then(|outcome| {
            state.notice = recovery_notice(&outcome);
            load_project(&path)
        })
        .and_then(|(project, report)| {
            if report.twin_status != tuxcriba_storage::TwinStatus::Match {
                let note = format!("Plain-text twin was {:?}", report.twin_status);
                state.notice = Some(match state.notice.take() {
                    Some(existing) => format!("{existing}; {note}"),
                    None => note,
                });
            }
            load_into_state(state, project, path)
        }) {
        Ok(()) => Ok(()),
        Err(e) => {
            ensure_autosave(state);
            let msg = e.to_string();
            state.notice = Some(msg.clone());
            Err(msg)
        }
    }
}

/// Active focus-mode line span (caret line plus selection anchor line), or
/// `None` when focus mode is off.
fn focus_active_range(state: &State) -> Option<(usize, usize)> {
    if !state.focus_mode {
        return None;
    }
    let cursor = state.editor.content().cursor();
    let line = cursor.position.line;
    let Some(sel) = cursor.selection else {
        return Some((line, line));
    };
    Some((line.min(sel.line), line.max(sel.line)))
}

fn close_settings(state: &mut State) -> Task<Message> {
    state.settings.close();
    operation::focus(PROSE_EDITOR_ID)
}

fn sync_editor_font_size_config(state: &mut State) {
    let size = state.theme.typography.font_size.clamp(8.0, 48.0);
    state.config.editor_font_size = Some(size);
    if let Err(e) = state.config.save(&state.paths.config_file()) {
        state.notice = Some(format!("Could not save font size to config.toml: {e}"));
    }
}

fn current_view_spans(state: &State) -> Option<Vec<SceneSpan>> {
    match state.mode {
        EditorMode::Scene => None,
        EditorMode::Scrivenings => Some(state.scrivening.spans.clone()),
    }
}

/// Matches of `query` in `text` that lie entirely inside a scene body when
/// `spans` is provided (Scrivenings), so separators are never matched.
pub(crate) fn view_matches(
    text: &str,
    query: &str,
    case_sensitive: bool,
    spans: Option<&[SceneSpan]>,
) -> Vec<(usize, usize)> {
    if query.is_empty() {
        return Vec::new();
    }
    find_matches(text, query, case_sensitive)
        .into_iter()
        .filter(|(s, e)| {
            spans.is_none_or(|spans| spans.iter().any(|span| span.start <= *s && *e <= span.end))
        })
        .collect()
}

fn select_view_range(state: &mut State, start: usize, end: usize) {
    let text = state.editor.text();
    let s = byte_offset_to_position(&text, start.min(text.len()));
    let e = byte_offset_to_position(&text, end.min(text.len()));
    state.editor.select_range(editor_pos(s), editor_pos(e));
}

fn replace_current(state: &mut State) {
    let query = state.search_query.clone();
    if query.is_empty() {
        state.notice = Some("Type a search query before replacing".into());
        return;
    }
    let replacement = state.replace_text.clone();
    if query == replacement {
        state.notice = Some("Replacement text is identical to search text".into());
        return;
    }
    let text = state.editor.text();
    let spans = current_view_spans(state);
    let matches = view_matches(&text, &query, state.case_sensitive, spans.as_deref());
    if matches.is_empty() {
        state.notice = Some("No matches in the current view".into());
        return;
    }
    let chosen = match state.editor.selected_byte_range() {
        Some(sel) if matches.contains(&sel) => sel,
        _ => {
            let caret = state.editor.cursor_offset();
            matches
                .iter()
                .copied()
                .find(|(s, _)| *s >= caret)
                .unwrap_or(matches[0])
        }
    };
    let applied = state.apply_prose_range_edits(vec![editor::RangeEdit {
        start: chosen.0,
        end: chosen.1,
        insert: replacement,
    }]);
    if !applied {
        state.notice = Some("Nothing replaced in the current view".into());
        return;
    }
    state.clear_separator_notice();
    state.refresh_search();
    let new_text = state.editor.text();
    let next_spans = current_view_spans(state);
    let remaining = view_matches(
        &new_text,
        &query,
        state.case_sensitive,
        next_spans.as_deref(),
    );
    if let Some(&(s, e)) = remaining
        .iter()
        .find(|(s, _)| *s >= chosen.0)
        .or_else(|| remaining.first())
    {
        select_view_range(state, s, e);
    }
    state.notice = Some("Replaced 1 occurrence".into());
}

fn replace_all(state: &mut State) {
    let query = state.search_query.clone();
    if query.is_empty() {
        state.notice = Some("Type a search query before replacing".into());
        return;
    }
    let replacement = state.replace_text.clone();
    if query == replacement {
        state.notice = Some("Replacement text is identical to search text".into());
        return;
    }
    let text = state.editor.text();
    let spans = current_view_spans(state);
    let matches = view_matches(&text, &query, state.case_sensitive, spans.as_deref());
    let count = matches.len();
    if count == 0 {
        state.notice = Some("No matches in the current view".into());
        return;
    }
    let edits: Vec<editor::RangeEdit> = matches
        .into_iter()
        .map(|(start, end)| editor::RangeEdit {
            start,
            end,
            insert: replacement.clone(),
        })
        .collect();
    if state.apply_prose_range_edits(edits) {
        state.clear_separator_notice();
        state.refresh_search();
        state.notice = Some(format!("Replaced {count} occurrence(s)"));
    }
}

fn has_unsaved_unstored_content(state: &State) -> bool {
    if state.tux_path.is_some() {
        return false;
    }
    if matches!(state.save_state, SaveState::Dirty | SaveState::Error(_))
        || state.editor.can_undo()
        || !state.editor.text().trim().is_empty()
    {
        return true;
    }
    let project = lock_project(&state.project);
    let any_body = project
        .documents()
        .any(|d| !d.body.is_empty() || !d.synopsis.is_empty());
    any_body
}

fn guard_unsaved_before(state: &mut State, action: PendingAction) -> Task<Message> {
    if has_unsaved_unstored_content(state) {
        state.pending_after_save = Some(action);
        pick_save_as(state)
    } else {
        run_pending_action(state, action)
    }
}

fn run_pending_action(state: &mut State, action: PendingAction) -> Task<Message> {
    state.pending_after_save = None;
    match action {
        PendingAction::New => {
            reset_to_unsaved_project(state);
            state.settings.close();
            state.library.close();
            state.library.status = None;
            state.notice = Some("New unsaved manuscript - press Ctrl+S or Save to save it".into());
            operation::focus(PROSE_EDITOR_ID)
        }
        PendingAction::OpenPath(path) => {
            let _ = open_project_path(state, path);
            operation::focus(PROSE_EDITOR_ID)
        }
        PendingAction::OpenLibraryIndex(index) => open_library_entry_now(state, index),
        PendingAction::LibraryOpenDialog => {
            state.library.close();
            state.library.status = None;
            pick_open()
        }
        PendingAction::CloseWindow(id) => {
            state.sync_current_view();
            state.flush_autosave();
            iced::window::close(id)
        }
    }
}

/// Switch to a fresh empty unsaved in-memory project without writing any files.
fn reset_to_unsaved_project(state: &mut State) {
    state.sync_current_view();
    state.flush_autosave();

    let mut project = Project::new("Untitled");
    project.settings.plain_text.strip_indent = state.config.strip_indent_in_plain_text;
    let (active_doc_id, body, synopsis) = project
        .documents()
        .next()
        .map(|d| (d.id.clone(), d.body.clone(), d.synopsis.clone()))
        .unwrap_or_default();
    let scrivening = Scrivening::compose_from_project(&project, &ScriveningScope::Manuscript);

    state.title = project.title.clone();
    state.tux_path = None;
    state.autosave = None;
    state.active_doc_id = active_doc_id.clone();
    state.selected_node_id = if active_doc_id.is_empty() {
        None
    } else {
        Some(active_doc_id)
    };
    state.mode = EditorMode::Scene;
    state.scope = ScriveningScope::Manuscript;
    state.scrivening = scrivening;
    state.editor = EditorState::from_text(&body);
    state.synopsis = text_editor::Content::with_text(&synopsis);
    state.words = count_words(&body);
    state.chars = body.chars().count();
    state.save_state = SaveState::Clean;
    state.pending_delete_id = None;
    state.pending_after_save = None;
    state.search_open = false;
    state.replace_open = false;
    state.search_query.clear();
    state.search_hits.clear();
    state.search_index = None;
    state.startup_error = None;

    let mut shared = lock_project(&state.project);
    *shared = project;
}

fn handle_font_file_picked(state: &mut State, picked: Option<PathBuf>) -> Task<Message> {
    let Some(src) = picked else {
        return Task::none();
    };
    match fonts::import_font_file(&src, &state.paths.fonts_dir()) {
        Ok(imported) => {
            state.settings.refresh_font_catalog(&state.paths);
            if let Some(family) = imported.families.first().cloned() {
                state.settings.pick_font_family(&family, &mut state.theme);
            }
            if imported.reused_existing || state.loaded_font_paths.contains(&imported.path) {
                let name = first_or_file_name(&imported.families, &imported.path);
                state.settings.status = Some(if imported.reused_existing {
                    format!("Font already in fonts folder and ready: {name}")
                } else {
                    format!("Font applied (already loaded): {name}")
                });
                return Task::none();
            }

            let label = imported
                .path
                .file_name()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| "font".into());
            let path = imported.path.clone();
            state.loaded_font_paths.push(path.clone());
            state.settings.status = Some(format!("Loading font {label}..."));
            iced::font::load(imported.bytes).map(move |result| Message::FontLoaded {
                path: path.clone(),
                label: label.clone(),
                result,
            })
        }
        Err(err) => {
            state.settings.status = Some(err);
            Task::none()
        }
    }
}

fn first_or_file_name(families: &[String], path: &std::path::Path) -> String {
    families.first().cloned().unwrap_or_else(|| {
        path.file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "font".into())
    })
}

fn handle_font_reload(state: &mut State) -> Task<Message> {
    state.settings.refresh_font_catalog(&state.paths);
    let mut tasks = Vec::new();
    for path in fonts::font_file_paths(&state.paths.fonts_dir()) {
        if state.loaded_font_paths.contains(&path) {
            continue;
        }
        let Ok(bytes) = std::fs::read(&path) else {
            continue;
        };
        let label = path
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "font".into());
        let task_path = path.clone();
        state.loaded_font_paths.push(path);
        tasks.push(
            iced::font::load(bytes).map(move |result| Message::FontLoaded {
                path: task_path.clone(),
                label: label.clone(),
                result,
            }),
        );
    }
    let count = tasks.len();
    state.settings.status = Some(if count == 0 {
        "Font catalog refreshed (all font files in fonts/ are already loaded)".into()
    } else {
        format!("Loading {count} font file(s)...")
    });
    if count == 0 {
        Task::none()
    } else {
        Task::batch(tasks)
    }
}

fn inspector_target(state: &State) -> Option<String> {
    let project = lock_project(&state.project);
    inspector_target_id(
        &project,
        state.selected_node_id.as_deref(),
        &state.active_doc_id,
    )
}

fn anchor_node_id(state: &State) -> Option<String> {
    let project = lock_project(&state.project);
    if let Some(id) = state.selected_node_id.as_deref() {
        if project.node(id).is_some() {
            return Some(id.to_string());
        }
    }
    if project.document(&state.active_doc_id).is_some() {
        Some(state.active_doc_id.clone())
    } else {
        None
    }
}

fn move_selected_node(state: &mut State, op: fn(&mut Project, &str) -> bool) {
    state.sync_current_view();
    let Some(id) = state.selected_node_id.clone() else {
        return;
    };
    let changed = {
        let mut project = lock_project(&state.project);
        op(&mut project, &id)
    };
    if changed {
        state.mark_dirty();
    }
    if state.mode == EditorMode::Scrivenings {
        let offset = state.editor.cursor_offset();
        let active = state.active_doc_id.clone();
        state.rebuild_scrivening(Some(&active), Some(offset));
    }
    state.refresh_counts();
    state.refresh_search_if_open();
}

fn switch_to_scene_mode(state: &mut State) {
    let from_scrivenings = state.mode == EditorMode::Scrivenings;
    let cursor_doc = if from_scrivenings {
        let offset = state.editor.cursor_offset();
        state
            .scrivening
            .scene_at_offset(offset)
            .map(|s| s.doc_id.clone())
    } else {
        None
    };

    let (doc_id, body, synopsis, expanded) = {
        let mut project = lock_project(&state.project);
        let doc_id = cursor_doc
            .filter(|id| project.document(id).is_some())
            .or_else(|| {
                state
                    .selected_node_id
                    .as_deref()
                    .filter(|id| project.document(id).is_some())
                    .map(str::to_string)
            })
            .or_else(|| {
                if project.document(&state.active_doc_id).is_some() {
                    Some(state.active_doc_id.clone())
                } else {
                    None
                }
            })
            .or_else(|| project.documents().next().map(|d| d.id.clone()))
            .unwrap_or_default();
        let expanded = project.expand_ancestors(&doc_id);
        let (body, synopsis) = project
            .document(&doc_id)
            .map(|d| (d.body.clone(), d.synopsis.clone()))
            .unwrap_or_default();
        (doc_id, body, synopsis, expanded)
    };
    if expanded {
        state.mark_dirty();
    }
    state.mode = EditorMode::Scene;
    state.active_doc_id = doc_id.clone();
    state.selected_node_id = if doc_id.is_empty() {
        None
    } else {
        Some(doc_id)
    };
    state.editor = EditorState::from_text(&body);
    state.synopsis = text_editor::Content::with_text(&synopsis);
    state.refresh_counts();
    state.refresh_search_if_open();
}

fn switch_to_scrivenings_mode(state: &mut State, new_scope: Option<ScriveningScope>) {
    let scope = match new_scope {
        Some(s) => s,
        None => state.scope.clone(),
    };
    let (scope, scriv, preferred_doc) = {
        let project = lock_project(&state.project);
        let scope = normalized_scrivening_scope(&project, &scope);
        let scriv = Scrivening::compose_from_project(&project, &scope);
        let preferred = if scriv.span_for_doc(&state.active_doc_id).is_some() {
            Some(state.active_doc_id.clone())
        } else {
            scriv.spans.first().map(|s| s.doc_id.clone())
        };
        (scope, scriv, preferred)
    };
    state.mode = EditorMode::Scrivenings;
    state.scope = scope;
    state.scrivening = scriv;
    if let Some(doc_id) = &preferred_doc {
        state.active_doc_id = doc_id.clone();
    }
    state.rebuild_scrivening(preferred_doc.as_deref(), Some(0));
    state.refresh_counts();
    state.refresh_search_if_open();
}

fn open_search(state: &mut State) -> Task<Message> {
    state.search_open = true;
    state.refresh_search();
    if !state.search_hits.is_empty() {
        let idx = state.search_index.unwrap_or(0);
        jump_to_hit(state, idx);
    }
    operation::focus(SEARCH_INPUT_ID)
}

fn jump_to_hit(state: &mut State, index: usize) {
    state.sync_current_view();
    state.refresh_search();
    if state.search_hits.is_empty() {
        state.search_index = None;
        return;
    }
    let index = index.min(state.search_hits.len() - 1);
    state.search_index = Some(index);
    let hit = state.search_hits[index].clone();

    let (body, synopsis, expanded) = {
        let mut project = lock_project(&state.project);
        let expanded = project.expand_ancestors(&hit.doc_id);
        let data = project
            .document(&hit.doc_id)
            .map(|d| (d.body.clone(), d.synopsis.clone()))
            .unwrap_or_default();
        (data.0, data.1, expanded)
    };
    if expanded {
        state.mark_dirty();
    }
    state.selected_node_id = Some(hit.doc_id.clone());
    state.active_doc_id = hit.doc_id.clone();
    state.synopsis = text_editor::Content::with_text(&synopsis);

    match state.mode {
        EditorMode::Scene => {
            if state.editor.text() != body {
                state.editor = EditorState::from_text(&body);
            }
            let s = byte_offset_to_position(&body, hit.start.min(body.len()));
            let e = byte_offset_to_position(&body, hit.end.min(body.len()));
            state.editor.select_range(editor_pos(s), editor_pos(e));
        }
        EditorMode::Scrivenings => {
            if state.scrivening.span_for_doc(&hit.doc_id).is_none() {
                state.scope = ScriveningScope::Manuscript;
                state.rebuild_scrivening(Some(&hit.doc_id), None);
            }
            let range = state
                .scrivening
                .span_for_doc(&hit.doc_id)
                .map(|span| (span.start, span.end));
            if let Some((span_start, span_end)) = range {
                let start = (span_start + hit.start).min(span_end);
                let end = (span_start + hit.end).min(span_end);
                let text = &state.scrivening.text;
                let s = byte_offset_to_position(text, start);
                let e = byte_offset_to_position(text, end);
                state.editor.select_range(editor_pos(s), editor_pos(e));
            }
        }
    }
    state.refresh_counts();
}

fn current_match_range(state: &State) -> Option<(usize, usize)> {
    if !state.search_open || state.search_query.is_empty() {
        return None;
    }
    let idx = state.search_index?;
    let hit = state.search_hits.get(idx)?;
    match state.mode {
        EditorMode::Scene => {
            if hit.doc_id == state.active_doc_id {
                Some((hit.start, hit.end))
            } else {
                None
            }
        }
        EditorMode::Scrivenings => {
            let span = state.scrivening.span_for_doc(&hit.doc_id)?;
            Some((span.start + hit.start, (span.start + hit.end).min(span.end)))
        }
    }
}

fn pick_open() -> Task<Message> {
    Task::perform(
        async {
            rfd::FileDialog::new()
                .add_filter("Tuxcriba manuscript", &["tux"])
                .pick_file()
        },
        Message::OpenPicked,
    )
}

fn pick_save_as(state: &State) -> Task<Message> {
    let dir = state
        .tux_path
        .as_ref()
        .and_then(|p| p.parent())
        .map(|p| p.to_path_buf())
        .unwrap_or_else(|| state.paths.root().to_path_buf());
    let file_name = format!("{}.tux", sanitize_name(&state.title));
    Task::perform(
        async move {
            rfd::FileDialog::new()
                .add_filter("Tuxcriba manuscript", &["tux"])
                .set_directory(dir)
                .set_file_name(file_name)
                .save_file()
        },
        Message::SaveAsPicked,
    )
}

/// Map a key press to a custom editing message for smart typing/undo/save,
/// falling back to `text_editor`'s default bindings for everything else.
pub(crate) fn key_binding(
    press: text_editor::KeyPress,
    indent: &str,
) -> Option<text_editor::Binding<Message>> {
    if press.modifiers.command() && !press.modifiers.alt() {
        match press.key.to_latin(press.physical_key) {
            Some('z') if press.modifiers.shift() => {
                return Some(text_editor::Binding::Custom(Message::Redo));
            }
            Some('z') => return Some(text_editor::Binding::Custom(Message::Undo)),
            Some('y') if !press.modifiers.shift() => {
                return Some(text_editor::Binding::Custom(Message::Redo));
            }
            Some('s') => return Some(text_editor::Binding::Custom(Message::Save)),
            Some('o') => return Some(text_editor::Binding::Custom(Message::Open)),
            Some('n') => return Some(text_editor::Binding::Custom(Message::New)),
            Some('f') if !press.modifiers.shift() => {
                return Some(text_editor::Binding::Custom(Message::OpenSearch));
            }
            // Handled once by global_key_event (also return None so text_editor
            // never inserts '=' / '+' / '-' / '0' on Ctrl combos).
            Some('h') if !press.modifiers.shift() => return None,
            Some('=') | Some('+') => return None,
            Some('-') | Some('0') if !press.modifiers.shift() => return None,
            _ => {}
        }
    }

    if !press.modifiers.command()
        && !press.modifiers.alt()
        && (press.key == Key::Named(key::Named::Tab)
            || press.modified_key == Key::Named(key::Named::Tab))
    {
        return Some(text_editor::Binding::Custom(if press.modifiers.shift() {
            Message::OutdentTab
        } else {
            Message::IndentTab
        }));
    }

    let default = text_editor::Binding::<Message>::from_key_press(press.clone())?;
    if press.modifiers.command() || press.modifiers.alt() {
        return Some(default);
    }

    match default {
        text_editor::Binding::Insert(c) => Some(text_editor::Binding::Custom(Message::Typed(c))),
        text_editor::Binding::Enter => Some(text_editor::Binding::Custom(Message::SmartEnter)),
        text_editor::Binding::Backspace if !indent.is_empty() => {
            Some(text_editor::Binding::Custom(Message::SmartBackspace))
        }
        other => Some(other),
    }
}

/// Key bindings for metadata fields (synopsis): no smart typography or undo
/// overrides, but global search/save shortcuts still work while focused.
pub(crate) fn panel_key_binding(
    press: text_editor::KeyPress,
) -> Option<text_editor::Binding<Message>> {
    if press.modifiers.command() && !press.modifiers.alt() {
        match press.key.to_latin(press.physical_key) {
            Some('f') if !press.modifiers.shift() => {
                return Some(text_editor::Binding::Custom(Message::OpenSearch));
            }
            Some('s') => return Some(text_editor::Binding::Custom(Message::Save)),
            _ => {}
        }
    }
    text_editor::Binding::from_key_press(press)
}

fn save_label(state: &SaveState, has_path: bool) -> String {
    if !has_path {
        return "Not saved yet".into();
    }
    match state {
        SaveState::Clean => "Saved".into(),
        SaveState::Dirty => "Unsaved edits".into(),
        SaveState::Saving => "Saving...".into(),
        SaveState::Saved(id) => format!("Saved {}", &id[..id.len().min(19)]),
        SaveState::Error(error) => format!("Save error: {error}"),
    }
}

fn view(state: &State) -> Element<'_, Message> {
    let theme = &state.theme;
    let colors = theme.colors.clone();
    let pad = theme.ui.padding;
    let font_size = theme.typography.font_size;
    let ui_size = theme.typography.ui_font_size;
    let ui_font = font_from_family(&theme.typography.ui_font_family);
    let prose_font = font_from_family(&theme.typography.font_family);
    let indent = theme.typography.first_line_indent.clone();
    let column_width =
        (font_size * 0.55 * theme.typography.text_width_chars as f32).clamp(420.0, 1400.0);

    let binder_visible = state.show_binder && !state.focus_mode;
    let inspector_visible = state.show_inspector && !state.focus_mode;
    let mut toolbar_items: Vec<Element<'_, Message>> = vec![
        panels::toolbar_button("New", Some(Message::New), theme, ui_font, ui_size),
        panels::toolbar_button(
            "Library",
            Some(Message::ToggleLibrary),
            theme,
            ui_font,
            ui_size,
        ),
        panels::toolbar_button("Open...", Some(Message::Open), theme, ui_font, ui_size),
        panels::toolbar_button("Save As...", Some(Message::SaveAs), theme, ui_font, ui_size),
        panels::toolbar_button("Save", Some(Message::Save), theme, ui_font, ui_size),
        panels::toolbar_button(
            "Undo",
            state.editor.can_undo().then_some(Message::Undo),
            theme,
            ui_font,
            ui_size,
        ),
        panels::toolbar_button(
            "Redo",
            state.editor.can_redo().then_some(Message::Redo),
            theme,
            ui_font,
            ui_size,
        ),
        panels::styled_toolbar_button(
            "Scene",
            Some(Message::SetEditorMode(EditorMode::Scene)),
            state.mode == EditorMode::Scene,
            theme,
            ui_font,
            ui_size,
        ),
        panels::styled_toolbar_button(
            "Scrivenings",
            Some(Message::SetEditorMode(EditorMode::Scrivenings)),
            state.mode == EditorMode::Scrivenings,
            theme,
            ui_font,
            ui_size,
        ),
        panels::styled_toolbar_button(
            "Binder",
            Some(Message::ToggleBinder),
            binder_visible,
            theme,
            ui_font,
            ui_size,
        ),
        panels::styled_toolbar_button(
            "Find",
            Some(Message::ToggleSearch),
            state.search_open,
            theme,
            ui_font,
            ui_size,
        ),
        panels::styled_toolbar_button(
            "Replace",
            Some(Message::OpenReplace),
            state.search_open && state.replace_open,
            theme,
            ui_font,
            ui_size,
        ),
        panels::styled_toolbar_button(
            "Info",
            Some(Message::ToggleInspector),
            inspector_visible,
            theme,
            ui_font,
            ui_size,
        ),
        panels::styled_toolbar_button(
            "Focus",
            Some(Message::ToggleFocusMode),
            state.focus_mode,
            theme,
            ui_font,
            ui_size,
        ),
        panels::styled_toolbar_button(
            "Settings",
            Some(Message::ToggleSettings),
            state.settings.open,
            theme,
            ui_font,
            ui_size,
        ),
        container(text("")).width(Fill).into(),
    ];
    let toolbar = container(
        row(std::mem::take(&mut toolbar_items))
            .spacing(6)
            .align_y(Center),
    )
    .width(Fill)
    .padding([8.0, pad])
    .style(surface_container(colors.surface, colors.border, 0.0));

    let modal_open = state.settings.open || state.library.open;
    let prose_base = text_editor(state.editor.content())
        .id(PROSE_EDITOR_ID)
        .placeholder("Begin writing...")
        .font(prose_font)
        .size(font_size)
        .line_height(LineHeight::Relative(theme.typography.line_height))
        .wrapping(Wrapping::Word)
        .padding([pad * 1.5, pad])
        .height(Fill)
        .on_action(Message::Edit)
        .key_binding(move |press| {
            if modal_open {
                None
            } else {
                key_binding(press, &indent)
            }
        })
        .style(editor_style(theme));

    // Always use the SearchHighlighter (with an empty query when search is closed
    // or has no text) so the prose `text_editor` `State` type never changes:
    // switching between default highlighter and SearchHighlighter would recreate
    // widget state and reset focus, selection, and scroll position.
    let highlight_query = if state.search_open {
        state.search_query.as_str()
    } else {
        ""
    };
    let highlight_current = if state.search_open {
        current_match_range(state)
    } else {
        None
    };
    let editor_text = state.editor.text();
    let settings = SearchHighlightSettings::new(
        &editor_text,
        highlight_query,
        state.case_sensitive,
        highlight_current,
        focus_active_range(state),
        theme,
        prose_font,
    );
    let prose: Element<'_, Message> = prose_base
        .highlight_with::<SearchHighlighter>(settings, format_match)
        .into();

    let editor_box = container(prose)
        .width(Fill)
        .max_width(column_width)
        .height(Fill)
        .style(surface_container(
            colors.editor_background,
            colors.border,
            0.0,
        ));

    let editor_area = container(editor_box)
        .width(Fill)
        .height(Fill)
        .center_x(Fill)
        .style(surface_container(colors.background, colors.border, 0.0));

    let mut center_children: Vec<Element<'_, Message>> = Vec::new();
    if state.mode == EditorMode::Scrivenings && !state.focus_mode {
        let folder_scopes: Vec<(String, String)> = {
            let project = lock_project(&state.project);
            collect_folder_scopes(&project)
                .into_iter()
                .filter(|(id, _)| {
                    !project
                        .documents_in_scope(&ScriveningScope::Folder(id.clone()))
                        .is_empty()
                })
                .collect()
        };
        let mut scope_row_items: Vec<Element<'_, Message>> = vec![
            text("Scope:")
                .font(ui_font)
                .size(ui_size - 1.0)
                .style(text_color(colors.muted_text))
                .into(),
            panels::styled_toolbar_button(
                "Manuscript",
                Some(Message::SetScriveningScope(ScriveningScope::Manuscript)),
                state.scope == ScriveningScope::Manuscript,
                theme,
                ui_font,
                ui_size - 1.0,
            ),
        ];
        for (fid, title) in folder_scopes {
            let short = if title.chars().count() > 18 {
                let mut s: String = title.chars().take(17).collect();
                s.push_str("...");
                s
            } else {
                title
            };
            scope_row_items.push(panels::styled_toolbar_button(
                short,
                Some(Message::SetScriveningScope(ScriveningScope::Folder(
                    fid.clone(),
                ))),
                state.scope == ScriveningScope::Folder(fid),
                theme,
                ui_font,
                ui_size - 1.0,
            ));
        }
        center_children.push(
            container(row(scope_row_items).spacing(6).align_y(Center))
                .width(Fill)
                .padding([4.0, pad])
                .style(surface_container(colors.surface, colors.border, 0.0))
                .into(),
        );
    } else {
        center_children.push(Space::new().into());
    }
    // Keep `editor_area` at a fixed child index so mode switches never recreate
    // the prose editor's widget state (`Tree` children are diffed by index).
    center_children.push(editor_area.into());

    let mut main_items: Vec<Element<'_, Message>> = Vec::new();
    if binder_visible {
        main_items.push(panels::binder_view(state));
    } else {
        main_items.push(Space::new().into());
    }
    main_items.push(column(center_children).width(Fill).height(Fill).into());
    if inspector_visible {
        main_items.push(panels::inspector_view(state));
    } else {
        main_items.push(Space::new().into());
    }
    let main_row = row(main_items).width(Fill).height(Fill);

    // Optional overlays (search panel, notice banner) occupy fixed slots with
    // `Space` placeholders when hidden. Without fixed slots, opening search or
    // showing/clearing a notice shifts `main_row` to another child index,
    // recreating its widget `Tree` and dropping editor/input focus.
    // NOTE: leave placeholder `Space` sizing as `Shrink` (`Space::new()`):
    // `Column`/`Row` `push` skips children whose `size_hint` is `Fixed(0.0)`,
    // whereas default `Shrink` is kept in the `Tree` and lays out at 0x0.
    let mut body_children: Vec<Element<'_, Message>> = Vec::new();
    body_children.push(toolbar.into());
    if state.search_open {
        body_children.push(panels::search_panel(state));
    } else {
        body_children.push(Space::new().into());
    }
    if let Some(notice) = &state.notice {
        body_children.push(
            container(
                text(notice.clone())
                    .font(ui_font)
                    .size(ui_size)
                    .style(text_color(colors.warning)),
            )
            .width(Fill)
            .padding([4.0, pad])
            .style(surface_container(colors.surface, colors.border, 0.0))
            .into(),
        );
    } else {
        body_children.push(Space::new().into());
    }
    body_children.push(main_row.into());

    if theme.ui.show_status_bar {
        let status_content: Element<'_, Message> = if let Some(error) = &state.startup_error {
            text(format!("Startup error: {error}"))
                .font(ui_font)
                .size(ui_size)
                .style(text_color(colors.status_text))
                .into()
        } else {
            let left = format!(
                "{} words  -  {} chars  -  {}",
                state.words,
                state.chars,
                save_label(&state.save_state, state.tux_path.is_some())
            );
            let context = match state.mode {
                EditorMode::Scene => {
                    let project = lock_project(&state.project);
                    let title = project
                        .document(&state.active_doc_id)
                        .map(|d| display_title(&d.title))
                        .unwrap_or_else(|| "Manuscript".to_string());
                    title
                }
                EditorMode::Scrivenings => {
                    let cursor = state.editor.content().cursor().position;
                    let offset = position_to_byte_offset(
                        &state.scrivening.text,
                        TextPosition {
                            line: cursor.line,
                            column: cursor.column,
                        },
                    );
                    let doc_id = state
                        .scrivening
                        .scene_at_offset(offset)
                        .map(|s| s.doc_id.clone());
                    let project = lock_project(&state.project);
                    let title = doc_id
                        .as_deref()
                        .and_then(|id| project.document(id))
                        .map(|d| display_title(&d.title))
                        .unwrap_or_else(|| "Scene".to_string());
                    format!("Scrivenings - {title}")
                }
            };
            let right = format!(
                "{context}   -   Theme: {}{}",
                theme.name,
                if state.focus_mode { "   -   Focus" } else { "" }
            );
            row![
                text(left)
                    .font(ui_font)
                    .size(ui_size)
                    .style(text_color(colors.status_text)),
                text("").width(Fill),
                text(right)
                    .font(ui_font)
                    .size(ui_size)
                    .style(text_color(colors.status_text)),
            ]
            .align_y(Center)
            .into()
        };

        body_children.push(
            container(status_content)
                .width(Fill)
                .padding([6.0, pad])
                .style(surface_container(colors.status_bar, colors.border, 0.0))
                .into(),
        );
    }

    let base_root = container(column(body_children).width(Fill).height(Fill))
        .width(Fill)
        .height(Fill)
        .style(surface_container(colors.background, colors.background, 0.0));

    Stack::new()
        .width(Fill)
        .height(Fill)
        .push_under(base_root)
        .push(settings_view::settings_overlay(state))
        .push(library_view::library_overlay(state))
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use iced::keyboard::{key, Location, Modifiers};
    use tuxcriba_storage::TwinStatus;

    fn press(
        key: Key,
        modified_key: Key,
        text: Option<&str>,
        modifiers: Modifiers,
    ) -> text_editor::KeyPress {
        text_editor::KeyPress {
            key,
            modified_key,
            physical_key: key::Physical::Unidentified(key::NativeCode::Unidentified),
            modifiers,
            text: text.map(str::to_string).map(Into::into),
            status: text_editor::Status::Focused { is_hovered: false },
        }
    }

    fn global_key(key: Key, modifiers: Modifiers) -> Event {
        Event::Keyboard(iced::keyboard::Event::KeyPressed {
            key: key.clone(),
            modified_key: key,
            physical_key: key::Physical::Code(key::Code::KeyF),
            location: Location::Standard,
            modifiers,
            text: None,
            repeat: false,
        })
    }

    fn test_workspace(label: &str) -> (std::path::PathBuf, Paths) {
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let root = std::env::temp_dir().join(format!(
            "tuxcriba-ui-{label}-{}-{unique}",
            std::process::id()
        ));
        let paths = Paths::custom(&root);
        paths.ensure_dirs().unwrap();
        let config = AppConfig {
            // Disable timer-driven autosave so tests prove explicit flushing works.
            autosave_seconds: 3600,
            ..AppConfig::default()
        };
        config.save(&paths.config_file()).unwrap();
        (root, paths)
    }

    fn type_str(state: &mut State, s: &str) {
        for c in s.chars() {
            let _ = update(state, Message::Typed(c));
        }
    }

    fn active_body(state: &State) -> String {
        let project = lock_project(&state.project);
        project
            .document(&state.active_doc_id)
            .map(|d| d.body.clone())
            .unwrap_or_default()
    }

    fn doc_body(state: &State, id: &str) -> String {
        let project = lock_project(&state.project);
        project
            .document(id)
            .map(|d| d.body.clone())
            .unwrap_or_default()
    }

    fn all_bodies(state: &State) -> Vec<(String, String)> {
        let project = lock_project(&state.project);
        project
            .documents()
            .map(|d| (d.id.clone(), d.body.clone()))
            .collect()
    }

    fn selected_bytes(state: &State) -> Option<(usize, usize, String)> {
        let cursor = state.editor.content().cursor();
        let text = state.editor.text();
        let head = position_to_byte_offset(
            &text,
            TextPosition {
                line: cursor.position.line,
                column: cursor.position.column,
            },
        );
        let anchor = cursor.selection.map(|sel| {
            position_to_byte_offset(
                &text,
                TextPosition {
                    line: sel.line,
                    column: sel.column,
                },
            )
        })?;
        let lo = head.min(anchor);
        let hi = head.max(anchor);
        Some((lo, hi, text[lo..hi].to_string()))
    }

    fn shutdown(state: &mut State) {
        state.sync_current_view();
        state.flush_autosave();
    }

    #[test]
    fn close_request_flushes_unsaved_edits_to_tux_and_txt() {
        let (root, paths) = test_workspace("close");
        let mut state = init_state(paths.clone(), None).unwrap();
        assert!(state.autosave.is_none());
        assert!(state.tux_path.is_none());

        // Unsaved in-memory text prompts Save As on close; cancel keeps it open.
        type_str(&mut state, "Unsaved close draft");
        let win_id = iced::window::Id::unique();
        let _ = update(&mut state, Message::CloseRequested(win_id));
        assert!(state.pending_after_save.is_some());
        assert_eq!(state.editor.text(), "Unsaved close draft");
        let _ = update(&mut state, Message::SaveAsPicked(None));
        assert!(state.pending_after_save.is_none());
        assert_eq!(state.editor.text(), "Unsaved close draft");
        assert!(state.tux_path.is_none());
        assert!(!root.join("Untitled.tux").exists());

        // Once saved (pathed), silent flush-on-close applies.
        let tux = root.join("Untitled.tux");
        let _ = update(&mut state, Message::SaveAsPicked(Some(tux.clone())));
        assert!(state.autosave.is_some());
        type_str(&mut state, " Close flush --");
        assert_eq!(
            state.editor.text(),
            "Unsaved close draft Close flush \u{2014}"
        );

        let _ = update(&mut state, Message::CloseRequested(win_id));
        assert!(state.autosave.is_none());

        let txt = std::fs::read_to_string(root.join("Untitled.txt")).unwrap();
        assert!(txt.contains("Close flush \u{2014}"), "txt was: {txt:?}");
        let (loaded, report) = tuxcriba_storage::load_project(&tux).unwrap();
        assert_eq!(loaded.documents().next().unwrap().body, state.editor.text());
        assert_eq!(report.twin_status, tuxcriba_storage::TwinStatus::Match);
        shutdown(&mut state);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn reopening_current_file_preserves_newer_unsaved_edits() {
        let (root, paths) = test_workspace("reopen");
        let mut state = init_state(paths, None).unwrap();
        let tux_path = root.join("Untitled.tux");
        let _ = update(&mut state, Message::SaveAsPicked(Some(tux_path.clone())));
        assert!(state.tux_path.is_some() && state.autosave.is_some());

        type_str(&mut state, "Keep this paragraph");
        let _ = update(&mut state, Message::OpenPicked(Some(tux_path)));

        assert_eq!(state.editor.text(), "Keep this paragraph");
        assert!(state.autosave.is_some());
        shutdown(&mut state);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn failed_open_keeps_autosave_running_for_current_file() {
        let (root, paths) = test_workspace("failed-open");
        let mut state = init_state(paths, None).unwrap();
        let tux_path = root.join("Untitled.tux");
        let _ = update(&mut state, Message::SaveAsPicked(Some(tux_path)));
        type_str(&mut state, "Still here");

        let missing = root.join("does-not-exist.tux");
        let _ = update(&mut state, Message::OpenPicked(Some(missing.clone())));

        assert_eq!(state.editor.text(), "Still here");
        assert!(state.autosave.is_some());
        assert!(state.notice.is_some());
        assert!(!missing.exists());
        shutdown(&mut state);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn key_bindings_intercept_typing_enter_and_shortcuts() {
        let none = Modifiers::default();
        assert_eq!(
            key_binding(
                press(
                    Key::Character("a".into()),
                    Key::Character("a".into()),
                    Some("a"),
                    none
                ),
                "\t",
            ),
            Some(text_editor::Binding::Custom(Message::Typed('a')))
        );
        assert_eq!(
            key_binding(
                press(
                    Key::Named(key::Named::Enter),
                    Key::Named(key::Named::Enter),
                    Some("\n"),
                    none
                ),
                "\t",
            ),
            Some(text_editor::Binding::Custom(Message::SmartEnter))
        );
        assert_eq!(
            key_binding(
                press(
                    Key::Named(key::Named::Backspace),
                    Key::Named(key::Named::Backspace),
                    Some("\u{8}"),
                    none
                ),
                "\t",
            ),
            Some(text_editor::Binding::Custom(Message::SmartBackspace))
        );
        assert_eq!(
            key_binding(
                press(
                    Key::Named(key::Named::Backspace),
                    Key::Named(key::Named::Backspace),
                    Some("\u{8}"),
                    none
                ),
                "",
            ),
            Some(text_editor::Binding::Backspace)
        );

        let command = Modifiers::COMMAND;
        assert_eq!(
            key_binding(
                press(
                    Key::Character("z".into()),
                    Key::Character("z".into()),
                    None,
                    command
                ),
                "\t",
            ),
            Some(text_editor::Binding::Custom(Message::Undo))
        );
        assert_eq!(
            key_binding(
                press(
                    Key::Character("s".into()),
                    Key::Character("s".into()),
                    None,
                    command
                ),
                "\t",
            ),
            Some(text_editor::Binding::Custom(Message::Save))
        );
        assert_eq!(
            key_binding(
                press(
                    Key::Character("f".into()),
                    Key::Character("f".into()),
                    None,
                    command
                ),
                "\t",
            ),
            Some(text_editor::Binding::Custom(Message::OpenSearch))
        );
        // Command+C / Command+V keep native clipboard bindings.
        assert_eq!(
            key_binding(
                press(
                    Key::Character("c".into()),
                    Key::Character("c".into()),
                    Some("\u{3}"),
                    command
                ),
                "\t",
            ),
            Some(text_editor::Binding::Copy)
        );

        // Tab / Shift+Tab map to indent / outdent custom messages.
        assert_eq!(
            key_binding(
                press(
                    Key::Named(key::Named::Tab),
                    Key::Named(key::Named::Tab),
                    None,
                    none
                ),
                "\t",
            ),
            Some(text_editor::Binding::Custom(Message::IndentTab))
        );
        assert_eq!(
            key_binding(
                press(
                    Key::Named(key::Named::Tab),
                    Key::Named(key::Named::Tab),
                    None,
                    Modifiers::SHIFT
                ),
                "\t",
            ),
            Some(text_editor::Binding::Custom(Message::OutdentTab))
        );

        // Ctrl+H and zoom chords are handled once by global_key_event, so
        // key_binding returns None (text_editor never inserts '=' or '-').
        for (k, m) in [
            (Key::Character("h".into()), command),
            (Key::Character("=".into()), command),
            (Key::Character("+".into()), command | Modifiers::SHIFT),
            (Key::Character("-".into()), command),
            (Key::Character("0".into()), command),
        ] {
            assert_eq!(
                key_binding(press(k.clone(), k, None, m), "\t"),
                None,
                "key_binding must return None for zoom/replace chord"
            );
        }

        let win = iced::window::Id::unique();
        for status in [iced::event::Status::Ignored, iced::event::Status::Captured] {
            assert_eq!(
                global_key_event(global_key(Key::Character("h".into()), command), status, win,),
                Some(Message::OpenReplace)
            );
            for (ch, code, mods, expected) in [
                ("=", key::Code::Equal, command, Message::ZoomIn),
                ("=", key::Code::NumpadAdd, command, Message::ZoomIn),
                (
                    "+",
                    key::Code::Equal,
                    command | Modifiers::SHIFT,
                    Message::ZoomIn,
                ),
                ("-", key::Code::Minus, command, Message::ZoomOut),
                ("0", key::Code::Digit0, command, Message::ZoomReset),
                ("0", key::Code::Numpad0, command, Message::ZoomReset),
            ] {
                let ev = Event::Keyboard(iced::keyboard::Event::KeyPressed {
                    key: Key::Character(ch.into()),
                    modified_key: Key::Character(ch.into()),
                    physical_key: key::Physical::Code(code),
                    location: Location::Standard,
                    modifiers: mods,
                    text: None,
                    repeat: false,
                });
                assert_eq!(
                    global_key_event(ev, status, win),
                    Some(expected),
                    "zoom chord {ch} ({code:?}) status {status:?}"
                );
            }
        }
        // AltGr / Ctrl+Alt combos and unmodified keys never trigger zoom.
        for mods in [command | Modifiers::ALT, Modifiers::empty()] {
            assert_eq!(
                global_key_event(
                    global_key(Key::Character("=".into()), mods),
                    iced::event::Status::Ignored,
                    win,
                ),
                None
            );
        }
    }

    #[test]
    fn scene_switch_syncs_prose_and_loads_synopsis() {
        let (root, paths) = test_workspace("scene-switch");
        let mut state = init_state(paths, None).unwrap();
        let a_id = state.active_doc_id.clone();
        type_str(&mut state, "First scene prose");
        assert_eq!(active_body(&state), "First scene prose");

        let _ = update(&mut state, Message::NewScene);
        let b_id = state.active_doc_id.clone();
        assert_ne!(a_id, b_id);
        assert_eq!(state.editor.text(), "");
        assert_eq!(doc_body(&state, &a_id), "First scene prose");

        type_str(&mut state, "Second --");
        assert_eq!(state.editor.text(), "Second —");

        let _ = update(
            &mut state,
            Message::SynopsisEdited(text_editor::Action::Edit(text_editor::Edit::Insert('B'))),
        );
        assert_eq!(state.synopsis.text(), "B");

        let _ = update(&mut state, Message::SelectNode(a_id.clone()));
        assert_eq!(state.active_doc_id, a_id);
        assert_eq!(state.editor.text(), "First scene prose");
        assert_eq!(state.synopsis.text(), "");
        assert_eq!(doc_body(&state, &b_id), "Second —");

        let _ = update(&mut state, Message::SelectNode(b_id.clone()));
        assert_eq!(state.editor.text(), "Second —");
        assert_eq!(state.synopsis.text(), "B");

        shutdown(&mut state);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn binder_metadata_and_save_persist_twins() {
        let (root, paths) = test_workspace("binder-meta");
        let mut state = init_state(paths, None).unwrap();

        let _ = update(&mut state, Message::NewFolder);
        let folder_id = state.selected_node_id.clone().unwrap();
        assert!(lock_project(&state.project).is_folder(&folder_id));
        let _ = update(&mut state, Message::RenameNodeTitle("Part One".into()));

        let _ = update(&mut state, Message::NewScene);
        let scene_id = state.active_doc_id.clone();
        {
            let project = lock_project(&state.project);
            assert_eq!(
                project.parent_folder_id(&scene_id).flatten(),
                Some(folder_id.as_str())
            );
        }

        type_str(&mut state, "Prose stays untouched.");
        let _ = update(&mut state, Message::RenameNodeTitle("Opening".into()));
        let _ = update(&mut state, Message::NodeStatusChanged("Revised".into()));
        let _ = update(&mut state, Message::NodeLabelChanged("Chapter 1".into()));
        for c in "A synopsis".chars() {
            let _ = update(
                &mut state,
                Message::SynopsisEdited(text_editor::Action::Edit(text_editor::Edit::Insert(c))),
            );
        }
        assert_eq!(state.editor.text(), "Prose stays untouched.");

        // No-op metadata edits must not dirty the project.
        let _ = update(
            &mut state,
            Message::SaveAsPicked(Some(root.join("Untitled.tux"))),
        );
        assert_eq!(
            state.tux_path.as_deref(),
            Some(root.join("Untitled.tux").as_path())
        );
        let _ = update(&mut state, Message::Save);
        assert!(matches!(state.save_state, SaveState::Saved(_)));
        let save_state_before = state.save_state.clone();
        let modified_before = lock_project(&state.project).modified.clone();
        let _ = update(&mut state, Message::NodeStatusChanged("Revised".into()));
        assert_eq!(state.save_state, save_state_before);
        assert_eq!(lock_project(&state.project).modified, modified_before);

        // Tree operations keep a valid project.
        let _ = update(&mut state, Message::ToggleNodeCollapsed(folder_id.clone()));
        {
            let project = lock_project(&state.project);
            assert!(project
                .node(&folder_id)
                .and_then(|n| match n {
                    BinderNode::Folder(f) => Some(f.collapsed),
                    _ => None,
                })
                .unwrap_or(false));
        }
        let _ = update(&mut state, Message::NewScene);
        let extra_scene = state.active_doc_id.clone();
        let _ = update(&mut state, Message::OutdentNode);
        assert!(lock_project(&state.project).validate().is_ok());
        let _ = update(&mut state, Message::IndentNode);
        assert!(lock_project(&state.project).validate().is_ok());
        let _ = update(&mut state, Message::MoveNodeUp);
        assert!(lock_project(&state.project).validate().is_ok());
        let _ = update(&mut state, Message::MoveNodeDown);
        assert!(lock_project(&state.project).validate().is_ok());
        assert!(lock_project(&state.project).node(&extra_scene).is_some());

        let _ = update(&mut state, Message::Save);
        let tux = root.join("Untitled.tux");
        assert!(tux.is_file() && root.join("Untitled.txt").is_file());
        let (loaded, report) = load_project(&tux).unwrap();
        assert_eq!(report.twin_status, TwinStatus::Match);
        assert!(loaded.validate().is_ok());
        assert_eq!(
            loaded
                .node(&folder_id)
                .map(|n| n.title().to_string())
                .unwrap(),
            "Part One"
        );
        let doc = loaded.document(&scene_id).unwrap();
        assert_eq!(doc.title, "Opening");
        assert_eq!(doc.status, "Revised");
        assert_eq!(doc.label, "Chapter 1");
        assert_eq!(doc.synopsis, "A synopsis");
        assert_eq!(doc.body, "Prose stays untouched.");

        shutdown(&mut state);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn scrivenings_clean_edits_and_protected_separators() {
        let (root, paths) = test_workspace("scrivenings");
        let mut state = init_state(paths, None).unwrap();
        let a_id = state.active_doc_id.clone();
        type_str(&mut state, "Alpha line");

        let _ = update(&mut state, Message::NewScene);
        let b_id = state.active_doc_id.clone();
        type_str(&mut state, "Beta line");

        let _ = update(&mut state, Message::NewScene);
        let c_id = state.active_doc_id.clone();
        type_str(&mut state, "Gamma line");

        let _ = update(&mut state, Message::SetEditorMode(EditorMode::Scrivenings));
        assert_eq!(state.mode, EditorMode::Scrivenings);
        assert_eq!(state.scrivening.text, state.editor.text());
        assert!(state
            .scrivening
            .text
            .contains("Alpha line\n\n***\n\nBeta line"));

        // Clicking a scene in Scrivenings keeps scrivenings mode and moves caret.
        let _ = update(&mut state, Message::SelectNode(b_id.clone()));
        assert_eq!(state.mode, EditorMode::Scrivenings);
        assert_eq!(state.active_doc_id, b_id);

        // Clean smart-typography edit updates only scene B.
        type_str(&mut state, "--");
        assert_eq!(doc_body(&state, &b_id), "—Beta line");
        assert_eq!(doc_body(&state, &a_id), "Alpha line");
        assert_eq!(doc_body(&state, &c_id), "Gamma line");
        assert_eq!(state.scrivening.text, state.editor.text());

        // Undo / redo propagate to project bodies ("--" is two typed keystrokes:
        // "-" then smart transform to "—", so two undo steps revert both).
        let _ = update(&mut state, Message::Undo);
        assert_eq!(doc_body(&state, &b_id), "-Beta line");
        assert_eq!(state.scrivening.text, state.editor.text());
        let _ = update(&mut state, Message::Undo);
        assert_eq!(doc_body(&state, &b_id), "Beta line");
        assert_eq!(state.scrivening.text, state.editor.text());
        let _ = update(&mut state, Message::Redo);
        assert_eq!(doc_body(&state, &b_id), "-Beta line");
        let _ = update(&mut state, Message::Redo);
        assert_eq!(doc_body(&state, &b_id), "—Beta line");

        // Enter with indent at end of scene B stays in scene B.
        let b_span_end = state.scrivening.span_for_doc(&b_id).unwrap().end;
        let b_pos = byte_offset_to_position(&state.scrivening.text, b_span_end);
        state.editor.move_caret(editor_pos(b_pos));
        let _ = update(&mut state, Message::SmartEnter);
        let b_after = doc_body(&state, &b_id);
        assert!(b_after.starts_with("—Beta line\n"), "b_after: {b_after:?}");
        assert!(
            b_after.len() > "—Beta line\n".len(),
            "indent added: {b_after:?}"
        );
        assert_eq!(doc_body(&state, &a_id), "Alpha line");
        assert_eq!(state.scrivening.text, state.editor.text());

        // Rejected separator edit: caret inside the "***" marker, press Backspace.
        let before_bodies = all_bodies(&state);
        let before_editor = state.editor.text();
        let sep0_start = state.scrivening.spans[0].end;
        let star_pos = byte_offset_to_position(&state.scrivening.text, sep0_start + 3);
        state.editor.move_caret(editor_pos(star_pos));
        let _ = update(
            &mut state,
            Message::Edit(text_editor::Action::Edit(text_editor::Edit::Backspace)),
        );
        assert_eq!(state.editor.text(), before_editor);
        assert_eq!(all_bodies(&state), before_bodies);
        assert_eq!(state.notice.as_deref(), Some(SEPARATOR_NOTICE));
        assert_eq!(state.scrivening.text, state.editor.text());

        // Rejected cross-scene selection paste: Undo must revert the Enter edit,
        // proving the rejected paste did not push an undo entry.
        let s0 = state.scrivening.spans[0].clone();
        let s1 = state.scrivening.spans[1].clone();
        let sel_start = byte_offset_to_position(&state.scrivening.text, s0.end.saturating_sub(2));
        let sel_end = byte_offset_to_position(&state.scrivening.text, s1.start + 2);
        state
            .editor
            .select_range(editor_pos(sel_start), editor_pos(sel_end));
        let _ = update(&mut state, Message::Typed('x'));
        assert_eq!(state.editor.text(), before_editor);
        assert_eq!(all_bodies(&state), before_bodies);

        let _ = update(&mut state, Message::Undo);
        assert_eq!(doc_body(&state, &b_id), "—Beta line");
        assert_eq!(state.scrivening.text, state.editor.text());

        shutdown(&mut state);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn delete_sole_scene_keeps_scene_and_writes_twins_and_backups() {
        let (root, paths) = test_workspace("delete-sole");
        let mut state = init_state(paths, None).unwrap();
        let sole_id = state.active_doc_id.clone();
        type_str(&mut state, "Only scene words");
        let _ = update(
            &mut state,
            Message::SaveAsPicked(Some(root.join("Untitled.tux"))),
        );

        let store = ProjectStore::new(
            root.join("Untitled.tux"),
            state.paths.clone(),
            state.config.clone(),
        );
        let backups_before = store.backups().unwrap().len();

        let _ = update(&mut state, Message::SelectNode(sole_id.clone()));
        let _ = update(&mut state, Message::RequestDeleteNode);
        assert_eq!(state.pending_delete_id.as_deref(), Some(sole_id.as_str()));
        let _ = update(&mut state, Message::ConfirmDeleteNode);

        assert!(state.pending_delete_id.is_none());
        {
            let project = lock_project(&state.project);
            assert!(project.documents().count() >= 1);
            assert!(project.document(&sole_id).is_none());
            assert!(project.validate().is_ok());
        }
        assert!(state.editor.text().is_empty());
        let tux = root.join("Untitled.tux");
        assert!(tux.is_file() && root.join("Untitled.txt").is_file());
        let (loaded, report) = load_project(&tux).unwrap();
        assert_eq!(report.twin_status, TwinStatus::Match);
        assert!(loaded.documents().count() >= 1);
        assert!(store.backups().unwrap().len() > backups_before);

        // Cancel flow does not delete anything.
        let remaining = state.active_doc_id.clone();
        let _ = update(&mut state, Message::SelectNode(remaining.clone()));
        let _ = update(&mut state, Message::RequestDeleteNode);
        let _ = update(&mut state, Message::CancelDeleteNode);
        assert!(state.pending_delete_id.is_none());
        assert!(lock_project(&state.project).document(&remaining).is_some());

        shutdown(&mut state);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn search_navigation_selection_and_global_keys() {
        let (root, paths) = test_workspace("search");
        let mut state = init_state(paths, None).unwrap();
        let a_id = state.active_doc_id.clone();
        type_str(&mut state, "cat dog cat");

        let _ = update(&mut state, Message::NewScene);
        let b_id = state.active_doc_id.clone();
        type_str(&mut state, "Cat bark");

        // Command+F via global key event opens search (both Ignored and Captured).
        assert_eq!(
            global_key_event(
                global_key(Key::Character("f".into()), Modifiers::COMMAND),
                iced::event::Status::Ignored,
                iced::window::Id::unique(),
            ),
            Some(Message::OpenSearch)
        );
        assert_eq!(
            global_key_event(
                global_key(Key::Character("f".into()), Modifiers::COMMAND),
                iced::event::Status::Captured,
                iced::window::Id::unique(),
            ),
            Some(Message::OpenSearch)
        );

        // Select scene A first so first hit is in active document.
        let _ = update(&mut state, Message::SelectNode(a_id.clone()));
        let _ = update(&mut state, Message::OpenSearch);
        assert!(state.search_open);
        let _ = update(&mut state, Message::SearchQueryChanged("cat".into()));
        assert_eq!(state.search_hits.len(), 3);
        assert_eq!(state.search_index, Some(0));
        assert_eq!(
            selected_bytes(&state).map(|(_, _, s)| s),
            Some("cat".to_string())
        );
        assert_eq!(current_match_range(&state), Some((0, 3)));
        let prose_before = state.editor.text();

        // Enter must never be handled globally (so it won't double-step).
        assert_eq!(
            global_key_event(
                global_key(Key::Named(key::Named::Enter), Modifiers::empty()),
                iced::event::Status::Ignored,
                iced::window::Id::unique(),
            ),
            None
        );
        // SearchNext (same message as on_submit) steps without adding newline.
        let _ = update(&mut state, Message::SearchNext);
        assert_eq!(state.search_index, Some(1));
        assert_eq!(state.editor.text(), prose_before);
        assert_eq!(
            selected_bytes(&state).map(|(lo, _, s)| (lo, s)),
            Some((8, "cat".to_string()))
        );

        // Third match is in scene B ("Cat"); jump switches active scene.
        let _ = update(&mut state, Message::SearchNext);
        assert_eq!(state.search_index, Some(2));
        assert_eq!(state.active_doc_id, b_id);
        assert_eq!(
            selected_bytes(&state).map(|(_, _, s)| s),
            Some("Cat".to_string())
        );

        // Wrap forward and backward.
        let _ = update(&mut state, Message::SearchNext);
        assert_eq!(state.search_index, Some(0));
        assert_eq!(state.active_doc_id, a_id);
        let _ = update(&mut state, Message::SearchPrev);
        assert_eq!(state.search_index, Some(2));

        // Case sensitivity filters out "Cat".
        let _ = update(&mut state, Message::SearchCaseToggled);
        assert!(state.case_sensitive);
        assert_eq!(state.search_hits.len(), 2);
        let _ = update(&mut state, Message::SearchCaseToggled);
        assert_eq!(state.search_hits.len(), 3);

        // F3 and Shift+F3 via global keys.
        assert_eq!(
            global_key_event(
                global_key(Key::Named(key::Named::F3), Modifiers::empty()),
                iced::event::Status::Captured,
                iced::window::Id::unique(),
            ),
            Some(Message::SearchNext)
        );
        assert_eq!(
            global_key_event(
                global_key(Key::Named(key::Named::F3), Modifiers::SHIFT),
                iced::event::Status::Captured,
                iced::window::Id::unique(),
            ),
            Some(Message::SearchPrev)
        );

        // Escape closes search even when a widget captured it; remembers query.
        assert_eq!(
            global_key_event(
                global_key(Key::Named(key::Named::Escape), Modifiers::empty()),
                iced::event::Status::Captured,
                iced::window::Id::unique(),
            ),
            Some(Message::CloseSearch)
        );
        let _ = update(&mut state, Message::CloseSearch);
        assert!(!state.search_open);
        assert_eq!(state.search_query, "cat");
        // Escape when already closed is a no-op.
        let _ = update(&mut state, Message::CloseSearch);
        assert!(!state.search_open);

        // Search works inside Scrivenings and maps offsets into spans.
        let _ = update(&mut state, Message::SetEditorMode(EditorMode::Scrivenings));
        let _ = update(&mut state, Message::OpenSearch);
        assert!(state.search_open);
        assert_eq!(state.search_hits.len(), 3);
        // Reopening remembers the previous index (1 after the case-toggle step)
        // and maps offsets into composed Scrivenings spans.
        assert_eq!(state.search_index, Some(1));
        assert_eq!(
            selected_bytes(&state).map(|(_, _, s)| s),
            Some("cat".to_string())
        );
        let _ = update(&mut state, Message::SearchNext);
        assert_eq!(state.search_index, Some(2));
        assert_eq!(state.active_doc_id, b_id);
        assert_eq!(state.mode, EditorMode::Scrivenings);
        assert_eq!(
            selected_bytes(&state).map(|(_, _, s)| s),
            Some("Cat".to_string())
        );
        // Wrap back to the first hit in scene A without leaving Scrivenings.
        let _ = update(&mut state, Message::SearchNext);
        assert_eq!(state.search_index, Some(0));
        assert_eq!(state.active_doc_id, a_id);
        assert_eq!(state.mode, EditorMode::Scrivenings);
        assert_eq!(
            selected_bytes(&state).map(|(_, _, s)| s),
            Some("cat".to_string())
        );

        shutdown(&mut state);
        let _ = std::fs::remove_dir_all(root);
    }

    type InputWidgetState = iced::widget::text_input::State<
        <iced::Renderer as iced::advanced::text::Renderer>::Paragraph,
    >;
    type ProseWidgetState = iced::widget::text_editor::State<SearchHighlighter>;

    fn tree_state_addrs<T: 'static>(tree: &iced::advanced::widget::Tree) -> Vec<usize> {
        let mut out = Vec::new();
        if let iced::advanced::widget::tree::State::Some(boxed) = &tree.state {
            if let Some(r) = boxed.downcast_ref::<T>() {
                out.push(r as *const T as usize);
            }
        }
        for child in &tree.children {
            out.extend(tree_state_addrs::<T>(child));
        }
        out
    }

    fn focus_tree_states<T: iced::advanced::widget::operation::Focusable + 'static>(
        tree: &mut iced::advanced::widget::Tree,
    ) -> usize {
        let mut count = 0;
        if let iced::advanced::widget::tree::State::Some(boxed) = &mut tree.state {
            if let Some(s) = boxed.downcast_mut::<T>() {
                s.focus();
                count += 1;
            }
        }
        for child in &mut tree.children {
            count += focus_tree_states::<T>(child);
        }
        count
    }

    fn focus_tree_state_addr<T: iced::advanced::widget::operation::Focusable + 'static>(
        tree: &mut iced::advanced::widget::Tree,
        addr: usize,
    ) -> bool {
        if let iced::advanced::widget::tree::State::Some(boxed) = &mut tree.state {
            if let Some(s) = boxed.downcast_mut::<T>() {
                if s as *const T as usize == addr {
                    s.focus();
                    return true;
                }
            }
        }
        for child in &mut tree.children {
            if focus_tree_state_addr::<T>(child, addr) {
                return true;
            }
        }
        false
    }

    fn focused_tree_state_count<T: iced::advanced::widget::operation::Focusable + 'static>(
        tree: &iced::advanced::widget::Tree,
    ) -> usize {
        let mut count = 0;
        if let iced::advanced::widget::tree::State::Some(boxed) = &tree.state {
            if let Some(s) = boxed.downcast_ref::<T>() {
                if s.is_focused() {
                    count += 1;
                }
            }
        }
        for child in &tree.children {
            count += focused_tree_state_count::<T>(child);
        }
        count
    }

    fn new_view_tree(state: &State) -> iced::advanced::widget::Tree {
        let elem: Element<'_, Message> = view(state);
        iced::advanced::widget::Tree::new(elem.as_widget())
    }

    fn diff_view_tree(tree: &mut iced::advanced::widget::Tree, state: &State) {
        let elem: Element<'_, Message> = view(state);
        tree.diff(elem.as_widget());
    }

    fn diff_search_panel_tree(tree: &mut iced::advanced::widget::Tree, state: &State) {
        let elem: Element<'_, Message> = panels::search_panel(state);
        tree.diff(elem.as_widget());
    }

    #[test]
    fn search_panel_preserves_input_focus_across_hit_transitions() {
        let (root, paths) = test_workspace("search-tree");
        let mut state = init_state(paths, None).unwrap();
        type_str(&mut state, "cat and cat again");
        let _ = update(&mut state, Message::OpenSearch);

        let mut tree = {
            let elem: Element<'_, Message> = panels::search_panel(&state);
            iced::advanced::widget::Tree::new(elem.as_widget())
        };
        let addrs0 = tree_state_addrs::<InputWidgetState>(&tree);
        assert_eq!(addrs0.len(), 1);
        assert_eq!(focus_tree_states::<InputWidgetState>(&mut tree), 1);

        // Empty -> no hits -> hits (first match) -> empty -> hits must never
        // change `search_panel`'s root type or drop the input's widget state.
        for query in ["", "zzz", "c", "cat", "cat and", "cat", ""] {
            let _ = update(&mut state, Message::SearchQueryChanged(query.to_string()));
            diff_search_panel_tree(&mut tree, &state);
            assert_eq!(
                tree_state_addrs::<InputWidgetState>(&tree),
                addrs0,
                "search input state recreated for query {query:?}"
            );
            assert_eq!(
                focused_tree_state_count::<InputWidgetState>(&tree),
                1,
                "search input lost focus after query {query:?}"
            );
        }

        let _ = update(&mut state, Message::SearchQueryChanged("cat".into()));
        for _ in 0..4 {
            let _ = update(&mut state, Message::SearchNext);
            diff_search_panel_tree(&mut tree, &state);
            assert_eq!(
                focused_tree_state_count::<InputWidgetState>(&tree),
                1,
                "search input lost focus while stepping results"
            );
        }

        // Toggling the Replace row swaps child 1 between Space and the Replace
        // row while `bar` (child 0) and `results` (child 2) stay at fixed indices.
        assert!(!state.replace_open);
        for open in [true, false, true, false] {
            if open {
                let _ = update(&mut state, Message::OpenReplace);
                assert!(state.replace_open && state.search_open);
            } else {
                let _ = update(&mut state, Message::CloseSearch);
                assert!(!state.search_open && !state.replace_open);
                let _ = update(&mut state, Message::OpenSearch);
            }
            diff_search_panel_tree(&mut tree, &state);
            assert_eq!(
                tree.children.len(),
                3,
                "search_panel root must stay 3 children"
            );
            let addrs = tree_state_addrs::<InputWidgetState>(&tree);
            assert_eq!(addrs.len(), if open { 2 } else { 1 });
            assert_eq!(
                addrs[0], addrs0[0],
                "search input widget state moved when toggling Replace row (open={open})"
            );
            assert!(focus_tree_state_addr::<InputWidgetState>(
                &mut tree, addrs0[0]
            ));
            assert_eq!(
                focused_tree_state_count::<InputWidgetState>(&tree),
                1,
                "search input lost focus across Replace toggle"
            );
        }

        shutdown(&mut state);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn view_preserves_prose_state_across_overlay_panel_and_mode_toggles() {
        let (root, paths) = test_workspace("view-tree");
        let mut state = init_state(paths, None).unwrap();
        type_str(&mut state, "cat one");
        let _ = update(&mut state, Message::NewScene);
        type_str(&mut state, "cat two");

        let mut tree = new_view_tree(&state);
        let prose_addrs0 = tree_state_addrs::<ProseWidgetState>(&tree);
        assert_eq!(prose_addrs0.len(), 1);
        assert_eq!(focus_tree_states::<ProseWidgetState>(&mut tree), 1);
        let prose_addr = prose_addrs0[0];

        let assert_prose_kept = |tree: &iced::advanced::widget::Tree, label: &str| {
            assert_eq!(
                tree_state_addrs::<ProseWidgetState>(tree),
                vec![prose_addr],
                "prose widget state recreated ({label})"
            );
            assert_eq!(
                focused_tree_state_count::<ProseWidgetState>(tree),
                1,
                "prose lost focus ({label})"
            );
        };

        assert_prose_kept(&tree, "initial");

        // Toggling panels and editor mode must not disturb prose focus.
        for (label, msg) in [
            ("toggle binder", Message::ToggleBinder),
            ("toggle binder back", Message::ToggleBinder),
            ("toggle inspector", Message::ToggleInspector),
            ("toggle inspector back", Message::ToggleInspector),
            (
                "scrivenings mode",
                Message::SetEditorMode(EditorMode::Scrivenings),
            ),
            ("scene mode", Message::SetEditorMode(EditorMode::Scene)),
        ] {
            let _ = update(&mut state, msg);
            diff_view_tree(&mut tree, &state);
            assert_prose_kept(&tree, label);
        }

        state.notice = Some(SEPARATOR_NOTICE.to_string());
        diff_view_tree(&mut tree, &state);
        assert_prose_kept(&tree, "notice shown");

        state.notice = None;
        diff_view_tree(&mut tree, &state);
        assert_prose_kept(&tree, "notice cleared");

        // Opening search must not recreate prose widget state.
        let _ = update(&mut state, Message::OpenSearch);
        diff_view_tree(&mut tree, &state);
        assert_eq!(
            tree_state_addrs::<ProseWidgetState>(&tree),
            vec![prose_addr],
            "prose widget state recreated on OpenSearch"
        );

        // Identify the search input as the new text_input relative to closed search.
        let _ = update(&mut state, Message::CloseSearch);
        diff_view_tree(&mut tree, &state);
        let without_search = tree_state_addrs::<InputWidgetState>(&tree);
        assert_eq!(without_search.len(), 3); // Title, Status, Label (synopsis is a text_editor)
        let _ = update(&mut state, Message::OpenSearch);
        diff_view_tree(&mut tree, &state);
        let with_search = tree_state_addrs::<InputWidgetState>(&tree);
        assert_eq!(with_search.len(), 4);
        let search_addr = *with_search
            .iter()
            .find(|a| !without_search.contains(a))
            .expect("newly added search input tree node");
        assert!(focus_tree_state_addr::<InputWidgetState>(
            &mut tree,
            search_addr
        ));

        for query in ["zzz", "c", "cat", "", "cat"] {
            let _ = update(&mut state, Message::SearchQueryChanged(query.into()));
            state.notice = Some("notice while searching".into());
            diff_view_tree(&mut tree, &state);
            assert_eq!(
                tree_state_addrs::<ProseWidgetState>(&tree),
                vec![prose_addr],
                "prose state recreated while typing {query:?} in search"
            );
            assert_eq!(
                focused_tree_state_count::<InputWidgetState>(&tree),
                1,
                "search input lost focus after typing {query:?} in view"
            );
            state.notice = None;
            diff_view_tree(&mut tree, &state);
            assert_eq!(
                focused_tree_state_count::<InputWidgetState>(&tree),
                1,
                "search input lost focus when clearing notice for {query:?}"
            );
        }

        shutdown(&mut state);
        let _ = std::fs::remove_dir_all(root);
    }

    fn comma_key_event(key: Key, physical: key::Physical, modifiers: Modifiers) -> Event {
        Event::Keyboard(iced::keyboard::Event::KeyPressed {
            key,
            modified_key: Key::Character(",".into()),
            physical_key: physical,
            location: Location::Standard,
            modifiers,
            text: None,
            repeat: false,
        })
    }

    #[test]
    fn settings_modal_preserves_prose_and_overlay_tree_stability() {
        let (root, paths) = test_workspace("settings-tree");
        let mut state = init_state(paths, None).unwrap();
        type_str(&mut state, "steady prose");

        let mut tree = new_view_tree(&state);
        assert_eq!(
            tree.children.len(),
            3,
            "root Stack must always have base_root and two fixed modal overlays"
        );
        let prose_addrs0 = tree_state_addrs::<ProseWidgetState>(&tree);
        assert_eq!(prose_addrs0.len(), 1);
        let prose_addr = prose_addrs0[0];
        assert!(focus_tree_state_addr::<ProseWidgetState>(
            &mut tree, prose_addr
        ));
        let base_input_addrs = tree_state_addrs::<InputWidgetState>(&tree.children[0]);
        assert_eq!(
            base_input_addrs.len(),
            3,
            "closed Space overlay must add zero text_inputs (3 base inputs)"
        );

        let assert_prose_kept = |tree: &iced::advanced::widget::Tree, label: &str| {
            assert_eq!(
                tree.children.len(),
                3,
                "Stack child count changed ({label})"
            );
            assert_eq!(
                tree_state_addrs::<ProseWidgetState>(tree),
                vec![prose_addr],
                "prose widget state recreated ({label})"
            );
            assert_eq!(
                focused_tree_state_count::<ProseWidgetState>(tree),
                1,
                "prose lost widget focus ({label})"
            );
            assert_eq!(
                tree_state_addrs::<InputWidgetState>(&tree.children[0]),
                base_input_addrs,
                "base_root text_input state recreated ({label})"
            );
        };

        assert_prose_kept(&tree, "before open");

        let _ = update(&mut state, Message::OpenSettings);
        assert!(state.settings.open);
        diff_view_tree(&mut tree, &state);
        assert_prose_kept(&tree, "open settings");
        let overlay_inputs_colors = tree_state_addrs::<InputWidgetState>(&tree.children[1]);
        assert_eq!(
            overlay_inputs_colors.len(),
            18,
            "Theme Colors tab has name input + 17 hex inputs"
        );

        // Repeated hex edits within the Colors sub-tab keep every hex input's
        // widget state alive (no focus/caret loss on keystroke).
        for value in ["#", "#1", "#1a", "#1a2", "#1a2b", "#1a2b3", "#1a2b3c"] {
            let _ = update(
                &mut state,
                Message::ThemeColorInput(settings::ColorKey::EditorBackground, value.into()),
            );
            diff_view_tree(&mut tree, &state);
            assert_prose_kept(&tree, "hex keystroke");
            assert_eq!(
                tree_state_addrs::<InputWidgetState>(&tree.children[1]),
                overlay_inputs_colors,
                "settings text_input recreated while typing {value:?}"
            );
        }
        assert_eq!(
            state.theme.colors.editor_background,
            tuxcriba_theme::Color::rgb(0x1a, 0x2b, 0x3c)
        );

        // Invalid shorthand preview does nothing until Enter; Enter normalizes it.
        let _ = update(
            &mut state,
            Message::ThemeColorInput(settings::ColorKey::Accent, "#abc".into()),
        );
        assert_eq!(
            tree_state_addrs::<InputWidgetState>(&tree.children[1]),
            overlay_inputs_colors
        );
        diff_view_tree(&mut tree, &state);
        assert_eq!(
            tree_state_addrs::<InputWidgetState>(&tree.children[1]),
            overlay_inputs_colors
        );
        let _ = update(
            &mut state,
            Message::ThemeColorSubmit(settings::ColorKey::Accent),
        );
        assert_eq!(
            state.settings.hex_buffers[settings::ColorKey::Accent.index()],
            "#aabbcc"
        );

        // Switching sub-tabs and top-level tabs keeps base_root and prose intact.
        for (label, msg) in [
            (
                "layout sub-tab",
                Message::ThemeSubTabSelected(settings::ThemeSubTab::Layout),
            ),
            (
                "colors sub-tab",
                Message::ThemeSubTabSelected(settings::ThemeSubTab::Colors),
            ),
            (
                "layout again",
                Message::ThemeSubTabSelected(settings::ThemeSubTab::Layout),
            ),
            (
                "colors again",
                Message::ThemeSubTabSelected(settings::ThemeSubTab::Colors),
            ),
            (
                "fonts tab",
                Message::SettingsTabSelected(settings::SettingsTab::Fonts),
            ),
            (
                "theme tab",
                Message::SettingsTabSelected(settings::SettingsTab::Theme),
            ),
            (
                "general tab",
                Message::SettingsTabSelected(settings::SettingsTab::General),
            ),
            (
                "fonts again",
                Message::SettingsTabSelected(settings::SettingsTab::Fonts),
            ),
            (
                "theme again",
                Message::SettingsTabSelected(settings::SettingsTab::Theme),
            ),
        ] {
            let _ = update(&mut state, msg);
            diff_view_tree(&mut tree, &state);
            assert_prose_kept(&tree, label);
        }

        // M7 simplified tabs: Fonts has only Name + filter inputs (2); General
        // has only the Tab size input (1). Neither renders a footer row.
        for (tab, expected_inputs, label) in [
            (settings::SettingsTab::Fonts, 2, "fonts tab inputs"),
            (settings::SettingsTab::General, 1, "general tab inputs"),
        ] {
            let _ = update(&mut state, Message::SettingsTabSelected(tab));
            diff_view_tree(&mut tree, &state);
            assert_prose_kept(&tree, label);
            assert_eq!(
                tree_state_addrs::<InputWidgetState>(&tree.children[1]).len(),
                expected_inputs,
                "unexpected text_input count ({label})"
            );
        }
        let _ = update(
            &mut state,
            Message::SettingsTabSelected(settings::SettingsTab::Theme),
        );
        let _ = update(
            &mut state,
            Message::ThemeSubTabSelected(settings::ThemeSubTab::Colors),
        );

        // Theme selection, sliders, indent presets and status bar toggle must not
        // disturb prose or background widget state either.
        for (label, msg) in [
            ("select Paper", Message::ThemeSelected("Paper".into())),
            (
                "font size slider",
                Message::ThemeSliderChanged(settings::ThemeSlider::FontSize, 22.0),
            ),
            ("status bar off", Message::ThemeStatusBarToggled(false)),
            ("status bar on", Message::ThemeStatusBarToggled(true)),
            (
                "indent preset 2 spaces",
                Message::FirstLineIndentPreset(settings::IndentPreset::TwoSpaces),
            ),
            (
                "layout sub-tab again",
                Message::ThemeSubTabSelected(settings::ThemeSubTab::Layout),
            ),
        ] {
            let _ = update(&mut state, msg);
            diff_view_tree(&mut tree, &state);
            assert_prose_kept(&tree, label);
        }
        assert_eq!(state.theme.name, "Paper");
        assert_eq!(state.theme.typography.font_size, 22.0);
        assert_eq!(
            AppConfig::load(&state.paths.config_file()).unwrap().theme,
            "Paper"
        );

        // M7 Save: a theme without a backing file (`theme_file_path == None`,
        // such as bundled "Paper") opens Save As and writes nothing until picked.
        assert!(state.settings.theme_file_path.is_none());
        let task = update(&mut state, Message::ThemeSave);
        drop(task);
        assert!(!state.paths.themes_dir().join("Paper.toml").exists());
        assert!(state.settings.theme_file_path.is_none());

        // Picking a Save As path writes that file and remembers its path.
        let paper_user_path = state.paths.themes_dir().join("Paper.toml");
        let _ = update(
            &mut state,
            Message::ThemeSavePicked(Some(paper_user_path.clone())),
        );
        assert!(paper_user_path.is_file());
        assert_eq!(
            state.settings.theme_file_path.as_deref(),
            Some(paper_user_path.as_path())
        );
        let reloaded_user = ThemeRegistry::with_user_dir(&state.paths.themes_dir()).unwrap();
        assert_eq!(
            reloaded_user.get("Paper").unwrap().typography.font_size,
            22.0
        );
        diff_view_tree(&mut tree, &state);
        assert_prose_kept(&tree, "theme save picked");

        // Subsequent Save writes directly to the remembered path (no dialog).
        let _ = update(
            &mut state,
            Message::ThemeSliderChanged(settings::ThemeSlider::FontSize, 21.0),
        );
        let _ = update(&mut state, Message::ThemeSave);
        let from_disk =
            Theme::from_toml(&std::fs::read_to_string(&paper_user_path).unwrap()).unwrap();
        assert_eq!(from_disk.typography.font_size, 21.0);

        // New creates a fresh draft with theme_file_path = None; Revert restores saved values.
        let _ = update(&mut state, Message::ThemeNew);
        assert!(state.settings.theme_file_path.is_none());
        assert_ne!(state.settings.name_buffer, "Paper");
        assert_ne!(state.theme.name, "Paper");
        let _ = update(
            &mut state,
            Message::ThemeSliderChanged(settings::ThemeSlider::FontSize, 33.0),
        );
        let _ = update(&mut state, Message::ThemeRevert);
        assert_eq!(state.theme.name, "Paper");
        assert_eq!(state.theme.typography.font_size, 21.0);
        diff_view_tree(&mut tree, &state);
        assert_prose_kept(&tree, "theme new/revert");

        // Close settings -> overlay is a Space again with zero text_inputs.
        let _ = update(&mut state, Message::CloseSettings);
        assert!(!state.settings.open);
        diff_view_tree(&mut tree, &state);
        assert_prose_kept(&tree, "close settings");
        assert!(tree_state_addrs::<InputWidgetState>(&tree.children[1]).is_empty());

        // Typing after closing uses the new first-line indent setting.
        let _ = update(&mut state, Message::SmartEnter);
        assert!(state.editor.text().ends_with("\n  "));

        shutdown(&mut state);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn settings_open_blocks_background_mutations_and_esc_order() {
        let (root, paths) = test_workspace("settings-guard");
        let mut state = init_state(paths, None).unwrap();
        type_str(&mut state, "cat and cat");
        let _ = update(&mut state, Message::OpenSearch);
        let _ = update(&mut state, Message::SearchQueryChanged("cat".into()));
        assert!(state.search_open);
        assert_eq!(state.search_hits.len(), 2);

        // Command+, and physical Comma mapping both map to OpenSettings.
        for ev in [
            comma_key_event(
                Key::Character(",".into()),
                key::Physical::Code(key::Code::Comma),
                Modifiers::COMMAND,
            ),
            // Non-US layout (e.g. AZERTY) where physical Comma produces ';'.
            comma_key_event(
                Key::Character(";".into()),
                key::Physical::Code(key::Code::Comma),
                Modifiers::COMMAND,
            ),
        ] {
            assert_eq!(
                global_key_event(ev, iced::event::Status::Ignored, iced::window::Id::unique()),
                Some(Message::OpenSettings)
            );
        }
        assert_eq!(
            global_key_event(
                comma_key_event(
                    Key::Character(",".into()),
                    key::Physical::Code(key::Code::Comma),
                    Modifiers::empty(),
                ),
                iced::event::Status::Ignored,
                iced::window::Id::unique(),
            ),
            None
        );
        assert_eq!(
            global_key_event(
                comma_key_event(
                    Key::Character(",".into()),
                    key::Physical::Code(key::Code::Comma),
                    Modifiers::COMMAND | Modifiers::ALT,
                ),
                iced::event::Status::Ignored,
                iced::window::Id::unique(),
            ),
            None
        );

        // Open settings via Command+, while Find is already open.
        let _ = update(&mut state, Message::OpenSettings);
        assert!(state.settings.open);
        assert!(state.search_open, "opening settings must not close Find");

        let text_before = state.editor.text();
        let bodies_before = all_bodies(&state);
        let binder_before = lock_project(&state.project).binder.clone();
        let active_doc_before = state.active_doc_id.clone();
        let query_before = state.search_query.clone();
        let search_index_before = state.search_index;
        let doc_count_before = lock_project(&state.project).documents().count();
        let save_path = root.join("must-not-be-saved.tux");

        let blocked = [
            Message::Edit(text_editor::Action::Edit(text_editor::Edit::Insert('Z'))),
            Message::Edit(text_editor::Action::Edit(text_editor::Edit::Backspace)),
            Message::Typed('z'),
            Message::SmartEnter,
            Message::SmartBackspace,
            Message::Undo,
            Message::Redo,
            Message::Save,
            Message::SaveAsPicked(Some(save_path.clone())),
            Message::OpenPicked(Some(root.join("nonexistent.tux"))),
            Message::NewScene,
            Message::NewFolder,
            Message::RenameNodeTitle("Blocked rename".into()),
            Message::NodeStatusChanged("Done".into()),
            Message::NodeLabelChanged("Blocked label".into()),
            Message::SelectNode("nonexistent-node".into()),
            Message::ToggleBinder,
            Message::ToggleInspector,
            Message::SetEditorMode(EditorMode::Scrivenings),
            Message::OpenSearch,
            Message::ToggleSearch,
            Message::SearchQueryChanged("blocked-query".into()),
            Message::SearchNext,
            Message::SearchPrev,
            Message::SearchResultClicked(0),
            Message::IndentTab,
            Message::OutdentTab,
            Message::ZoomIn,
            Message::ZoomOut,
            Message::ZoomReset,
            Message::OpenReplace,
            Message::ReplaceTextChanged("z".into()),
            Message::ReplaceCurrent,
            Message::ReplaceAll,
            Message::New,
        ];
        let font_size_before = state.theme.typography.font_size;

        for msg in blocked {
            let _ = update(&mut state, msg);
            assert!(state.settings.open, "settings closed unexpectedly");
            assert!(state.search_open, "search toggled while settings open");
            assert!(
                !state.replace_open,
                "replace row opened while settings open"
            );
            assert_eq!(
                state.theme.typography.font_size, font_size_before,
                "zoom changed font size while settings open"
            );
            assert!(
                state.tux_path.is_none(),
                "project path changed while settings open"
            );
            assert_eq!(state.editor.text(), text_before, "editor text changed");
            assert_eq!(all_bodies(&state), bodies_before, "project bodies changed");
            assert_eq!(state.active_doc_id, active_doc_before, "active doc changed");
            assert_eq!(state.search_query, query_before, "search query changed");
            assert_eq!(
                state.search_index, search_index_before,
                "search index changed"
            );
            assert_eq!(state.search_hits.len(), 2, "search hits changed");
            assert_eq!(
                lock_project(&state.project).binder,
                binder_before,
                "binder tree changed while settings open"
            );
            assert_eq!(
                lock_project(&state.project).documents().count(),
                doc_count_before,
                "document count changed"
            );
            assert!(
                !save_path.exists(),
                "SaveAsPicked wrote a file while settings open"
            );
        }

        // Esc emits CloseSearch globally: first Esc closes settings only,
        // second Esc closes Find.
        assert_eq!(
            global_key_event(
                global_key(Key::Named(key::Named::Escape), Modifiers::empty()),
                iced::event::Status::Ignored,
                iced::window::Id::unique(),
            ),
            Some(Message::CloseSearch)
        );
        let _ = update(&mut state, Message::CloseSearch);
        assert!(!state.settings.open, "first Esc must close settings");
        assert!(state.search_open, "first Esc must leave Find open");

        let _ = update(&mut state, Message::CloseSearch);
        assert!(!state.search_open, "second Esc must close Find");

        // Once closed, normal editing works again.
        let _ = update(&mut state, Message::Undo);
        type_str(&mut state, "!");
        assert_ne!(state.editor.text(), text_before);

        shutdown(&mut state);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn general_settings_via_update_persist_and_apply_typography() {
        let (root, paths) = test_workspace("settings-general");
        {
            let mut cfg = AppConfig::load(&paths.config_file()).unwrap();
            cfg.focus_mode_by_default = true; // must survive UI edits untouched
            cfg.save(&paths.config_file()).unwrap();
        }
        let mut state = init_state(paths.clone(), None).unwrap();
        assert!(state.autosave.is_none());
        assert!(state.tux_path.is_none());
        assert_eq!(state.config.autosave_seconds, 3600);
        assert_eq!(state.config.tab_width, 4);
        assert!(!state.config.tab_insert_spaces);

        let _ = update(&mut state, Message::OpenSettings);
        let _ = update(
            &mut state,
            Message::SettingsTabSelected(settings::SettingsTab::General),
        );

        // Invalid tab sizes never touch AppConfig or disk.
        for invalid in ["", "0", "17", "abc", "-3", "99999"] {
            let _ = update(&mut state, Message::TabSizeInput(invalid.into()));
            assert_eq!(state.config.tab_width, 4);
            assert_eq!(state.settings.tab_width_buffer, invalid);
            assert!(state.settings.config_hint.is_some());
        }
        assert_eq!(
            AppConfig::load(&state.paths.config_file())
                .unwrap()
                .tab_width,
            4
        );

        // Valid tab size and unit persist immediately to config.toml.
        let _ = update(&mut state, Message::TabSizeInput("2".into()));
        assert_eq!(state.config.tab_width, 2);
        assert!(state.settings.config_hint.is_none());
        let _ = update(&mut state, Message::TabUnitSelected(true));
        let on_disk = AppConfig::load(&state.paths.config_file()).unwrap();
        assert_eq!(on_disk.tab_width, 2);
        assert!(on_disk.tab_insert_spaces);
        assert_eq!(on_disk.autosave_seconds, 3600);
        assert_eq!(on_disk.backup_retention, state.config.backup_retention);

        // Smart typography toggles apply immediately and persist.
        let _ = update(
            &mut state,
            Message::WritingToggleSet(settings::WritingToggle::Dashes, false),
        );
        let _ = update(&mut state, Message::QuoteStyleSelected(QuoteStyle::Spanish));
        let on_disk = AppConfig::load(&state.paths.config_file()).unwrap();
        assert!(!on_disk.writing.smart_dashes);
        assert_eq!(on_disk.writing.quote_style, QuoteStyle::Spanish);
        assert!(
            on_disk.focus_mode_by_default,
            "focus_mode_by_default must be preserved"
        );
        assert_eq!(state.config, on_disk);

        // New-project strip-indent default does not touch an already-open project.
        let open_project_strip_before = lock_project(&state.project)
            .settings
            .plain_text
            .strip_indent;
        let _ = update(&mut state, Message::StripIndentDefaultToggled(true));
        assert!(
            AppConfig::load(&state.paths.config_file())
                .unwrap()
                .strip_indent_in_plain_text
        );
        assert_eq!(
            lock_project(&state.project)
                .settings
                .plain_text
                .strip_indent,
            open_project_strip_before
        );

        // Close settings and verify typing uses updated smart typography,
        // and Tab now inserts 2 spaces.
        let _ = update(&mut state, Message::CloseSettings);
        assert!(!state.settings.open);
        let _ = update(&mut state, Message::IndentTab);
        assert_eq!(state.editor.text(), "  ");
        type_str(&mut state, "\"hola\" --");
        assert_eq!(state.editor.text(), "  \u{00ab}hola\u{00bb} --");

        // First Save goes through Save As and starts autosave + recent entry.
        let saved_tux = root.join("saved-general.tux");
        assert!(state.autosave.is_none());
        let _ = update(&mut state, Message::SaveAsPicked(Some(saved_tux.clone())));
        assert_eq!(state.tux_path.as_deref(), Some(saved_tux.as_path()));
        assert!(state.autosave.is_some(), "autosave starts after first save");
        let (loaded_project, report) = load_project(&saved_tux).unwrap();
        assert_eq!(report.twin_status, TwinStatus::Match);
        assert_eq!(
            loaded_project.documents().next().unwrap().body,
            "  \u{00ab}hola\u{00bb} --"
        );
        let recent = RecentFiles::load(&paths.recent_file()).unwrap();
        assert_eq!(recent.entries.len(), 1);
        assert_eq!(
            recent.entries[0].path.file_name().and_then(|s| s.to_str()),
            Some("saved-general.tux")
        );

        // A newly created project is unsaved in memory and picks up strip-indent default.
        let _ = update(&mut state, Message::New);
        assert!(state.tux_path.is_none());
        assert!(state.autosave.is_none());
        assert!(state.editor.text().is_empty());
        assert!(
            lock_project(&state.project)
                .settings
                .plain_text
                .strip_indent,
            "new project must inherit config strip_indent default"
        );
        assert!(saved_tux.is_file(), "New never deletes the previous file");
        assert!(!root.join("Untitled.tux").exists());

        shutdown(&mut state);
        let _ = std::fs::remove_dir_all(root);
    }

    fn sample_distinct_system_fonts(count: usize) -> Vec<(String, Vec<u8>, String)> {
        let mut db = fontdb::Database::new();
        db.load_system_fonts();
        let mut out: Vec<(String, Vec<u8>, String)> = Vec::new();
        for face in db.faces() {
            if face.index != 0 {
                continue;
            }
            if let fontdb::Source::File(path) = &face.source {
                if !fonts::is_font_file(path) {
                    continue;
                }
                let ext = path
                    .extension()
                    .and_then(|e| e.to_str())
                    .unwrap_or("ttf")
                    .to_ascii_lowercase();
                if let Ok(bytes) = std::fs::read(path) {
                    if let Some(family) = fonts::family_names_from_bytes(&bytes).into_iter().next()
                    {
                        if !out.iter().any(|(_, b, _)| b == &bytes) {
                            out.push((ext, bytes, family));
                        }
                    }
                }
            }
            if out.len() >= count {
                break;
            }
        }
        out
    }

    #[test]
    fn font_import_reload_and_save_via_update() {
        let samples = sample_distinct_system_fonts(2);
        if samples.len() < 2 {
            eprintln!("skipping font import test: fewer than 2 system fonts available");
            return;
        }
        let (root, paths) = test_workspace("font-update");
        let src_dir = root.join("incoming");
        std::fs::create_dir_all(&src_dir).unwrap();

        let fonts_dir = paths.fonts_dir();
        assert_eq!(fonts::font_file_paths(&fonts_dir).len(), 0);

        let mut state = init_state(paths.clone(), None).unwrap();
        let _ = update(&mut state, Message::OpenSettings);
        let _ = update(
            &mut state,
            Message::SettingsTabSelected(settings::SettingsTab::Fonts),
        );

        // Invalid extension and corrupt bytes never write into fonts/.
        let txt_file = src_dir.join("not-a-font.txt");
        std::fs::write(&txt_file, b"hello").unwrap();
        let _ = update(&mut state, Message::FontFilePicked(Some(txt_file)));

        let bad_font = src_dir.join("corrupt.ttf");
        std::fs::write(&bad_font, b"not a truetype font payload").unwrap();
        let _ = update(&mut state, Message::FontFilePicked(Some(bad_font)));
        assert_eq!(fonts::font_file_paths(&fonts_dir).len(), 0);
        assert!(state.loaded_font_paths.is_empty());
        assert!(state
            .settings
            .status
            .as_deref()
            .unwrap_or("")
            .contains("not a valid font"));

        // Cancelled dialog is a no-op.
        let _ = update(&mut state, Message::FontFilePicked(None));
        assert_eq!(fonts::font_file_paths(&fonts_dir).len(), 0);

        // Valid font is copied into fonts/, applied to Prose and tracked.
        let src_font = src_dir.join("CustomSample.ttf");
        std::fs::write(&src_font, &samples[0].1).unwrap();
        let task = update(&mut state, Message::FontFilePicked(Some(src_font)));
        drop(task);

        let expected_copied = fonts_dir.join("CustomSample.ttf");
        assert!(expected_copied.is_file(), "font must be copied into fonts/");
        assert!(state.loaded_font_paths.contains(&expected_copied));
        assert_eq!(
            state.theme.typography.font_family, samples[0].2,
            "imported font family must preview live on prose"
        );
        assert!(state
            .settings
            .font_catalog
            .iter()
            .any(|f| f == &samples[0].2));

        // Save on Theme tab stores the font family in the user theme TOML.
        let theme_toml = paths
            .themes_dir()
            .join(format!("{}.toml", state.theme.name));
        let _ = update(
            &mut state,
            Message::ThemeSavePicked(Some(theme_toml.clone())),
        );
        assert_eq!(
            state.settings.theme_file_path.as_deref(),
            Some(theme_toml.as_path())
        );
        let user_reg = ThemeRegistry::with_user_dir(&paths.themes_dir()).unwrap();
        assert_eq!(
            user_reg
                .get(&state.theme.name)
                .unwrap()
                .typography
                .font_family,
            samples[0].2
        );

        // Manually dropped font into fonts/ is picked up and loaded on Reload.
        let dropped = fonts_dir.join(format!("dropped.{}", samples[1].0));
        std::fs::write(&dropped, &samples[1].1).unwrap();
        let task = update(&mut state, Message::FontReload);
        drop(task);
        assert!(state.loaded_font_paths.contains(&expected_copied));
        assert!(state.loaded_font_paths.contains(&dropped));
        assert_eq!(
            state.loaded_font_paths.len(),
            2,
            "reload must not duplicate tracked fonts"
        );
        assert!(state
            .settings
            .font_catalog
            .iter()
            .any(|f| f.eq_ignore_ascii_case(&samples[1].2)));

        // Prose-only font family selection and input apply without Save.
        let ui_family_before = state.theme.typography.ui_font_family.clone();
        let _ = update(&mut state, Message::FontFamilyPicked("serif".into()));
        assert_eq!(state.theme.typography.font_family, "serif");
        assert_eq!(state.theme.typography.ui_font_family, ui_family_before);
        assert_eq!(state.settings.prose_family_buffer, "serif");
        let _ = update(
            &mut state,
            Message::FontFamilyInputChanged(samples[1].2.clone()),
        );
        assert_eq!(state.theme.typography.font_family, samples[1].2);
        assert_eq!(state.theme.typography.ui_font_family, ui_family_before);

        shutdown(&mut state);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn focus_mode_startup_defaults_and_theme_activation() {
        // 1. config.toml focus_mode_by_default = true starts in focus mode.
        let (root, paths) = test_workspace("focus-config-default");
        let mut cfg = AppConfig::load(&paths.config_file()).unwrap();
        cfg.focus_mode_by_default = true;
        cfg.save(&paths.config_file()).unwrap();
        let mut state = init_state(paths.clone(), None).unwrap();
        assert!(
            state.focus_mode,
            "config focus_mode_by_default must activate focus mode"
        );
        assert!(
            !state.theme.ui.focus_mode,
            "config flag must not mutate theme ui flag"
        );
        shutdown(&mut state);
        let _ = std::fs::remove_dir_all(&root);

        // 2. User theme with [ui] focus_mode = true also starts in focus mode,
        //    without touching bundled theme TOMLs.
        let (root2, paths2) = test_workspace("focus-theme-default");
        let mut custom_theme = ThemeRegistry::builtin().get_or_default("Ink").clone();
        custom_theme.name = "Ink Focus Test".to_string();
        custom_theme.ui.focus_mode = true;
        custom_theme.save_to(&paths2.themes_dir()).unwrap();
        let mut cfg2 = AppConfig::load(&paths2.config_file()).unwrap();
        cfg2.theme = custom_theme.name.clone();
        cfg2.save(&paths2.config_file()).unwrap();
        let mut state2 = init_state(paths2, None).unwrap();
        assert_eq!(state2.theme.name, "Ink Focus Test");
        assert!(
            state2.focus_mode,
            "theme [ui] focus_mode=true must activate focus mode"
        );
        assert!(!state2.config.focus_mode_by_default);
        shutdown(&mut state2);
        let _ = std::fs::remove_dir_all(&root2);
    }

    #[test]
    fn focus_mode_shortcuts_panels_esc_ladder_and_prose_preservation() {
        let (root, paths) = test_workspace("focus-keys");
        let mut state = init_state(paths, None).unwrap();
        assert!(!state.focus_mode);

        // Global shortcut mapping (Ctrl/Cmd+Shift+F -> focus toggle, Ctrl/Cmd+F -> Find).
        let win = iced::window::Id::unique();
        assert_eq!(
            global_key_event(
                global_key(
                    Key::Character("f".into()),
                    Modifiers::COMMAND | Modifiers::SHIFT
                ),
                iced::event::Status::Ignored,
                win,
            ),
            Some(Message::ToggleFocusMode)
        );
        assert_eq!(
            global_key_event(
                global_key(Key::Character("f".into()), Modifiers::COMMAND),
                iced::event::Status::Ignored,
                win,
            ),
            Some(Message::OpenSearch)
        );
        assert_eq!(
            global_key_event(
                global_key(Key::Character("f".into()), Modifiers::SHIFT),
                iced::event::Status::Ignored,
                win,
            ),
            None
        );
        assert_eq!(
            global_key_event(
                global_key(Key::Character("l".into()), Modifiers::COMMAND),
                iced::event::Status::Ignored,
                win,
            ),
            Some(Message::ToggleLibrary)
        );
        assert_eq!(
            global_key_event(
                global_key(
                    Key::Character("l".into()),
                    Modifiers::COMMAND | Modifiers::SHIFT
                ),
                iced::event::Status::Ignored,
                win,
            ),
            None
        );

        // key_binding / panel_key_binding never swallow Shift+F for OpenSearch.
        let shift_f = press(
            Key::Character("f".into()),
            Key::Character("F".into()),
            None,
            Modifiers::COMMAND | Modifiers::SHIFT,
        );
        assert_eq!(key_binding(shift_f.clone(), ""), None);
        assert_eq!(panel_key_binding(shift_f), None);
        let plain_f = press(
            Key::Character("f".into()),
            Key::Character("f".into()),
            None,
            Modifiers::COMMAND,
        );
        assert_eq!(
            key_binding(plain_f.clone(), ""),
            Some(text_editor::Binding::Custom(Message::OpenSearch))
        );
        assert_eq!(
            panel_key_binding(plain_f),
            Some(text_editor::Binding::Custom(Message::OpenSearch))
        );

        // Toggle focus on: prose text, undo stack, and widget Tree state survive.
        type_str(&mut state, "line one");
        let text_before = state.editor.text();
        let can_undo_before = state.editor.can_undo();
        let mut tree = new_view_tree(&state);
        assert_eq!(tree.children.len(), 3);
        let prose_addr = tree_state_addrs::<ProseWidgetState>(&tree)[0];
        assert!(focus_tree_state_addr::<ProseWidgetState>(
            &mut tree, prose_addr
        ));

        let _ = update(&mut state, Message::ToggleFocusMode);
        assert!(state.focus_mode);
        assert_eq!(state.editor.text(), text_before);
        assert_eq!(state.editor.can_undo(), can_undo_before);
        diff_view_tree(&mut tree, &state);
        assert_eq!(tree.children.len(), 3);
        assert_eq!(
            tree_state_addrs::<ProseWidgetState>(&tree),
            vec![prose_addr],
            "focus mode toggle must not recreate prose widget state"
        );
        assert_eq!(
            focused_tree_state_count::<ProseWidgetState>(&tree),
            1,
            "prose keeps focus when toggling focus mode in view tree"
        );

        // Editing and Undo still work inside focus mode.
        type_str(&mut state, " more");
        assert_eq!(state.editor.text(), format!("{text_before} more"));
        // `type_str` inserts one character per action, so undo once per char.
        for _ in 0.." more".chars().count() {
            let _ = update(&mut state, Message::Undo);
        }
        assert_eq!(state.editor.text(), text_before);

        // Stored panel flags survive focus mode; effective visibility hides them.
        state.show_binder = true;
        state.show_inspector = false;
        assert!(state.focus_mode);
        let binder_eff = state.show_binder && !state.focus_mode;
        let inspector_eff = state.show_inspector && !state.focus_mode;
        assert!(!binder_eff && !inspector_eff);
        diff_view_tree(&mut tree, &state);
        assert_eq!(
            tree_state_addrs::<ProseWidgetState>(&tree),
            vec![prose_addr]
        );
        state.show_binder = true;
        state.show_inspector = false;

        // Clicking Binder while in focus mode exits focus mode and opens binder.
        let _ = update(&mut state, Message::ToggleBinder);
        assert!(!state.focus_mode);
        assert!(state.show_binder);

        // Clicking Info while in focus mode exits focus mode and opens info.
        state.show_inspector = false;
        let _ = update(&mut state, Message::ToggleFocusMode);
        assert!(state.focus_mode);
        let _ = update(&mut state, Message::ToggleInspector);
        assert!(!state.focus_mode);
        assert!(state.show_inspector);

        // Esc ladder steps: Library closes first, then Find, then Focus.
        state.focus_mode = true;
        state.search_open = true;
        let _ = update(&mut state, Message::OpenLibrary);
        assert!(state.library.open && !state.settings.open);
        let _ = update(&mut state, Message::CloseSearch);
        assert!(!state.library.open, "Esc 1 closes library");
        assert!(state.search_open && state.focus_mode);
        let _ = update(&mut state, Message::CloseSearch);
        assert!(!state.search_open, "Esc 2 closes Find");
        assert!(state.focus_mode);
        let _ = update(&mut state, Message::CloseSearch);
        assert!(!state.focus_mode, "Esc 3 exits focus mode");
        let _ = update(&mut state, Message::CloseSearch);
        assert!(
            !state.focus_mode && !state.search_open && !state.library.open && !state.settings.open
        );

        // Settings branch of ladder: Settings -> Find -> Focus.
        state.focus_mode = true;
        state.search_open = true;
        let _ = update(&mut state, Message::OpenSettings);
        assert!(state.settings.open);
        let _ = update(&mut state, Message::CloseSearch);
        assert!(!state.settings.open && state.search_open && state.focus_mode);
        let _ = update(&mut state, Message::CloseSearch);
        assert!(!state.search_open && state.focus_mode);
        let _ = update(&mut state, Message::CloseSearch);
        assert!(!state.focus_mode);

        // focus_active_range covers caret line and selection anchor line.
        state.editor = EditorState::from_text("l0\nl1\nl2\nl3");
        state.focus_mode = false;
        assert_eq!(focus_active_range(&state), None);
        state.focus_mode = true;
        state
            .editor
            .move_caret(text_editor::Position { line: 2, column: 1 });
        assert_eq!(focus_active_range(&state), Some((2, 2)));
        state.editor.select_range(
            text_editor::Position { line: 0, column: 0 },
            text_editor::Position { line: 2, column: 2 },
        );
        assert_eq!(focus_active_range(&state), Some((0, 2)));

        shutdown(&mut state);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn settings_focus_controls_persist_and_preview_live() {
        let (root, paths) = test_workspace("focus-settings-ui");
        let mut state = init_state(paths.clone(), None).unwrap();
        let mut tree = new_view_tree(&state);
        let prose_addr = tree_state_addrs::<ProseWidgetState>(&tree)[0];

        let _ = update(&mut state, Message::OpenSettings);
        assert!(state.settings.open);
        let _ = update(
            &mut state,
            Message::ThemeSubTabSelected(settings::ThemeSubTab::Layout),
        );
        assert!(state.settings.config_hint.is_none());
        let _ = update(
            &mut state,
            Message::ThemeSliderChanged(settings::ThemeSlider::FocusDim, 0.25),
        );
        assert!((state.theme.ui.focus_dim - 0.25).abs() < f32::EPSILON);
        assert!((state.settings.draft.ui.focus_dim - 0.25).abs() < f32::EPSILON);

        let _ = update(&mut state, Message::ThemeFocusModeToggled(true));
        assert!(state.theme.ui.focus_mode && state.settings.draft.ui.focus_mode);
        assert!(
            state.focus_mode,
            "settings theme focus checkbox previews live"
        );

        // Theme slider + focus preview keep prose widget state intact.
        diff_view_tree(&mut tree, &state);
        assert_eq!(tree.children.len(), 3);
        assert_eq!(
            tree_state_addrs::<ProseWidgetState>(&tree),
            vec![prose_addr]
        );

        let _ = update(&mut state, Message::ThemeFocusModeToggled(false));
        assert!(!state.focus_mode && !state.theme.ui.focus_mode);

        // Config saves live without touching theme draft save state.
        assert!(!state.config.focus_mode_by_default);
        let _ = update(&mut state, Message::FocusModeDefaultToggled(true));
        assert!(state.config.focus_mode_by_default);
        assert!(
            AppConfig::load(&paths.config_file())
                .unwrap()
                .focus_mode_by_default,
            "FocusModeDefaultToggled must write config.toml immediately"
        );
        let _ = update(&mut state, Message::FocusModeDefaultToggled(false));
        assert!(!state.config.focus_mode_by_default);
        assert!(
            !AppConfig::load(&paths.config_file())
                .unwrap()
                .focus_mode_by_default
        );

        // Ctrl+L while Settings is open switches to Library (closes Settings).
        assert_eq!(
            global_key_event(
                global_key(Key::Character("l".into()), Modifiers::COMMAND),
                iced::event::Status::Ignored,
                iced::window::Id::unique(),
            ),
            Some(Message::ToggleLibrary)
        );
        let _ = update(&mut state, Message::ToggleLibrary);
        assert!(state.library.open && !state.settings.open);

        shutdown(&mut state);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn library_modal_navigation_open_flush_missing_and_remove_safety() {
        let (root, paths) = test_workspace("library-modal");
        let mut state = init_state(paths.clone(), None).unwrap();
        let alpha_tux = root.join("Alpha.tux");
        assert!(!alpha_tux.exists());
        type_str(&mut state, "alpha body");
        let _ = update(&mut state, Message::SaveAsPicked(Some(alpha_tux.clone())));
        assert_eq!(state.tux_path.as_deref(), Some(alpha_tux.as_path()));
        assert!(alpha_tux.is_file() && state.autosave.is_some());

        // Create a second project file on disk and switch to it via New + Save As.
        let beta_tux = root.join("Beta.tux");
        let _ = update(&mut state, Message::New);
        assert!(state.tux_path.is_none() && state.autosave.is_none());
        type_str(&mut state, "beta initial");
        let _ = update(&mut state, Message::SaveAsPicked(Some(beta_tux.clone())));
        assert_eq!(state.tux_path.as_deref(), Some(beta_tux.as_path()));

        // Seed a missing-file entry in recent.json.
        let ghost_tux = root.join("ghost.tux");
        let ghost_txt = tuxcriba_storage::twin_path_for(&ghost_tux);
        {
            let mut recent = RecentFiles::load(&paths.recent_file()).unwrap();
            recent
                .record(&Project::new("Ghost Story"), &ghost_tux, 50)
                .unwrap();
            recent.save(&paths.recent_file()).unwrap();
        }
        assert!(!ghost_tux.exists());

        // Open via Ctrl+L message; close via ToggleLibrary.
        let mut tree = new_view_tree(&state);
        let prose_addr = tree_state_addrs::<ProseWidgetState>(&tree)[0];
        let _ = update(&mut state, Message::ToggleLibrary);
        assert!(state.library.open);
        diff_view_tree(&mut tree, &state);
        assert_eq!(tree.children.len(), 3);
        assert_eq!(
            tree_state_addrs::<ProseWidgetState>(&tree),
            vec![prose_addr],
            "opening library must not recreate prose widget"
        );
        assert_eq!(
            tree_state_addrs::<InputWidgetState>(&tree.children[2]).len(),
            1,
            "open library overlay has exactly one filter text_input"
        );
        let _ = update(&mut state, Message::LibraryFilterChanged("beta".into()));
        diff_view_tree(&mut tree, &state);
        assert_eq!(
            tree_state_addrs::<ProseWidgetState>(&tree),
            vec![prose_addr]
        );
        let _ = update(&mut state, Message::LibraryFilterChanged(String::new()));

        // Entries: Ghost Story has missing badge; initial selection is non-missing.
        assert_eq!(state.library.entries.len(), 3);
        assert!(state
            .library
            .entries
            .iter()
            .any(|e| e.path == ghost_tux && e.missing));
        let selected = state
            .library
            .selected_entry_index()
            .expect("non-missing MRU entry selected on open");
        assert!(
            !state.library.entries[selected].missing,
            "selected library entry should not be missing"
        );

        // Global Up/Down emit library selection messages, and update ignores
        // them once library is closed (so prose cursor keys keep working).
        assert_eq!(
            global_key_event(
                global_key(Key::Named(key::Named::ArrowDown), Modifiers::empty()),
                iced::event::Status::Ignored,
                iced::window::Id::unique(),
            ),
            Some(Message::LibrarySelectNext)
        );
        assert_eq!(
            global_key_event(
                global_key(Key::Named(key::Named::ArrowUp), Modifiers::empty()),
                iced::event::Status::Ignored,
                iced::window::Id::unique(),
            ),
            Some(Message::LibrarySelectPrev)
        );

        let sel_before = state.library.selected_entry_index();
        let _ = update(&mut state, Message::LibrarySelectNext);
        assert_ne!(state.library.selected_entry_index(), sel_before);
        let _ = update(&mut state, Message::LibrarySelectNext);
        let bottom = state.library.selected_entry_index();
        let _ = update(&mut state, Message::LibrarySelectNext);
        assert_eq!(
            state.library.selected_entry_index(),
            bottom,
            "clamped at bottom"
        );
        for _ in 0..5 {
            let _ = update(&mut state, Message::LibrarySelectPrev);
        }
        assert_eq!(
            state.library.selected_entry_index(),
            Some(0),
            "clamped at top"
        );

        // Background messages are blocked while library modal is open.
        let body_before = state.editor.text();
        let focus_before = state.focus_mode;
        for msg in [
            Message::Typed('Z'),
            Message::Undo,
            Message::Save,
            Message::OpenPicked(Some(alpha_tux.clone())),
            Message::New,
            Message::ToggleFocusMode,
            Message::OpenSearch,
            Message::ToggleBinder,
        ] {
            let _ = update(&mut state, msg);
        }
        assert_eq!(state.editor.text(), body_before);
        assert_eq!(state.focus_mode, focus_before);
        assert!(!state.search_open);
        assert!(!root.join("blocked-new.tux").exists());
        assert_eq!(state.tux_path.as_deref(), Some(beta_tux.as_path()));
        assert!(!ghost_tux.exists());

        // Enter on selected entry opens it. Select Alpha and press Enter.
        let alpha_idx = state
            .library
            .entries
            .iter()
            .position(|e| e.path.file_name() == alpha_tux.file_name())
            .unwrap();
        state.library.select_entry_index(alpha_idx);
        let _ = update(&mut state, Message::LibraryOpenSelected);
        assert!(!state.library.open, "opening a valid entry closes library");
        assert_eq!(
            state.tux_path.as_deref().and_then(|p| p.file_name()),
            alpha_tux.file_name()
        );

        // Missing entry: never opens, never creates file, keeps current open.
        let _ = update(&mut state, Message::ToggleLibrary);
        assert!(state.library.open);
        let ghost_idx = state
            .library
            .entries
            .iter()
            .position(|e| e.path == ghost_tux)
            .unwrap();
        let cur_tux_before = state.tux_path.clone();
        let cur_body_before = state.editor.text();
        let _ = update(&mut state, Message::LibraryOpenIndex(ghost_idx));
        assert!(state.library.open, "library stays open on missing file");
        assert_eq!(state.tux_path, cur_tux_before);
        assert_eq!(state.editor.text(), cur_body_before);
        assert!(!ghost_tux.exists(), "missing .tux must not be created");
        assert!(!ghost_txt.exists(), "missing .txt twin must not be created");
        assert!(state.library.status.is_some());
        assert!(state.library.entries[ghost_idx].missing);

        // Remove the REAL Beta entry from library: recent.json loses it, files stay.
        let beta_idx = state
            .library
            .entries
            .iter()
            .position(|e| e.path.file_name() == beta_tux.file_name())
            .unwrap();
        let _ = update(&mut state, Message::LibraryRemoveIndex(beta_idx));
        assert!(beta_tux.is_file(), "Remove must NEVER delete .tux");
        assert!(
            tuxcriba_storage::twin_path_for(&beta_tux).is_file(),
            "Remove must NEVER delete .txt twin"
        );
        assert!(!state.library.entries.iter().any(|e| e.path == beta_tux));
        let disk_recent = RecentFiles::load(&paths.recent_file()).unwrap();
        assert!(!disk_recent.entries.iter().any(|e| e.path == beta_tux));
        assert!(!disk_recent.entries.is_empty());

        // Switch back to Beta via OpenPicked so we can prove library open flushes
        // unsaved current edits before switching to Alpha.
        let _ = update(&mut state, Message::CloseLibrary);
        assert!(!state.library.open);
        // Up/Down now ignored by library handler.
        let _ = update(&mut state, Message::LibrarySelectPrev);
        let _ = update(&mut state, Message::LibrarySelectNext);

        let _ = update(&mut state, Message::OpenPicked(Some(beta_tux.clone())));
        assert_eq!(state.tux_path.as_deref(), Some(beta_tux.as_path()));
        type_str(&mut state, " FLUSH-ME-LATER");
        // Confirm unsaved text is NOT yet on disk before library open:
        let marker = "FLUSHED-BY-LIBRARY";
        type_str(&mut state, marker);
        let (before_proj, _) = load_project(&beta_tux).unwrap();
        let before_saved = before_proj.documents().next().unwrap().body.clone();
        assert!(
            !before_saved.contains(marker),
            "marker must still be unsaved in memory before library open (autosave disabled)"
        );

        let _ = update(&mut state, Message::ToggleLibrary);
        assert!(state.library.open);
        let alpha_idx2 = state
            .library
            .entries
            .iter()
            .position(|e| e.path.file_name() == alpha_tux.file_name())
            .unwrap();
        let _ = update(&mut state, Message::LibraryOpenIndex(alpha_idx2));
        assert!(!state.library.open);
        assert_eq!(
            state.tux_path.as_deref().and_then(|p| p.file_name()),
            alpha_tux.file_name()
        );
        assert!(
            state.autosave.is_some(),
            "autosave running for new manuscript"
        );

        let (after_proj, report) = load_project(&beta_tux).unwrap();
        let after_body = &after_proj.documents().next().unwrap().body;
        assert!(
            after_body.contains(marker),
            "opening another manuscript from library must flush unsaved edits first"
        );
        assert_eq!(report.twin_status, TwinStatus::Match);
        let twin_text =
            std::fs::read_to_string(tuxcriba_storage::twin_path_for(&beta_tux)).unwrap();
        assert!(twin_text.contains(marker));
        assert!(alpha_tux.exists() && beta_tux.exists());

        shutdown(&mut state);
        let _ = std::fs::remove_dir_all(root);
    }
    #[test]
    fn startup_unsaved_first_save_and_recent_reopen() {
        let (root, paths) = test_workspace("startup-unsaved");
        let mut state = init_state(paths.clone(), None).unwrap();
        assert!(state.tux_path.is_none());
        assert!(state.autosave.is_none());
        assert_eq!(state.save_state, SaveState::Clean);
        assert!(state.editor.text().is_empty());
        assert_eq!(
            save_label(&state.save_state, state.tux_path.is_some()),
            "Not saved yet"
        );
        assert!(!paths.recent_file().exists());
        assert!(!root.join("Untitled.tux").exists());
        assert!(!root.join("Untitled.txt").exists());

        // Typing in the unsaved manuscript never writes .tux/.txt or recent.json.
        type_str(&mut state, "First words");
        assert_eq!(active_body(&state), "First words");
        assert_eq!(save_label(&state.save_state, false), "Not saved yet");
        assert!(!paths.recent_file().exists());
        assert!(!root.join("Untitled.tux").exists());
        assert!(!root.join("Untitled.txt").exists());

        // Ctrl+S opens Save As; cancelling leaves everything unsaved and intact.
        let task = update(&mut state, Message::Save);
        drop(task);
        assert!(state.tux_path.is_none() && state.autosave.is_none());
        let _ = update(&mut state, Message::SaveAsPicked(None));
        assert_eq!(state.editor.text(), "First words");
        assert!(!paths.recent_file().exists());

        // Confirming Save As writes .tux + .txt, starts autosave and records recent.
        let first_tux = root.join("First.tux");
        let _ = update(&mut state, Message::SaveAsPicked(Some(first_tux.clone())));
        assert_eq!(state.tux_path.as_deref(), Some(first_tux.as_path()));
        assert!(state.autosave.is_some());
        assert!(first_tux.is_file());
        assert!(tuxcriba_storage::twin_path_for(&first_tux).is_file());
        assert!(paths.recent_file().is_file());
        shutdown(&mut state);
        drop(state);

        // Restart with no explicit file reopens first non-missing recent entry.
        {
            let mut recent = RecentFiles::load(&paths.recent_file()).unwrap();
            recent
                .record(&Project::new("Ghost"), &root.join("missing-ghost.tux"), 10)
                .unwrap();
            recent.save(&paths.recent_file()).unwrap();
        }
        let mut reopened = init_state(paths.clone(), None).unwrap();
        assert_eq!(
            reopened.tux_path.as_deref().and_then(|p| p.file_name()),
            Some(first_tux.file_name().unwrap())
        );
        assert_eq!(reopened.editor.text(), "First words");
        assert!(reopened.autosave.is_some());
        shutdown(&mut reopened);
        drop(reopened);

        // Explicit CLI initial_file wins over recent entries.
        let explicit_tux = root.join("Explicit.tux");
        let mut explicit_proj = Project::new("Explicit");
        if let Some(BinderNode::Document(doc)) = explicit_proj.binder.first_mut() {
            doc.body = "explicit body".to_string();
        }
        let seed_cfg = AppConfig {
            autosave_seconds: 3600,
            ..AppConfig::default()
        };
        ProjectStore::new(&explicit_tux, paths.clone(), seed_cfg)
            .save(&explicit_proj, "seed")
            .unwrap();
        let mut explicit_state = init_state(paths.clone(), Some(explicit_tux.clone())).unwrap();
        assert_eq!(
            explicit_state.tux_path.as_deref(),
            Some(explicit_tux.as_path())
        );
        assert_eq!(explicit_state.editor.text(), "explicit body");
        shutdown(&mut explicit_state);
        drop(explicit_state);

        // Recent containing ONLY a missing file falls back to fresh unsaved project.
        let (root2, paths2) = test_workspace("startup-only-ghost");
        {
            let mut recent = RecentFiles::default();
            recent
                .record(&Project::new("Ghost"), &root2.join("gone.tux"), 10)
                .unwrap();
            recent.save(&paths2.recent_file()).unwrap();
        }
        let ghost_state = init_state(paths2.clone(), None).unwrap();
        assert!(ghost_state.tux_path.is_none() && ghost_state.autosave.is_none());
        assert!(!root2.join("Untitled.tux").exists());
        assert!(!root2.join("gone.tux").exists());
        drop(ghost_state);

        let _ = std::fs::remove_dir_all(root);
        let _ = std::fs::remove_dir_all(root2);
    }

    #[test]
    fn unsaved_protection_cancel_confirm_new_open_close_library() {
        let (root, paths) = test_workspace("unsaved-guard");
        let mut state = init_state(paths.clone(), None).unwrap();
        type_str(&mut state, "precious draft");

        // Cancel keeps current text/project for New, OpenPicked and CloseRequested.
        let target_tux = root.join("Target.tux");
        let mut target_proj = Project::new("Target");
        if let Some(BinderNode::Document(doc)) = target_proj.binder.first_mut() {
            doc.body = "target body".to_string();
        }
        let seed_cfg = AppConfig {
            autosave_seconds: 3600,
            ..AppConfig::default()
        };
        ProjectStore::new(&target_tux, paths.clone(), seed_cfg.clone())
            .save(&target_proj, "seed")
            .unwrap();

        let win = iced::window::Id::unique();
        for msg in [
            Message::New,
            Message::OpenPicked(Some(target_tux.clone())),
            Message::CloseRequested(win),
        ] {
            let _ = update(&mut state, msg);
            assert!(
                state.pending_after_save.is_some(),
                "expected Save As prompt"
            );
            assert_eq!(state.editor.text(), "precious draft");
            assert!(state.tux_path.is_none());
            let _ = update(&mut state, Message::SaveAsPicked(None));
            assert!(state.pending_after_save.is_none());
            assert_eq!(state.editor.text(), "precious draft");
            assert!(state.tux_path.is_none());
        }
        assert!(!root.join("Untitled.tux").exists());

        // Confirm Save As then New: old draft saved to picked path, editor reset unsaved.
        let _ = update(&mut state, Message::New);
        assert!(state.pending_after_save.is_some());
        let rescued = root.join("Rescued.tux");
        let _ = update(&mut state, Message::SaveAsPicked(Some(rescued.clone())));
        assert!(state.pending_after_save.is_none());
        assert!(state.tux_path.is_none() && state.autosave.is_none());
        assert!(state.editor.text().is_empty());
        let (saved_old, report) = load_project(&rescued).unwrap();
        assert_eq!(saved_old.documents().next().unwrap().body, "precious draft");
        assert_eq!(report.twin_status, TwinStatus::Match);

        // Confirm Save As then Open: draft saved to rescue path, target opened.
        type_str(&mut state, "unsaved before open");
        let _ = update(&mut state, Message::OpenPicked(Some(target_tux.clone())));
        assert!(state.pending_after_save.is_some());
        assert_eq!(state.tux_path, None);
        assert_eq!(state.editor.text(), "unsaved before open");
        let before_open_rescue = root.join("BeforeOpen.tux");
        let _ = update(
            &mut state,
            Message::SaveAsPicked(Some(before_open_rescue.clone())),
        );
        assert_eq!(state.tux_path.as_deref(), Some(target_tux.as_path()));
        assert_eq!(state.editor.text(), "target body");
        assert!(state.autosave.is_some());
        let (rescued_proj, _) = load_project(&before_open_rescue).unwrap();
        assert_eq!(
            rescued_proj.documents().next().unwrap().body,
            "unsaved before open"
        );
        shutdown(&mut state);

        // Library open on an unsaved dirty manuscript prompts and keeps library open.
        let _ = update(&mut state, Message::New);
        type_str(&mut state, "lib draft");
        let _ = update(&mut state, Message::OpenLibrary);
        assert!(state.library.open);
        // Ensure target is in library entries and find its visible index.
        {
            let mut recent = RecentFiles::load(&paths.recent_file()).unwrap();
            recent.record(&target_proj, &target_tux, 50).unwrap();
            recent.save(&paths.recent_file()).unwrap();
        }
        let _ = update(&mut state, Message::CloseLibrary);
        let _ = update(&mut state, Message::OpenLibrary);
        let target_idx = state
            .library
            .entries
            .iter()
            .position(|e| e.path.file_name() == target_tux.file_name())
            .expect("target in library entries");

        let _ = update(&mut state, Message::LibraryOpenIndex(target_idx));
        assert!(state.pending_after_save.is_some());
        assert!(
            state.library.open,
            "library stays open during Save As prompt"
        );
        // Cancel via SaveAsPicked(None) must not be swallowed by modal guard.
        let _ = update(&mut state, Message::SaveAsPicked(None));
        assert!(state.pending_after_save.is_none());
        assert!(state.library.open);
        assert_eq!(state.editor.text(), "lib draft");
        assert!(state.tux_path.is_none());

        // Confirm via SaveAsPicked(Some) saves draft and then opens library entry.
        let _ = update(&mut state, Message::LibraryOpenIndex(target_idx));
        assert!(state.pending_after_save.is_some());
        let lib_rescue = root.join("LibRescue.tux");
        let _ = update(&mut state, Message::SaveAsPicked(Some(lib_rescue.clone())));
        assert!(state.pending_after_save.is_none());
        assert!(!state.library.open, "library closes after entry opened");
        assert_eq!(state.tux_path.as_deref(), Some(target_tux.as_path()));
        assert_eq!(state.editor.text(), "target body");
        let (lib_saved, _) = load_project(&lib_rescue).unwrap();
        assert_eq!(lib_saved.documents().next().unwrap().body, "lib draft");

        // Untouched fresh unsaved project needs no prompt for New or Close.
        let _ = update(&mut state, Message::New);
        assert!(state.tux_path.is_none() && state.editor.text().is_empty());
        let _ = update(&mut state, Message::New);
        assert!(
            state.pending_after_save.is_none(),
            "untouched empty project skips prompt"
        );
        assert!(state.editor.text().is_empty());

        // Delete on an unsaved project stays in memory and writes no files.
        type_str(&mut state, "only unsaved scene");
        let sole_id = state.active_doc_id.clone();
        let _ = update(&mut state, Message::SelectNode(sole_id.clone()));
        let _ = update(&mut state, Message::RequestDeleteNode);
        let _ = update(&mut state, Message::ConfirmDeleteNode);
        assert_eq!(state.tux_path, None);
        assert!(state.editor.text().is_empty());
        assert!(lock_project(&state.project).document(&sole_id).is_none());
        assert!(lock_project(&state.project).documents().count() >= 1);
        assert!(!root.join("Untitled.tux").exists());
        assert!(!root.join("Untitled.txt").exists());

        shutdown(&mut state);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn replace_current_and_all_undoable_scoped_and_separator_safe() {
        let (root, paths) = test_workspace("replace");
        let mut state = init_state(paths.clone(), None).unwrap();
        let a_id = state.active_doc_id.clone();
        type_str(&mut state, "cat dog cat CAT");

        let _ = update(&mut state, Message::NewScene);
        let b_id = state.active_doc_id.clone();
        type_str(&mut state, "cat and bird");

        let _ = update(&mut state, Message::NewScene);
        type_str(&mut state, "bird");

        // Ctrl+H / toolbar OpenReplace opens search + replace row.
        assert_eq!(
            global_key_event(
                global_key(Key::Character("h".into()), Modifiers::COMMAND),
                iced::event::Status::Captured,
                iced::window::Id::unique(),
            ),
            Some(Message::OpenReplace)
        );
        let _ = update(&mut state, Message::OpenReplace);
        assert!(state.search_open && state.replace_open);

        // Empty query and identical replacement are guarded without edits.
        let _ = update(&mut state, Message::ReplaceAll);
        assert_eq!(state.editor.text(), "bird");
        let _ = update(&mut state, Message::SearchQueryChanged("cat".into()));
        let _ = update(&mut state, Message::ReplaceTextChanged("cat".into()));
        let _ = update(&mut state, Message::ReplaceCurrent);
        assert_eq!(doc_body(&state, &a_id), "cat dog cat CAT");
        assert!(state.notice.as_deref().unwrap_or("").contains("identical"));

        // Scene mode Replace All touches ONLY the active scene's view.
        let _ = update(&mut state, Message::SelectNode(a_id.clone()));
        let _ = update(&mut state, Message::ReplaceTextChanged("feline".into()));
        let _ = update(&mut state, Message::SearchQueryChanged("cat".into()));
        let _ = update(&mut state, Message::ReplaceAll);
        assert_eq!(state.editor.text(), "feline dog feline feline");
        assert_eq!(doc_body(&state, &a_id), "feline dog feline feline");
        assert_eq!(doc_body(&state, &b_id), "cat and bird");
        assert_eq!(state.notice.as_deref(), Some("Replaced 3 occurrence(s)"));

        // One Ctrl+Z / Undo reverts the entire Replace All; one Redo restores it.
        let _ = update(&mut state, Message::Undo);
        assert_eq!(state.editor.text(), "cat dog cat CAT");
        assert_eq!(doc_body(&state, &a_id), "cat dog cat CAT");
        let _ = update(&mut state, Message::Redo);
        assert_eq!(state.editor.text(), "feline dog feline feline");
        let _ = update(&mut state, Message::Undo);
        assert_eq!(state.editor.text(), "cat dog cat CAT");

        // ReplaceCurrent replaces one match (case-sensitive), selects next, one undo.
        if !state.case_sensitive {
            let _ = update(&mut state, Message::SearchCaseToggled);
        }
        assert!(state.case_sensitive);
        state
            .editor
            .move_caret(text_editor::Position { line: 0, column: 0 });
        let _ = update(&mut state, Message::ReplaceTextChanged("kitten".into()));
        let _ = update(&mut state, Message::ReplaceCurrent);
        assert_eq!(state.editor.text(), "kitten dog cat CAT");
        assert_eq!(state.notice.as_deref(), Some("Replaced 1 occurrence"));
        assert_eq!(
            selected_bytes(&state).map(|(_, _, s)| s),
            Some("cat".to_string())
        );
        let _ = update(&mut state, Message::Undo);
        assert_eq!(state.editor.text(), "cat dog cat CAT");

        // Scrivenings scope: separators never match or change; multi-scene
        // Replace All undoes and redoes in exactly one step per scene body set.
        if state.case_sensitive {
            let _ = update(&mut state, Message::SearchCaseToggled);
        }
        assert!(!state.case_sensitive);
        let _ = update(&mut state, Message::SetEditorMode(EditorMode::Scrivenings));
        let sep = tuxcriba_core::SCRIVENING_SEPARATOR;

        let text_before_stars = state.editor.text();
        let _ = update(&mut state, Message::SearchQueryChanged("***".into()));
        let _ = update(&mut state, Message::ReplaceTextChanged("XXX".into()));
        let _ = update(&mut state, Message::ReplaceAll);
        assert_eq!(state.editor.text(), text_before_stars);
        assert!(state.editor.text().contains(sep));

        let before_bodies = all_bodies(&state);
        let before_text = state.editor.text();
        let _ = update(&mut state, Message::SearchQueryChanged("cat".into()));
        let _ = update(&mut state, Message::ReplaceTextChanged("owl".into()));
        let _ = update(&mut state, Message::ReplaceAll);
        assert_eq!(state.notice.as_deref(), Some("Replaced 4 occurrence(s)"));
        assert_eq!(state.mode, EditorMode::Scrivenings);
        assert_eq!(state.scrivening.text, state.editor.text());
        assert_eq!(doc_body(&state, &a_id), "owl dog owl owl");
        assert_eq!(doc_body(&state, &b_id), "owl and bird");
        assert!(state.editor.text().contains(sep));

        let _ = update(&mut state, Message::Undo);
        assert_eq!(all_bodies(&state), before_bodies);
        assert_eq!(state.editor.text(), before_text);
        assert_eq!(state.scrivening.text, state.editor.text());

        let _ = update(&mut state, Message::Redo);
        assert_eq!(doc_body(&state, &a_id), "owl dog owl owl");
        assert_eq!(doc_body(&state, &b_id), "owl and bird");
        assert!(state.editor.text().contains(sep));

        // Normal typing followed by Replace All still undoes cleanly in 2 steps.
        state
            .editor
            .move_caret(text_editor::Position { line: 0, column: 2 });
        let _ = update(
            &mut state,
            Message::Edit(text_editor::Action::Edit(text_editor::Edit::Insert('!'))),
        );
        let after_bang = all_bodies(&state);
        let _ = update(&mut state, Message::SearchQueryChanged("bird".into()));
        let _ = update(&mut state, Message::ReplaceTextChanged("finch".into()));
        let _ = update(&mut state, Message::ReplaceAll);
        assert_eq!(doc_body(&state, &b_id), "owl and finch");
        let _ = update(&mut state, Message::Undo);
        assert_eq!(all_bodies(&state), after_bang);
        let _ = update(&mut state, Message::Undo);
        assert_eq!(doc_body(&state, &a_id), "owl dog owl owl");

        shutdown(&mut state);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn tab_and_shift_tab_indent_outdent_via_update() {
        let (root, paths) = test_workspace("tab-indent");
        let mut state = init_state(paths, None).unwrap();

        // Default tab unit is a literal tab character.
        let _ = update(&mut state, Message::IndentTab);
        assert_eq!(state.editor.text(), "\t");
        assert_eq!(active_body(&state), "\t");
        let _ = update(&mut state, Message::Undo);
        assert_eq!(state.editor.text(), "");
        let _ = update(&mut state, Message::Redo);
        assert_eq!(state.editor.text(), "\t");
        type_str(&mut state, "abc");
        let _ = update(&mut state, Message::OutdentTab);
        assert_eq!(state.editor.text(), "abc");

        // Spaces unit with custom width via General settings.
        let _ = update(&mut state, Message::OpenSettings);
        let _ = update(
            &mut state,
            Message::SettingsTabSelected(settings::SettingsTab::General),
        );
        let _ = update(&mut state, Message::TabUnitSelected(true));
        let _ = update(&mut state, Message::TabSizeInput("3".into()));
        let _ = update(&mut state, Message::CloseSettings);

        // Multi-line selection indents all selected lines in ONE undo step.
        state.editor = EditorState::from_text("one\ntwo\nthree");
        state.editor.select_range(
            text_editor::Position { line: 0, column: 0 },
            text_editor::Position { line: 1, column: 3 },
        );
        let _ = update(&mut state, Message::IndentTab);
        assert_eq!(state.editor.text(), "   one\n   two\nthree");
        assert_eq!(active_body(&state), "   one\n   two\nthree");
        let _ = update(&mut state, Message::Undo);
        assert_eq!(state.editor.text(), "one\ntwo\nthree");
        let _ = update(&mut state, Message::Redo);
        assert_eq!(state.editor.text(), "   one\n   two\nthree");

        // Outdent removes up to tab_width leading spaces on selected lines.
        state.editor.select_range(
            text_editor::Position { line: 0, column: 0 },
            text_editor::Position { line: 2, column: 5 },
        );
        let _ = update(&mut state, Message::OutdentTab);
        assert_eq!(state.editor.text(), "one\ntwo\nthree");
        let _ = update(&mut state, Message::Undo);
        assert_eq!(state.editor.text(), "   one\n   two\nthree");

        // Scrivenings: indentation never touches separator lines and undo is one step.
        reset_to_unsaved_project(&mut state);
        type_str(&mut state, "alpha\nbeta");
        let _ = update(&mut state, Message::NewScene);
        type_str(&mut state, "gamma");
        let _ = update(&mut state, Message::SetEditorMode(EditorMode::Scrivenings));
        let before_scriv = state.editor.text();
        let bodies_before = all_bodies(&state);
        state.editor.select_range(
            text_editor::Position { line: 0, column: 0 },
            text_editor::Position { line: 5, column: 5 },
        );
        let _ = update(&mut state, Message::IndentTab);
        let after_text = state.editor.text();
        assert_eq!(
            doc_body(&state, &state.scrivening.spans[0].doc_id),
            "   alpha\n   beta"
        );
        let bodies_after = all_bodies(&state);
        assert_eq!(bodies_after[1].1, "   gamma");
        assert!(after_text.contains(tuxcriba_core::SCRIVENING_SEPARATOR));
        assert_eq!(
            state.scrivening.spans.len(),
            2,
            "span count unchanged by indentation"
        );
        let _ = update(&mut state, Message::Undo);
        assert_eq!(all_bodies(&state), bodies_before);
        assert_eq!(state.editor.text(), before_scriv);

        shutdown(&mut state);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn zoom_shortcuts_clamp_persist_and_reset() {
        let (root, paths) = test_workspace("zoom");
        let mut state = init_state(paths.clone(), None).unwrap();
        let start_size = state.theme.typography.font_size;

        let _ = update(&mut state, Message::ZoomIn);
        assert_eq!(state.theme.typography.font_size, start_size + 1.0);
        assert_eq!(state.config.editor_font_size, Some(start_size + 1.0));
        assert_eq!(
            AppConfig::load(&paths.config_file())
                .unwrap()
                .editor_font_size,
            Some(start_size + 1.0)
        );

        let _ = update(&mut state, Message::ZoomOut);
        let _ = update(&mut state, Message::ZoomOut);
        assert_eq!(state.theme.typography.font_size, start_size - 1.0);

        // Clamp upper (48) and lower (8) bounds.
        for _ in 0..80 {
            let _ = update(&mut state, Message::ZoomIn);
        }
        assert_eq!(state.theme.typography.font_size, 48.0);
        assert_eq!(state.config.editor_font_size, Some(48.0));
        for _ in 0..80 {
            let _ = update(&mut state, Message::ZoomOut);
        }
        assert_eq!(state.theme.typography.font_size, 8.0);
        assert_eq!(state.config.editor_font_size, Some(8.0));

        // Reset restores default theme typography font size.
        let default_size = Theme::default().typography.font_size.clamp(8.0, 48.0);
        let _ = update(&mut state, Message::ZoomReset);
        assert_eq!(state.theme.typography.font_size, default_size);
        assert_eq!(state.config.editor_font_size, Some(default_size));

        // Persists across restart via init_state.
        for _ in 0..5 {
            let _ = update(&mut state, Message::ZoomIn);
        }
        let expected_restart = state.theme.typography.font_size;
        shutdown(&mut state);
        drop(state);
        let mut state = init_state(paths.clone(), None).unwrap();
        assert_eq!(state.theme.typography.font_size, expected_restart);
        assert_eq!(state.config.editor_font_size, Some(expected_restart));

        // Settings font size input / slider also sync persisted zoom size.
        let _ = update(&mut state, Message::OpenSettings);
        let _ = update(&mut state, Message::FontSizeInputChanged("27".into()));
        assert_eq!(state.theme.typography.font_size, 27.0);
        assert_eq!(state.config.editor_font_size, Some(27.0));
        let _ = update(&mut state, Message::FontSizeInputChanged("abc".into()));
        assert_eq!(state.config.editor_font_size, Some(27.0));
        let _ = update(
            &mut state,
            Message::ThemeSliderChanged(settings::ThemeSlider::FontSize, 30.0),
        );
        assert_eq!(state.theme.typography.font_size, 30.0);
        assert_eq!(state.config.editor_font_size, Some(30.0));
        let _ = update(&mut state, Message::CloseSettings);

        // Switching theme clears override so theme's own font size governs.
        let paper_size = ThemeRegistry::builtin()
            .get("Paper")
            .map(|t| t.typography.font_size)
            .unwrap_or(18.0);
        let _ = update(&mut state, Message::ThemeSelected("Paper".into()));
        assert_eq!(state.theme.typography.font_size, paper_size);
        assert_eq!(state.config.editor_font_size, None);
        assert_eq!(
            AppConfig::load(&paths.config_file())
                .unwrap()
                .editor_font_size,
            None
        );

        shutdown(&mut state);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn theme_save_as_external_path_and_revert_and_extension() {
        let (root, paths) = test_workspace("theme-ext-save");
        let mut state = init_state(paths.clone(), None).unwrap();
        let _ = update(&mut state, Message::OpenSettings);
        let _ = update(
            &mut state,
            Message::SettingsTabSelected(settings::SettingsTab::Theme),
        );

        // Invalid theme names never open Save As or write files.
        let _ = update(&mut state, Message::ThemeNameInput("   ".into()));
        let _ = update(&mut state, Message::ThemeSave);
        assert!(state
            .settings
            .status
            .as_deref()
            .unwrap_or("")
            .contains("1-64"));

        // Never-pathed draft saves via ThemeSavePicked to a custom external folder;
        // extension is forced to .toml when missing.
        let _ = update(&mut state, Message::ThemeNameInput("External Ink".into()));
        let ext_dir = root.join("my-themes");
        let picked_without_ext = ext_dir.join("my-theme");
        let _ = update(
            &mut state,
            Message::ThemeSavePicked(Some(picked_without_ext)),
        );
        let expected_toml = ext_dir.join("my-theme.toml");
        assert!(expected_toml.is_file());
        assert_eq!(
            state.settings.theme_file_path.as_deref(),
            Some(expected_toml.as_path())
        );
        assert_eq!(state.theme.name, "External Ink");

        // Save to already-pathed external theme writes directly there (not themes/).
        let _ = update(
            &mut state,
            Message::ThemeSliderChanged(settings::ThemeSlider::FontSize, 26.0),
        );
        let _ = update(&mut state, Message::ThemeSave);
        let saved_external =
            Theme::from_toml(&std::fs::read_to_string(&expected_toml).unwrap()).unwrap();
        assert_eq!(saved_external.typography.font_size, 26.0);
        assert!(!paths.themes_dir().join("External Ink.toml").exists());

        // Unsaved edits revert from the backing external file on Revert.
        let _ = update(
            &mut state,
            Message::ThemeSliderChanged(settings::ThemeSlider::FontSize, 41.0),
        );
        assert_eq!(state.theme.typography.font_size, 41.0);
        let _ = update(&mut state, Message::ThemeRevert);
        assert_eq!(state.theme.typography.font_size, 26.0);
        assert_eq!(
            state.settings.theme_file_path.as_deref(),
            Some(expected_toml.as_path())
        );

        // Cancelled Save As on a new draft writes nothing and keeps draft.
        let _ = update(&mut state, Message::ThemeNew);
        assert!(state.settings.theme_file_path.is_none());
        let draft_name = state.theme.name.clone();
        let _ = update(&mut state, Message::ThemeSavePicked(None));
        assert!(!ext_dir.join(format!("{draft_name}.toml")).exists());
        assert_eq!(state.theme.name, draft_name);

        let _ = update(&mut state, Message::CloseSettings);
        shutdown(&mut state);
        let _ = std::fs::remove_dir_all(root);
    }
}
