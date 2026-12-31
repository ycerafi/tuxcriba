//! View builders for the M5 settings & theme editor overlay.
//!
//! Tree-stability contract: when closed this returns a plain `Space` (no
//! `text_input` descendants, `Shrink` size so `Stack` keeps it in `children`).
//! When open it returns a full-window `opaque` scrim wrapping a fixed-size modal
//! card. Fixed root `Column` children keep header, tab bar, body wrapper and
//! footer at stable indices so editing controls never touch `base_root` or
//! recreate prose widget state.

use iced::widget::{
    button, checkbox, column, container, opaque, row, scrollable, slider, text, text_input, Space,
};
use iced::{Center, Element, Fill, Font, Length};
use tuxcriba_core::QuoteStyle;
use tuxcriba_theme::{Theme, ThemeMode};

use crate::fonts::{self, GENERIC_FAMILIES};
use crate::panels::{styled_toolbar_button, toolbar_button};
use crate::settings::{
    ColorKey, FontTarget, GeneralNumberField, IndentPreset, SettingsTab, ThemeSlider, ThemeSubTab,
    WritingToggle, AUTOSAVE_INPUT_ID, BACKUP_RETENTION_INPUT_ID, FIRST_LINE_INDENT_INPUT_ID,
    FONT_FAMILY_INPUT_ID, FONT_FILTER_INPUT_ID, FONT_SIZE_INPUT_ID, RECENT_LIMIT_INPUT_ID,
    THEME_NAME_INPUT_ID,
};
use crate::style::{
    danger_button_style, font_from_family, iced_color, selectable_row_button, surface_container,
    text_color, text_input_style,
};
use crate::{Message, State};

pub(crate) fn settings_overlay(state: &State) -> Element<'_, Message> {
    if !state.settings.open {
        return Space::new().into();
    }

    let theme = &state.theme;
    let colors = &theme.colors;
    let ui_font = font_from_family(&theme.typography.ui_font_family);
    let ui_size = theme.typography.ui_font_size;
    let s = &state.settings;

    let header = row![
        text("Settings & Theme Editor")
            .font(ui_font)
            .size(ui_size + 4.0)
            .style(text_color(colors.text))
            .width(Fill),
        toolbar_button(
            "Close (Esc)",
            Some(Message::CloseSettings),
            theme,
            ui_font,
            ui_size
        ),
    ]
    .spacing(8)
    .align_y(Center);

    let tab_bar = row![
        styled_toolbar_button(
            "Theme",
            Some(Message::SettingsTabSelected(SettingsTab::Theme)),
            s.tab == SettingsTab::Theme,
            theme,
            ui_font,
            ui_size,
        ),
        styled_toolbar_button(
            "Fonts",
            Some(Message::SettingsTabSelected(SettingsTab::Fonts)),
            s.tab == SettingsTab::Fonts,
            theme,
            ui_font,
            ui_size,
        ),
        styled_toolbar_button(
            "General",
            Some(Message::SettingsTabSelected(SettingsTab::General)),
            s.tab == SettingsTab::General,
            theme,
            ui_font,
            ui_size,
        ),
    ]
    .spacing(6);

    let body = match s.tab {
        SettingsTab::Theme => theme_tab(state),
        SettingsTab::Fonts => fonts_tab(state),
        SettingsTab::General => general_tab(state),
    };

    let theme_tab_active = s.tab == SettingsTab::Theme;
    let status_line = s
        .status
        .as_deref()
        .or(s.config_hint.as_deref())
        .unwrap_or("Changes preview live. Press Save to store theme TOML.");

    let footer = row![
        text(status_line.to_string())
            .font(ui_font)
            .size(ui_size - 1.0)
            .style(text_color(colors.muted_text))
            .width(Fill),
        toolbar_button(
            "Save",
            theme_tab_active.then_some(Message::ThemeSave),
            theme,
            ui_font,
            ui_size,
        ),
        toolbar_button(
            "Save a copy",
            theme_tab_active.then_some(Message::ThemeSaveAs),
            theme,
            ui_font,
            ui_size,
        ),
        toolbar_button(
            "Revert",
            theme_tab_active.then_some(Message::ThemeRevert),
            theme,
            ui_font,
            ui_size,
        ),
        button(text("Delete").font(ui_font).size(ui_size))
            .on_press_maybe(theme_tab_active.then_some(Message::ThemeDelete))
            .padding([4.0, 8.0])
            .style(danger_button_style(theme)),
    ]
    .spacing(8)
    .align_y(Center);

    let card = container(
        column![header, tab_bar, body, footer]
            .spacing(10)
            .padding(14)
            .width(Fill)
            .height(Fill),
    )
    .width(Length::Fixed(900.0))
    .height(Length::Fixed(650.0))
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

