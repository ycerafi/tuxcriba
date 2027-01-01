//! Binder tree, inspector, and search views for the writing window.
//!
//! These builders never hold a `project` lock while producing borrowed data:
//! `text_input` copies its value/placeholder and `text` receives owned `String`s,
//! so every widget outlives the short lock scope it was read under.

use iced::widget::{
    button, column, container, row, scrollable, text, text_editor, text_input, Space,
};
use iced::{Center, Element, Fill, Font, Length};
use tuxcriba_core::{BinderNode, Project};
use tuxcriba_theme::Theme;

use super::style::{
    accent_button_style, danger_button_style, panel_editor_style, selectable_row_button,
    surface_container, text_color, text_input_style, toolbar_button as toolbar_button_style,
};
use super::{inspector_target_id, panel_key_binding, EditorMode, Message, State};

const MAX_SEARCH_HITS_SHOWN: usize = 200;

pub(crate) const PROSE_EDITOR_ID: &str = "prose-editor";
pub(crate) const SEARCH_INPUT_ID: &str = "search-input";
pub(crate) const REPLACE_INPUT_ID: &str = "replace-input";
pub(crate) const NODE_TITLE_INPUT_ID: &str = "node-title-input";

pub(crate) fn toolbar_button<'a>(
    label: impl Into<String>,
    message: Option<Message>,
    theme: &Theme,
    ui_font: Font,
    ui_size: f32,
) -> Element<'a, Message> {
    button(text(label.into()).font(ui_font).size(ui_size))
        .on_press_maybe(message)
        .padding([4.0, 8.0])
        .style(toolbar_button_style(theme))
        .into()
}

pub(crate) fn styled_toolbar_button<'a>(
    label: impl Into<String>,
    message: Option<Message>,
    active: bool,
    theme: &Theme,
    ui_font: Font,
    ui_size: f32,
) -> Element<'a, Message> {
    let label = label.into();
    let base = button(text(label).font(ui_font).size(ui_size))
        .on_press_maybe(message)
        .padding([4.0, 8.0]);
    if active {
        base.style(accent_button_style(theme)).into()
    } else {
        base.style(toolbar_button_style(theme)).into()
    }
}

#[derive(Debug, Clone)]
pub(crate) struct BinderRowView {
    pub id: String,
    pub title: String,
    pub is_folder: bool,
    pub collapsed: bool,
    pub depth: usize,
}

pub(crate) fn collect_binder_rows(project: &Project) -> Vec<BinderRowView> {
    fn walk(nodes: &[BinderNode], depth: usize, out: &mut Vec<BinderRowView>) {
        for node in nodes {
            match node {
                BinderNode::Folder(folder) => {
                    out.push(BinderRowView {
                        id: folder.id.clone(),
                        title: folder.title.clone(),
                        is_folder: true,
                        collapsed: folder.collapsed,
                        depth,
                    });
                    if !folder.collapsed {
                        walk(&folder.children, depth + 1, out);
                    }
                }
                BinderNode::Document(doc) => out.push(BinderRowView {
                    id: doc.id.clone(),
                    title: doc.title.clone(),
                    is_folder: false,
                    collapsed: false,
                    depth,
                }),
            }
        }
    }
    let mut rows = Vec::new();
    walk(&project.binder, 0, &mut rows);
    // M8: chapters-only binder view - show only documents.
    rows.retain(|r| !r.is_folder);
    rows
}

fn one_line_flat(text: &str) -> String {
    text.chars()
        .map(|c| {
            if c == '\n' || c == '\r' || c == '\t' {
                ' '
            } else {
                c
            }
        })
        .collect()
}

fn truncate_chars(input: &str, max_chars: usize) -> String {
    let mut chars = input.chars();
    let mut out: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        out.push_str("...");
    }
    out
}

pub(crate) fn display_title(title: &str) -> String {
    if title.trim().is_empty() {
        "(Untitled)".to_string()
    } else {
        one_line_flat(title)
    }
}

