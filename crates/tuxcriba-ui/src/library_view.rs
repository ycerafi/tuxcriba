//! View builder for the M6 recent files library overlay.
//!
//! Follows the same `Stack` child-stability contract as `settings_view.rs`:
//! a `Shrink` `Space` when closed, an `opaque` scrim + fixed-size modal card
//! with fixed child indices when open. Background `base_root` is untouched.

use std::path::Path;

use iced::widget::{button, column, container, opaque, row, scrollable, text, text_input, Space};
use iced::{Center, Element, Fill, Font, Length};
use tuxcriba_theme::Color;

use crate::library::{format_stamp, LIBRARY_FILTER_INPUT_ID};
use crate::panels::toolbar_button;
use crate::style::{
    font_from_family, iced_color, selectable_row_button, surface_container, text_color,
    text_input_style,
};
use crate::{Message, State};

pub(crate) fn library_overlay(state: &State) -> Element<'_, Message> {
    if !state.library.open {
        return Space::new().into();
    }

    let theme = &state.theme;
    let colors = theme.colors.clone();
    let ui_font = font_from_family(&theme.typography.ui_font_family);
    let ui_size = theme.typography.ui_font_size;
    let l = &state.library;
    let visible = l.visible_indices();
    let selected_entry_idx = l.selected_entry_index();

    let header = row![
        text("Recent files")
            .font(ui_font)
            .size(ui_size + 4.0)
            .style(text_color(colors.text))
            .width(Fill),
        toolbar_button(
            "Close (Esc)",
            Some(Message::CloseLibrary),
            theme,
            ui_font,
            ui_size
        ),
    ]
    .spacing(8)
    .align_y(Center);

    let filter_row = row![text_input("Filter by title or path\u{2026}", &l.filter)
        .id(LIBRARY_FILTER_INPUT_ID)
        .on_input(Message::LibraryFilterChanged)
        .on_submit(Message::LibraryOpenSelected)
        .font(ui_font)
        .size(ui_size)
        .padding([6.0, 9.0])
        .width(Fill)
        .style(text_input_style(theme)),]
    .spacing(8)
    .align_y(Center);

    let mut list = column![].spacing(4).width(Fill);
    if visible.is_empty() {
        let empty_msg = if l.entries.is_empty() {
            "No recent manuscripts yet. Open or create a .tux file and it will appear here."
        } else {
            "No entries match the current filter."
        };
        list = list.push(
            container(
                text(empty_msg)
                    .font(ui_font)
                    .size(ui_size)
                    .style(text_color(colors.muted_text)),
            )
            .padding(14),
        );
    } else {
        for &idx in &visible {
            let entry = &l.entries[idx];
            let selected = selected_entry_idx == Some(idx);
            let secondary = if selected {
                colors.accent_text
            } else {
                colors.muted_text
            };

            let mut badges = row![].spacing(8).align_y(Center);
            if entry.missing {
                badges = badges.push(badge(
                    "Missing",
                    if selected {
                        colors.accent_text
                    } else {
                        colors.warning
                    },
                    ui_font,
                    ui_size - 1.0,
                ));
            }
            if state
                .tux_path
                .as_deref()
                .is_some_and(|p| same_path(p, &entry.path))
            {
                badges = badges.push(badge("Current", secondary, ui_font, ui_size - 1.0));
            }

            let mut title_row = row![text(if entry.title.trim().is_empty() {
                "Untitled".to_string()
            } else {
                entry.title.clone()
            })
            .font(ui_font)
            .size(ui_size + 1.0),]
            .spacing(10)
            .align_y(Center);
            if entry.missing
                || state
                    .tux_path
                    .as_deref()
                    .is_some_and(|p| same_path(p, &entry.path))
            {
                title_row = title_row.push(badges);
            }

            let meta = format!(
                "{} words  \u{00b7}  opened {} (UTC)",
                entry.word_count,
                format_stamp(&entry.opened)
            );

            let row_content = column![
                title_row,
                text(entry.path.to_string_lossy().to_string())
                    .font(ui_font)
                    .size(ui_size - 2.0)
                    .style(text_color(secondary))
                    .wrapping(iced::widget::text::Wrapping::Word),
                text(meta)
                    .font(ui_font)
                    .size(ui_size - 2.0)
                    .style(text_color(secondary)),
            ]
            .spacing(3)
            .width(Fill);

            let open_btn = button(row_content)
                .on_press(Message::LibraryOpenIndex(idx))
                .padding([8.0, 10.0])
                .width(Fill)
                .style(selectable_row_button(theme, selected));

            let remove_btn = toolbar_button(
                "Remove",
                Some(Message::LibraryRemoveIndex(idx)),
                theme,
                ui_font,
                ui_size - 1.0,
            );

            list = list.push(row![open_btn, remove_btn].spacing(8).align_y(Center));
        }
    }

    let body = container(scrollable(list).width(Fill).height(Fill))
        .width(Fill)
        .height(Fill);

    let default_hint = format!(
        "{} of {} shown \u{00b7} Enter opens selected \u{00b7} Remove never deletes files",
        visible.len(),
        l.entries.len()
    );
    let footer_text = l.status.as_deref().unwrap_or(&default_hint);
    let footer_color: Color = if l.status.is_some() {
        colors.warning
    } else {
        colors.muted_text
    };

    let footer_buttons = row![
        Space::new().width(Fill),
        toolbar_button(
            "Open .tux\u{2026}",
            Some(Message::LibraryOpenDialog),
            theme,
            ui_font,
            ui_size,
        ),
        toolbar_button(
            "New\u{2026}",
            Some(Message::LibraryNewDialog),
            theme,
            ui_font,
            ui_size,
        ),
        toolbar_button(
            "Close",
            Some(Message::CloseLibrary),
            theme,
            ui_font,
            ui_size
        ),
    ]
    .spacing(8)
    .align_y(Center);

    let footer = column![
        text(footer_text.to_string())
            .font(ui_font)
            .size(ui_size - 1.0)
            .style(text_color(footer_color))
            .width(Fill),
        footer_buttons,
    ]
    .spacing(6);

    let card = container(
        column![header, filter_row, body, footer]
            .spacing(10)
            .padding(14)
            .width(Fill)
            .height(Fill),
    )
    .width(Length::Fixed(860.0))
    .height(Length::Fixed(620.0))
    .style(surface_container(colors.surface, colors.border, 8.0));

    let scrim_bg = iced_color(colors.background);
    let scrim = container(card)
        .width(Fill)
        .height(Fill)
        .center_x(Fill)
        .center_y(Fill)
        .style(move |_| iced::widget::container::Style {
            background: Some(iced::Background::Color(iced::Color {
                a: 0.55,
                ..scrim_bg
            })),
            ..Default::default()
        });

    opaque(scrim)
}

fn badge(label: &str, color: Color, font: Font, size: f32) -> Element<'static, Message> {
    text(label.to_string())
        .font(font)
        .size(size)
        .style(text_color(color))
        .into()
}

fn same_path(a: &Path, b: &Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(ca), Ok(cb)) => ca == cb,
        _ => a == b,
    }
}