fn labeled_input(
    label: &str,
    id: &'static str,
    value: &str,
    placeholder: &'static str,
    on_input: fn(String) -> Message,
    theme: &Theme,
) -> Element<'static, Message> {
    let ui_font = font_from_family(&theme.typography.ui_font_family);
    let ui_size = theme.typography.ui_font_size;
    column![
        text(label.to_string())
            .font(ui_font)
            .size(ui_size - 2.0)
            .style(text_color(theme.colors.muted_text)),
        text_input(placeholder, value)
            .id(id)
            .on_input(on_input)
            .font(ui_font)
            .size(ui_size)
            .padding([5.0, 7.0])
            .width(Fill)
            .style(text_input_style(theme)),
    ]
    .spacing(3)
    .width(Length::Fixed(360.0))
    .into()
}

fn theme_tab(state: &State) -> Element<'_, Message> {
    let theme = &state.theme;
    let colors = theme.colors.clone();
    let ui_font = font_from_family(&theme.typography.ui_font_family);
    let ui_size = theme.typography.ui_font_size;
    let s = &state.settings;

    let mut list_col = column![text("Themes")
        .font(ui_font)
        .size(ui_size)
        .style(text_color(colors.muted_text))]
    .spacing(4)
    .width(Fill);

    for name in s.registry.names().map(str::to_string).collect::<Vec<_>>() {
        let selected = name == s.active_theme_name;
        let dirty = selected
            && s.registry
                .get(&name)
                .map(|saved| saved != &s.draft)
                .unwrap_or(false);
        let label = if dirty {
            format!("{name} *")
        } else {
            name.clone()
        };
        list_col = list_col.push(
            button(text(label).font(ui_font).size(ui_size - 1.0))
                .on_press(Message::ThemeSelected(name))
                .width(Fill)
                .padding([5.0, 8.0])
                .style(selectable_row_button(theme, selected)),
        );
    }

    let left_panel = container(scrollable(list_col).width(Fill).height(Fill))
        .width(Length::Fixed(190.0))
        .height(Fill)
        .padding(0);

    let name_input = text_input("Theme name", &s.name_buffer)
        .id(THEME_NAME_INPUT_ID)
        .on_input(Message::ThemeNameInput)
        .font(ui_font)
        .size(ui_size)
        .padding([5.0, 8.0])
        .style(text_input_style(theme));

    let name_row = row![
        text("Name").font(ui_font).size(ui_size),
        container(name_input).width(Fill),
        styled_toolbar_button(
            "Dark",
            Some(Message::ThemeModeSelected(ThemeMode::Dark)),
            s.draft.mode == ThemeMode::Dark,
            theme,
            ui_font,
            ui_size,
        ),
        styled_toolbar_button(
            "Light",
            Some(Message::ThemeModeSelected(ThemeMode::Light)),
            s.draft.mode == ThemeMode::Light,
            theme,
            ui_font,
            ui_size,
        ),
    ]
    .spacing(8)
    .align_y(Center);

    let sub_tab_bar = row![
        styled_toolbar_button(
            "Colors",
            Some(Message::ThemeSubTabSelected(ThemeSubTab::Colors)),
            s.theme_sub_tab == ThemeSubTab::Colors,
            theme,
            ui_font,
            ui_size,
        ),
        styled_toolbar_button(
            "Layout",
            Some(Message::ThemeSubTabSelected(ThemeSubTab::Layout)),
            s.theme_sub_tab == ThemeSubTab::Layout,
            theme,
            ui_font,
            ui_size,
        ),
    ]
    .spacing(6);

    let sub_body: Element<'_, Message> = match s.theme_sub_tab {
        ThemeSubTab::Colors => colors_sub_tab(state),
        ThemeSubTab::Layout => layout_sub_tab(state),
    };

    let right_panel = column![
        name_row,
        sub_tab_bar,
        container(sub_body).width(Fill).height(Fill),
    ]
    .spacing(8)
    .width(Fill)
    .height(Fill);

    container(
        row![left_panel, right_panel]
            .spacing(12)
            .width(Fill)
            .height(Fill),
    )
    .width(Fill)
    .height(Fill)
    .into()
}