pub(crate) fn binder_view(state: &State) -> Element<'_, Message> {
    let theme = &state.theme;
    let colors = theme.colors.clone();
    let ui_font = super::font_from_family(&theme.typography.ui_font_family);
    let ui_size = theme.typography.ui_font_size;
    let selected = state.selected_node_id.clone();
    let pending_delete = state.pending_delete_id.clone();

    let (rows, has_selection, delete_title) = {
        let project = state.project.lock().unwrap_or_else(|e| e.into_inner());
        let rows = collect_binder_rows(&project);
        let has_selection = selected
            .as_deref()
            .is_some_and(|id| project.node(id).is_some());
        let delete_title = pending_delete.as_deref().and_then(|id| {
            project
                .node(id)
                .map(|node| truncate_chars(&display_title(node.title()), 22))
        });
        (rows, has_selection, delete_title)
    };

    let mut children: Vec<Element<'_, Message>> = Vec::new();
    children.push(
        container(
            text("BINDER")
                .font(ui_font)
                .size(ui_size - 2.0)
                .style(text_color(colors.muted_text)),
        )
        .padding([6.0, 8.0])
        .width(Fill)
        .into(),
    );

    children.push(
        row![container(toolbar_button(
            "+ Chapter",
            Some(Message::NewScene),
            theme,
            ui_font,
            ui_size - 1.0,
        ))
        .width(Fill)
        .padding([0.0, 2.0]),]
        .width(Fill)
        .padding([0.0, 4.0])
        .into(),
    );

    fn binder_action_button(
        label: &str,
        msg: Message,
        enabled: bool,
        theme: &Theme,
    ) -> Element<'static, Message> {
        let ui_font = super::font_from_family(&theme.typography.ui_font_family);
        let ui_size = theme.typography.ui_font_size;
        container(
            button(text(label.to_string()).font(ui_font).size(ui_size - 1.0))
                .on_press_maybe(enabled.then_some(msg))
                .padding([4.0, 2.0])
                .width(Fill)
                .style(toolbar_button_style(theme)),
        )
        .width(Fill)
        .padding([0.0, 2.0])
        .into()
    }

    children.push(
        row![
            binder_action_button("↑", Message::MoveNodeUp, has_selection, theme),
            binder_action_button("↓", Message::MoveNodeDown, has_selection, theme),
            binder_action_button("←", Message::OutdentNode, has_selection, theme),
            binder_action_button("→", Message::IndentNode, has_selection, theme),
            binder_action_button("Del", Message::RequestDeleteNode, has_selection, theme),
        ]
        .width(Fill)
        .padding([4.0, 4.0])
        .into(),
    );

    if let (Some(_), Some(title)) = (pending_delete, delete_title) {
        let confirm = button(text("Delete").font(ui_font).size(ui_size - 1.0))
            .on_press(Message::ConfirmDeleteNode)
            .padding([4.0, 8.0])
            .style(danger_button_style(theme));
        let cancel = button(text("Cancel").font(ui_font).size(ui_size - 1.0))
            .on_press(Message::CancelDeleteNode)
            .padding([4.0, 8.0])
            .style(toolbar_button_style(theme));
        children.push(
            container(
                column![
                    text(format!("Delete '{title}'?"))
                        .font(ui_font)
                        .size(ui_size - 1.0)
                        .style(text_color(colors.warning)),
                    row![confirm, cancel].spacing(6).padding([4.0, 0.0]),
                ]
                .spacing(2),
            )
            .width(Fill)
            .padding(6.0)
            .style(surface_container(colors.surface, colors.warning, 4.0))
            .into(),
        );
    }

    let mut tree_rows: Vec<Element<'_, Message>> = Vec::new();
    // M8: "All" root read-only combined chapter replaces Scrivenings.
    let all_selected = state.mode == EditorMode::Scrivenings;
    tree_rows.push(
        button(text("All (read-only)").font(ui_font).size(ui_size - 1.0))
            .width(Fill)
            .on_press(Message::SetEditorMode(EditorMode::Scrivenings))
            .padding([4.0, 6.0])
            .style(selectable_row_button(theme, all_selected))
            .into(),
    );
    for row_view in rows {
        let is_selected = !all_selected && selected.as_deref() == Some(row_view.id.as_str());
        let indent = 4.0 + row_view.depth as f32 * 14.0;
        let max_label_chars = 24usize.saturating_sub(row_view.depth * 2).max(12);
        let label = truncate_chars(&display_title(&row_view.title), max_label_chars);

        let disclosure: Element<'_, Message> = if row_view.is_folder {
            button(
                text(if row_view.collapsed { "▸" } else { "▾" }.to_string())
                    .font(ui_font)
                    .size(ui_size - 1.0),
            )
            .on_press(Message::ToggleNodeCollapsed(row_view.id.clone()))
            .padding([3.0, 4.0])
            .style(selectable_row_button(theme, is_selected))
            .into()
        } else {
            text("").width(Length::Fixed(22.0)).into()
        };

        let title_button: Element<'_, Message> =
            button(text(label).font(ui_font).size(ui_size - 1.0))
                .width(Fill)
                .on_press(Message::SelectNode(row_view.id.clone()))
                .padding([4.0, 6.0])
                .style(selectable_row_button(theme, is_selected))
                .into();

        tree_rows.push(
            row![
                text("").width(Length::Fixed(indent)),
                disclosure,
                title_button
            ]
            .align_y(Center)
            .width(Fill)
            .into(),
        );
    }

    children.push(
        scrollable(column(tree_rows).spacing(1.0))
            .height(Fill)
            .into(),
    );

    container(column(children).spacing(2.0).width(Fill))
        .width(Length::Fixed(230.0))
        .height(Fill)
        .style(surface_container(colors.surface, colors.border, 0.0))
        .into()
}

enum InspectorData {
    Missing,
    All {
        chapter_count: usize,
        words: usize,
    },
    Folder {
        id: String,
        title: String,
        collapsed: bool,
        scene_count: usize,
    },
    Chapter {
        title: String,
        words: usize,
    },
}

fn labeled_input(
    label: &str,
    value: &str,
    placeholder: &str,
    on_input: fn(String) -> Message,
    with_id: bool,
    theme: &Theme,
) -> Element<'static, Message> {
    let ui_font = super::font_from_family(&theme.typography.ui_font_family);
    let ui_size = theme.typography.ui_font_size;
    let mut input = text_input(placeholder, value)
        .on_input(on_input)
        .font(ui_font)
        .size(ui_size)
        .padding([5.0, 7.0])
        .style(text_input_style(theme));
    if with_id {
        input = input.id(NODE_TITLE_INPUT_ID);
    }
    column![
        text(label.to_string())
            .font(ui_font)
            .size(ui_size - 2.0)
            .style(text_color(theme.colors.muted_text)),
        input,
    ]
    .spacing(3)
    .into()
}

pub(crate) fn inspector_view(state: &State) -> Element<'_, Message> {
    let theme = &state.theme;
    let colors = theme.colors.clone();
    let ui_font = super::font_from_family(&theme.typography.ui_font_family);
    let ui_size = theme.typography.ui_font_size;
    let modal_open = state.settings.open || state.library.open;

    let data = {
        let project = state.project.lock().unwrap_or_else(|e| e.into_inner());
        if state.mode == EditorMode::Scrivenings {
            InspectorData::All {
                chapter_count: project.scene_count(),
                words: project.word_count(),
            }
        } else {
            match inspector_target_id(
                &project,
                state.selected_node_id.as_deref(),
                &state.active_doc_id,
            )
            .and_then(|id| project.node(&id))
            {
                Some(BinderNode::Folder(folder)) => InspectorData::Folder {
                    id: folder.id.clone(),
                    title: folder.title.clone(),
                    collapsed: folder.collapsed,
                    scene_count: folder.documents().len(),
                },
                Some(BinderNode::Document(doc)) => InspectorData::Chapter {
                    title: doc.title.clone(),
                    words: doc.word_count(),
                },
                None => InspectorData::Missing,
            }
        }
    };

    let mut fields: Vec<Element<'_, Message>> = Vec::new();
    match data {
        InspectorData::All {
            chapter_count,
            words,
        } => {
            fields.push(
                text("ALL")
                    .font(ui_font)
                    .size(ui_size - 2.0)
                    .style(text_color(colors.muted_text))
                    .into(),
            );
            fields.push(
                text("All chapters (read-only)")
                    .font(ui_font)
                    .size(ui_size)
                    .style(text_color(colors.text))
                    .into(),
            );
            fields.push(
                text(format!("{chapter_count} chapters"))
                    .font(ui_font)
                    .size(ui_size - 2.0)
                    .style(text_color(colors.muted_text))
                    .into(),
            );
            fields.push(
                text(format!("{words} words"))
                    .font(ui_font)
                    .size(ui_size - 2.0)
                    .style(text_color(colors.muted_text))
                    .into(),
            );
        }
        InspectorData::Folder {
            id,
            title,
            collapsed,
            scene_count,
        } => {
            fields.push(
                text("FOLDER")
                    .font(ui_font)
                    .size(ui_size - 2.0)
                    .style(text_color(colors.muted_text))
                    .into(),
            );
            fields.push(labeled_input(
                "Title",
                &title,
                "Folder title",
                Message::RenameNodeTitle,
                true,
                theme,
            ));
            fields.push(
                text(format!("{scene_count} scenes"))
                    .font(ui_font)
                    .size(ui_size - 2.0)
                    .style(text_color(colors.muted_text))
                    .into(),
            );
            fields.push(toolbar_button(
                if collapsed {
                    "Expand folder"
                } else {
                    "Collapse folder"
                },
                Some(Message::ToggleNodeCollapsed(id.clone())),
                theme,
                ui_font,
                ui_size - 1.0,
            ));
        }
        InspectorData::Chapter { title, words } => {
            fields.push(
                text("CHAPTER")
                    .font(ui_font)
                    .size(ui_size - 2.0)
                    .style(text_color(colors.muted_text))
                    .into(),
            );
            fields.push(labeled_input(
                "Title",
                &title,
                "Chapter title",
                Message::RenameNodeTitle,
                true,
                theme,
            ));
            fields.push(
                column![
                    text("Synopsis")
                        .font(ui_font)
                        .size(ui_size - 2.0)
                        .style(text_color(colors.muted_text)),
                    text_editor(&state.synopsis)
                        .placeholder("Synopsis...")
                        .font(ui_font)
                        .size(ui_size)
                        .height(Length::Fixed(110.0))
                        .padding([5.0, 7.0])
                        .on_action(Message::SynopsisEdited)
                        .key_binding(move |press| {
                            if modal_open {
                                None
                            } else {
                                panel_key_binding(press)
                            }
                        })
                        .style(panel_editor_style(theme)),
                ]
                .spacing(3)
                .into(),
            );

            fields.push(
                text(format!("{words} words in chapter"))
                    .font(ui_font)
                    .size(ui_size - 2.0)
                    .style(text_color(colors.muted_text))
                    .into(),
            );
        }
        InspectorData::Missing => {
            fields.push(
                text("No node selected")
                    .font(ui_font)
                    .size(ui_size)
                    .style(text_color(colors.muted_text))
                    .into(),
            );
        }
    }

    container(scrollable(column(fields).spacing(10.0).width(Fill)).height(Fill))
        .width(Length::Fixed(250.0))
        .height(Fill)
        .padding(10.0)
        .style(surface_container(colors.surface, colors.border, 0.0))
        .into()
}