fn colors_sub_tab(state: &State) -> Element<'_, Message> {
    let theme = &state.theme;
    let colors = theme.colors.clone();
    let ui_font = font_from_family(&theme.typography.ui_font_family);
    let ui_size = theme.typography.ui_font_size;
    let s = &state.settings;

    let ratio = colors.text.contrast_ratio(colors.editor_background);
    let verdict = if ratio >= 4.5 {
        "meets WCAG AA (>= 4.5:1)"
    } else {
        "below WCAG AA 4.5:1"
    };

    let mut col = column![text(format!("Prose contrast: {ratio:.2}:1 â€” {verdict}"))
        .font(ui_font)
        .size(ui_size)
        .style(text_color(if ratio >= 4.5 {
            colors.text
        } else {
            colors.warning
        }))]
    .spacing(5)
    .width(Fill);

    for key in ColorKey::ALL {
        let idx = key.index();
        let current = key.get(&s.draft.colors);
        let swatch = container(text(""))
            .width(Length::Fixed(34.0))
            .height(Length::Fixed(24.0))
            .style(surface_container(current, colors.border, 3.0));
        let input = text_input("#RRGGBB", &s.hex_buffers[idx])
            .id(key.widget_id())
            .on_input(move |value| Message::ThemeColorInput(key, value))
            .on_submit(Message::ThemeColorSubmit(key))
            .font(ui_font)
            .size(ui_size)
            .padding([4.0, 7.0])
            .width(Length::Fixed(120.0))
            .style(text_input_style(theme));

        col = col.push(
            row![
                text(key.label())
                    .font(ui_font)
                    .size(ui_size)
                    .style(text_color(colors.text))
                    .width(Length::Fixed(220.0)),
                swatch,
                input,
            ]
            .spacing(10)
            .align_y(Center),
        );
    }

    col = col.push(
        text("Caret is stored in TOML; the editor currently draws its caret using the Text color.")
            .font(ui_font)
            .size(ui_size - 2.0)
            .style(text_color(colors.muted_text)),
    );

    container(scrollable(col).width(Fill).height(Fill))
        .width(Fill)
        .height(Fill)
        .into()
}

fn slider_control<'a>(
    slider_kind: ThemeSlider,
    value_text: String,
    extra: Element<'a, Message>,
    state: &State,
) -> Element<'a, Message> {
    let theme = &state.theme;
    let colors = theme.colors.clone();
    let ui_font = font_from_family(&theme.typography.ui_font_family);
    let ui_size = theme.typography.ui_font_size;
    let value = slider_kind.value(&state.settings.draft);
    let (lo, hi) = slider_kind.range();

    column![
        row![
            text(slider_kind.label().to_string())
                .font(ui_font)
                .size(ui_size)
                .style(text_color(colors.text))
                .width(Fill),
            text(value_text)
                .font(ui_font)
                .size(ui_size)
                .style(text_color(colors.muted_text)),
        ]
        .spacing(8)
        .align_y(Center),
        row![
            slider(lo..=hi, value, move |v| {
                Message::ThemeSliderChanged(slider_kind, v)
            })
            .step(slider_kind.step())
            .width(Length::Fixed(360.0)),
            extra,
        ]
        .spacing(12)
        .align_y(Center),
    ]
    .spacing(3)
    .width(Fill)
    .into()
}