pub(crate) fn search_panel(state: &State) -> Element<'_, Message> {
    let theme = &state.theme;
    let colors = theme.colors.clone();
    let ui_font = super::font_from_family(&theme.typography.ui_font_family);
    let ui_size = theme.typography.ui_font_size;

    let count_label = if state.search_query.is_empty() {
        String::new()
    } else if state.search_hits.is_empty() {
        "No matches".to_string()
    } else {
        match state.search_index {
            Some(i) => format!("{} of {}", i + 1, state.search_hits.len()),
            None => format!("{} matches", state.search_hits.len()),
        }
    };

    let has_hits = !state.search_hits.is_empty();
    let bar = container(
        row![
            text_input("Search manuscript...", &state.search_query)
                .id(SEARCH_INPUT_ID)
                .on_input(Message::SearchQueryChanged)
                .on_submit(Message::SearchNext)
                .font(ui_font)
                .size(ui_size)
                .padding([4.0, 8.0])
                .width(Length::Fixed(230.0))
                .style(text_input_style(theme)),
            styled_toolbar_button(
                "Aa",
                Some(Message::SearchCaseToggled),
                state.case_sensitive,
                theme,
                ui_font,
                ui_size,
            ),
            container(
                text(count_label)
                    .font(ui_font)
                    .size(ui_size - 1.0)
                    .style(text_color(colors.muted_text)),
            )
            .width(Length::Fixed(76.0))
            .padding([4.0, 4.0]),
            toolbar_button(
                "Prev",
                has_hits.then_some(Message::SearchPrev),
                theme,
                ui_font,
                ui_size - 1.0,
            ),
            toolbar_button(
                "Next",
                has_hits.then_some(Message::SearchNext),
                theme,
                ui_font,
                ui_size - 1.0,
            ),
            toolbar_button(
                "Replace",
                Some(Message::OpenReplace),
                theme,
                ui_font,
                ui_size - 1.0,
            ),
            toolbar_button("x", Some(Message::CloseSearch), theme, ui_font, ui_size),
        ]
        .spacing(6)
        .align_y(Center),
    )
    .width(Fill)
    .padding([6.0, theme.ui.padding])
    .style(surface_container(colors.surface, colors.border, 0.0));

    // Keep a fixed 3-child root `column![bar, replace_slot, results]` so toggling
    // the Replace row never shifts `bar` (child 0, holding SEARCH_INPUT_ID) or
    // `results` and never drops input focus or recreates prose widget state.
    let replace_slot: Element<'_, Message> = if state.replace_open {
        let scope_label = match state.mode {
            super::EditorMode::Scene => "Scope: chapter",
            super::EditorMode::Scrivenings => "Scope: All chapters (read-only)",
        };
        let scope_spans: Option<&[tuxcriba_core::SceneSpan]> = match state.mode {
            super::EditorMode::Scene => None,
            super::EditorMode::Scrivenings => Some(state.scrivening.spans.as_slice()),
        };
        let can_replace = !state.search_query.is_empty()
            && !super::view_matches(
                &state.editor.text(),
                &state.search_query,
                state.case_sensitive,
                scope_spans,
            )
            .is_empty();
        container(
            row![
                text_input("Replace with...", &state.replace_text)
                    .id(REPLACE_INPUT_ID)
                    .on_input(Message::ReplaceTextChanged)
                    .on_submit(Message::ReplaceCurrent)
                    .font(ui_font)
                    .size(ui_size)
                    .padding([4.0, 8.0])
                    .width(Length::Fixed(230.0))
                    .style(text_input_style(theme)),
                toolbar_button(
                    "Replace",
                    can_replace.then_some(Message::ReplaceCurrent),
                    theme,
                    ui_font,
                    ui_size - 1.0,
                ),
                toolbar_button(
                    "Replace all",
                    can_replace.then_some(Message::ReplaceAll),
                    theme,
                    ui_font,
                    ui_size - 1.0,
                ),
                text(scope_label)
                    .font(ui_font)
                    .size(ui_size - 2.0)
                    .style(text_color(colors.muted_text)),
            ]
            .spacing(8)
            .align_y(Center),
        )
        .width(Fill)
        .padding([4.0, theme.ui.padding])
        .style(surface_container(colors.surface, colors.border, 0.0))
        .into()
    } else {
        Space::new().into()
    };

    let mut rows: Vec<Element<'_, Message>> = Vec::new();
    for (index, hit) in state
        .search_hits
        .iter()
        .take(MAX_SEARCH_HITS_SHOWN)
        .enumerate()
    {
        let label = format!(
            "{} - {}",
            truncate_chars(&display_title(&hit.doc_title), 20),
            truncate_chars(&one_line_flat(&hit.snippet), 72)
        );
        rows.push(
            button(text(label).font(ui_font).size(ui_size - 1.0))
                .width(Fill)
                .padding([3.0, 8.0])
                .on_press(Message::SearchResultClicked(index))
                .style(selectable_row_button(
                    theme,
                    state.search_index == Some(index),
                ))
                .into(),
        );
    }

    let results = container(scrollable(column(rows).spacing(1.0)).height(Length::Fixed(110.0)))
        .width(Fill)
        .padding([2.0, theme.ui.padding])
        .style(surface_container(colors.surface, colors.border, 0.0));

    column![bar, replace_slot, results].width(Fill).into()
}