fn layout_sub_tab(state: &State) -> Element<'_, Message> {
    let theme = &state.theme;
    let colors = theme.colors.clone();
    let ui_font = font_from_family(&theme.typography.ui_font_family);
    let ui_size = theme.typography.ui_font_size;
    let s = &state.settings;
    let draft = &s.draft;

    let font_size_input = text_input("18", &s.font_size_buffer)
        .id(FONT_SIZE_INPUT_ID)
        .on_input(Message::FontSizeInputChanged)
        .on_submit(Message::FontSizeSubmitted)
        .font(ui_font)
        .size(ui_size)
        .padding([4.0, 7.0])
        .width(Length::Fixed(76.0))
        .style(text_input_style(theme));

    let col = column![
        slider_control(
            ThemeSlider::FontSize,
            format_font_size_label(draft.typography.font_size),
            font_size_input.into(),
            state,
        ),
        slider_control(
            ThemeSlider::UiFontSize,
            format_font_size_label(draft.typography.ui_font_size),
            Space::new().into(),
            state,
        ),
        slider_control(
            ThemeSlider::LineHeight,
            format!("{:.2}", draft.typography.line_height),
            Space::new().into(),
            state,
        ),
        slider_control(
            ThemeSlider::ParagraphSpacing,
            format!("{:.0}", draft.typography.paragraph_spacing),
            Space::new().into(),
            state,
        ),
        slider_control(
            ThemeSlider::TextWidthChars,
            format!("{}", draft.typography.text_width_chars),
            Space::new().into(),
            state,
        ),
        slider_control(
            ThemeSlider::Padding,
            format!("{:.0}", draft.ui.padding),
            Space::new().into(),
            state,
        ),
        slider_control(
            ThemeSlider::CornerRadius,
            format!("{:.0}", draft.ui.corner_radius),
            Space::new().into(),
            state,
        ),
        column![
            text("First-line indent (use \\t for tab, spaces literal)")
                .font(ui_font)
                .size(ui_size)
                .style(text_color(colors.text)),
            row![
                text_input("\\t or spaces", &s.indent_buffer)
                    .id(FIRST_LINE_INDENT_INPUT_ID)
                    .on_input(Message::FirstLineIndentInput)
                    .font(ui_font)
                    .size(ui_size)
                    .padding([4.0, 7.0])
                    .width(Length::Fixed(180.0))
                    .style(text_input_style(theme)),
                row(indent_preset_buttons(
                    theme,
                    ui_font,
                    ui_size,
                    &draft.typography.first_line_indent
                ))
                .spacing(6),
            ]
            .spacing(10)
            .align_y(Center),
        ]
        .spacing(4),
        checkbox(draft.ui.show_status_bar)
            .label("Show status bar")
            .font(ui_font)
            .text_size(ui_size)
            .on_toggle(Message::ThemeStatusBarToggled),
        checkbox(draft.ui.focus_mode)
            .label("Start this theme with focus mode enabled")
            .font(ui_font)
            .text_size(ui_size)
            .on_toggle(Message::ThemeFocusModeToggled),
        slider_control(
            ThemeSlider::FocusDim,
            format!("{:.0}%", draft.ui.focus_dim * 100.0),
            Space::new().into(),
            state,
        ),
        text(
            s.config_hint.clone().unwrap_or_else(|| {
                "Focus mode also hides Binder and Info panels; toggle with the Focus button, Ctrl+Shift+F (Cmd+Shift+F), or leave with Esc."
                    .to_string()
            }),
        )
        .font(ui_font)
        .size(ui_size - 2.0)
        .style(text_color(if s.config_hint.is_some() {
            colors.warning
        } else {
            colors.muted_text
        })),
    ]
    .spacing(10)
    .width(Fill);

    container(scrollable(col).width(Fill).height(Fill))
        .width(Fill)
        .height(Fill)
        .into()
}

fn indent_preset_buttons(
    theme: &Theme,
    ui_font: Font,
    ui_size: f32,
    current: &str,
) -> Vec<Element<'static, Message>> {
    IndentPreset::ALL
        .iter()
        .map(|preset| {
            styled_toolbar_button(
                preset.label(),
                Some(Message::FirstLineIndentPreset(*preset)),
                current == preset.value(),
                theme,
                ui_font,
                ui_size,
            )
        })
        .collect()
}

fn format_font_size_label(value: f32) -> String {
    crate::settings::format_font_size(value)
}

fn fonts_tab(state: &State) -> Element<'_, Message> {
    let theme = &state.theme;
    let colors = theme.colors.clone();
    let ui_font = font_from_family(&theme.typography.ui_font_family);
    let ui_size = theme.typography.ui_font_size;
    let s = &state.settings;

    let target_row = row![
        text("Apply font to:")
            .font(ui_font)
            .size(ui_size)
            .style(text_color(colors.text)),
        styled_toolbar_button(
            "Prose font",
            Some(Message::FontTargetSelected(FontTarget::Prose)),
            s.font_target == FontTarget::Prose,
            theme,
            ui_font,
            ui_size,
        ),
        styled_toolbar_button(
            "UI font",
            Some(Message::FontTargetSelected(FontTarget::Ui)),
            s.font_target == FontTarget::Ui,
            theme,
            ui_font,
            ui_size,
        ),
    ]
    .spacing(8)
    .align_y(Center);

    let family_value = s.family_buffer(s.font_target).to_string();
    let current_family = match s.font_target {
        FontTarget::Prose => &s.draft.typography.font_family,
        FontTarget::Ui => &s.draft.typography.ui_font_family,
    };

    let family_input_row = row![
        text("Family:")
            .font(ui_font)
            .size(ui_size)
            .style(text_color(colors.text)),
        text_input("Font family name", &family_value)
            .id(FONT_FAMILY_INPUT_ID)
            .on_input(Message::FontFamilyInputChanged)
            .font(ui_font)
            .size(ui_size)
            .padding([5.0, 8.0])
            .width(Fill)
            .style(text_input_style(theme)),
    ]
    .spacing(8)
    .align_y(Center);

    let generic_row = row![
        text("Generic:")
            .font(ui_font)
            .size(ui_size - 1.0)
            .style(text_color(colors.muted_text)),
        styled_toolbar_button(
            "serif",
            Some(Message::FontFamilyPicked(GENERIC_FAMILIES[0].to_string())),
            current_family.eq_ignore_ascii_case(GENERIC_FAMILIES[0]),
            theme,
            font_from_family("serif"),
            ui_size,
        ),
        styled_toolbar_button(
            "sans-serif",
            Some(Message::FontFamilyPicked(GENERIC_FAMILIES[1].to_string())),
            current_family.eq_ignore_ascii_case(GENERIC_FAMILIES[1]),
            theme,
            font_from_family("sans-serif"),
            ui_size,
        ),
        styled_toolbar_button(
            "monospace",
            Some(Message::FontFamilyPicked(GENERIC_FAMILIES[2].to_string())),
            current_family.eq_ignore_ascii_case(GENERIC_FAMILIES[2]),
            theme,
            font_from_family("monospace"),
            ui_size,
        ),
    ]
    .spacing(8)
    .align_y(Center);

    let filter_row = row![
        text("Filter:")
            .font(ui_font)
            .size(ui_size)
            .style(text_color(colors.text)),
        text_input("Type to filter familiesâ€¦", &s.font_filter)
            .id(FONT_FILTER_INPUT_ID)
            .on_input(Message::FontFilterChanged)
            .font(ui_font)
            .size(ui_size)
            .padding([5.0, 8.0])
            .width(Fill)
            .style(text_input_style(theme)),
    ]
    .spacing(8)
    .align_y(Center);

    let (shown, total) =
        fonts::matching_families(&s.font_catalog, &s.font_filter, fonts::FAMILY_LIST_LIMIT);

    let mut list_col = column![].spacing(2).width(Fill);
    for family in &shown {
        let is_selected = current_family.eq_ignore_ascii_case(family);
        let family_font = font_from_family(family);
        list_col = list_col.push(
            button(text(family.clone()).font(family_font).size(ui_size + 1.0))
                .on_press(Message::FontFamilyPicked(family.clone()))
                .width(Fill)
                .padding([4.0, 8.0])
                .style(selectable_row_button(theme, is_selected)),
        );
    }

    let list_header = text(format!(
        "Showing {} of {total} matching families",
        shown.len()
    ))
    .font(ui_font)
    .size(ui_size - 2.0)
    .style(text_color(colors.muted_text));

    let list_box = container(scrollable(list_col).width(Fill).height(Fill))
        .width(Fill)
        .height(Fill);

    let action_row = row![
        toolbar_button(
            "Import font fileâ€¦",
            Some(Message::FontImport),
            theme,
            ui_font,
            ui_size,
        ),
        toolbar_button(
            "Reload fonts",
            Some(Message::FontReload),
            theme,
            ui_font,
            ui_size,
        ),
    ]
    .spacing(8);

    column![
        target_row,
        family_input_row,
        generic_row,
        filter_row,
        list_header,
        list_box,
        action_row,
        text("Custom fonts are copied into the config fonts/ folder. Click Save on the Theme tab to store a font family in the theme TOML.")
            .font(ui_font)
            .size(ui_size - 2.0)
            .style(text_color(colors.muted_text)),
    ]
    .spacing(8)
    .width(Fill)
    .height(Fill)
    .into()
}

fn general_tab(state: &State) -> Element<'_, Message> {
    let theme = &state.theme;
    let colors = theme.colors.clone();
    let ui_font = font_from_family(&theme.typography.ui_font_family);
    let ui_size = theme.typography.ui_font_size;
    let s = &state.settings;
    let config = &state.config;

    let section_header = |label: &str| -> Element<'static, Message> {
        text(label.to_string())
            .font(ui_font)
            .size(ui_size + 1.0)
            .style(text_color(colors.accent))
            .into()
    };

    let col = column![
        section_header("Saving & backups"),
        labeled_input(
            GeneralNumberField::AutosaveSeconds.label(),
            AUTOSAVE_INPUT_ID,
            &s.autosave_buffer,
            "5",
            Message::AutosaveSecondsInput,
            theme,
        ),
        labeled_input(
            GeneralNumberField::BackupRetention.label(),
            BACKUP_RETENTION_INPUT_ID,
            &s.backup_buffer,
            "20",
            Message::BackupRetentionInput,
            theme,
        ),
        labeled_input(
            GeneralNumberField::RecentFilesLimit.label(),
            RECENT_LIMIT_INPUT_ID,
            &s.recent_buffer,
            "50",
            Message::RecentFilesLimitInput,
            theme,
        ),
        text(s.config_hint.clone().unwrap_or_default())
            .font(ui_font)
            .size(ui_size - 2.0)
            .style(text_color(colors.warning)),
        checkbox(config.strip_indent_in_plain_text)
            .label("Strip first-line indent in .txt (default for new projects)")
            .font(ui_font)
            .text_size(ui_size)
            .on_toggle(Message::StripIndentDefaultToggled),
        checkbox(config.focus_mode_by_default)
            .label("Start in focus mode by default")
            .font(ui_font)
            .text_size(ui_size)
            .on_toggle(Message::FocusModeDefaultToggled),
        text("Saved immediately to config.toml. A theme with [ui] focus_mode = true also starts focus mode on launch.")
            .font(ui_font)
            .size(ui_size - 2.0)
            .style(text_color(colors.muted_text)),
        section_header("Smart typography (applies immediately)"),
        checkbox(config.writing.smart_quotes)
            .label("Smart quotes")
            .font(ui_font)
            .text_size(ui_size)
            .on_toggle(|v| Message::WritingToggleSet(WritingToggle::Quotes, v)),
        row![
            text("Quote style")
                .font(ui_font)
                .size(ui_size)
                .style(text_color(colors.text)),
            styled_toolbar_button(
                "Curly (â€œâ€¦â€)",
                Some(Message::QuoteStyleSelected(QuoteStyle::Curly)),
                config.writing.quote_style == QuoteStyle::Curly,
                theme,
                ui_font,
                ui_size,
            ),
            styled_toolbar_button(
                "Spanish (Â«â€¦Â»)",
                Some(Message::QuoteStyleSelected(QuoteStyle::Spanish)),
                config.writing.quote_style == QuoteStyle::Spanish,
                theme,
                ui_font,
                ui_size,
            ),
        ]
        .spacing(10)
        .align_y(Center),
        checkbox(config.writing.smart_dashes)
            .label("Smart dashes (-- â†’ â€”)")
            .font(ui_font)
            .text_size(ui_size)
            .on_toggle(|v| Message::WritingToggleSet(WritingToggle::Dashes, v)),
        checkbox(config.writing.smart_ellipsis)
            .label("Smart ellipsis (... â†’ â€¦)")
            .font(ui_font)
            .text_size(ui_size)
            .on_toggle(|v| Message::WritingToggleSet(WritingToggle::Ellipsis, v)),
        checkbox(config.writing.smart_guillemets)
            .label("Smart guillemets (<< â†’ Â«)")
            .font(ui_font)
            .text_size(ui_size)
            .on_toggle(|v| Message::WritingToggleSet(WritingToggle::Guillemets, v)),
        checkbox(config.writing.smart_symbols)
            .label("Smart arrows (-> â†’ â†’, <- â†’ â†)")
            .font(ui_font)
            .text_size(ui_size)
            .on_toggle(|v| Message::WritingToggleSet(WritingToggle::Symbols, v)),
    ]
    .spacing(10)
    .width(Fill);

    container(scrollable(col).width(Fill).height(Fill))
        .width(Fill)
        .height(Fill)
        .into()
}
