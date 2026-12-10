//! Form for connecting a custom OpenAI-compatible provider from `/connect`.

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::{
    layout::{Alignment, Constraint, Direction, Layout},
    prelude::Rect,
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Clear, Paragraph},
    Frame,
};
use tui_textarea::TextArea;

use crate::theme::ThemeColors;
use crate::ui::textarea_keys::input_textarea;

/// Dialog-list item ID that opens this form from `/connect`.
pub const CONNECT_ITEM_ID: &str = "__custom_openai_compatible__";

const FIELD_COUNT: usize = 4;
const LABELS: [&str; FIELD_COUNT] = [
    "Provider ID",
    "Display name (optional)",
    "Base URL",
    "API key (optional)",
];
const PLACEHOLDERS: [&str; FIELD_COUNT] = [
    "my-gateway",
    "My Gateway",
    "https://api.example.com/v1",
    "Paste here",
];
const API_KEY_FIELD: usize = 3;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CustomProviderSubmission {
    pub id: String,
    pub name: Option<String>,
    pub base_url: String,
    pub api_key: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CustomProviderFormAction {
    Submitted(CustomProviderSubmission),
    Cancelled,
    Continue,
}

#[derive(Debug, Clone)]
pub struct CustomProviderForm {
    visible: bool,
    focused: usize,
    fields: [TextArea<'static>; FIELD_COUNT],
    error: Option<String>,
}

fn new_field(index: usize) -> TextArea<'static> {
    let mut field = TextArea::default();
    field.set_placeholder_text(PLACEHOLDERS[index]);
    if index == API_KEY_FIELD {
        field.set_mask_char('•');
    }
    field
}

impl CustomProviderForm {
    pub fn new() -> Self {
        Self {
            visible: false,
            focused: 0,
            fields: std::array::from_fn(new_field),
            error: None,
        }
    }

    pub fn show(&mut self) {
        *self = Self::new();
        self.visible = true;
    }

    pub fn hide(&mut self) {
        *self = Self::new();
    }

    pub fn is_visible(&self) -> bool {
        self.visible
    }

    /// Shows a validation or save error; the form stays open for correction.
    pub fn set_error(&mut self, message: impl Into<String>) {
        self.error = Some(message.into());
    }

    pub fn insert_text(&mut self, text: &str) {
        // Fields are single-line; pasted newlines would corrupt URLs and keys.
        let single_line: String = text
            .chars()
            .filter(|ch| !matches!(ch, '\n' | '\r'))
            .collect();
        self.fields[self.focused].insert_str(single_line);
    }

    fn value(&self, index: usize) -> String {
        self.fields[index].lines().join("").trim().to_string()
    }

    fn submission(&self) -> CustomProviderSubmission {
        let optional = |index| Some(self.value(index)).filter(|value| !value.is_empty());
        CustomProviderSubmission {
            id: self.value(0),
            name: optional(1),
            base_url: self.value(2),
            api_key: optional(API_KEY_FIELD),
        }
    }

    fn focus_next(&mut self) {
        self.focused = (self.focused + 1) % FIELD_COUNT;
    }

    fn focus_prev(&mut self) {
        self.focused = (self.focused + FIELD_COUNT - 1) % FIELD_COUNT;
    }

    pub fn handle_key_event(&mut self, event: KeyEvent) -> CustomProviderFormAction {
        if !self.visible || event.kind != KeyEventKind::Press {
            return CustomProviderFormAction::Continue;
        }

        match event.code {
            KeyCode::Esc => {
                self.hide();
                CustomProviderFormAction::Cancelled
            }
            KeyCode::Tab | KeyCode::Down => {
                self.focus_next();
                CustomProviderFormAction::Continue
            }
            KeyCode::BackTab | KeyCode::Up => {
                self.focus_prev();
                CustomProviderFormAction::Continue
            }
            KeyCode::Enter if self.focused + 1 < FIELD_COUNT => {
                self.focus_next();
                CustomProviderFormAction::Continue
            }
            KeyCode::Enter => CustomProviderFormAction::Submitted(self.submission()),
            KeyCode::Char('s') if event.modifiers == KeyModifiers::CONTROL => {
                CustomProviderFormAction::Submitted(self.submission())
            }
            KeyCode::Char('c') if event.modifiers == KeyModifiers::CONTROL => {
                CustomProviderFormAction::Continue
            }
            _ => {
                self.error = None;
                input_textarea(&mut self.fields[self.focused], event);
                CustomProviderFormAction::Continue
            }
        }
    }

    pub fn render(&mut self, frame: &mut Frame, area: Rect, colors: &ThemeColors) {
        if !self.visible {
            return;
        }

        const DIALOG_WIDTH: u16 = 64;
        const PADDING: u16 = 2;
        // title + blank + 4 × (label + field + gap) + error + footer
        let wanted_height = 2 + (FIELD_COUNT as u16) * 3 + 2 + PADDING * 2;
        let dialog_width = area.width.min(DIALOG_WIDTH);
        let dialog_height = area.height.min(wanted_height);
        let dialog_area = Rect {
            x: area.x + (area.width - dialog_width) / 2,
            y: area.y + (area.height - dialog_height) / 2,
            width: dialog_width,
            height: dialog_height,
        };

        frame.render_widget(Clear, dialog_area);
        frame.render_widget(
            Paragraph::new("").style(Style::default().bg(colors.dialog_background)),
            dialog_area,
        );
        let content = Rect {
            x: dialog_area.x + PADDING,
            y: dialog_area.y + PADDING / 2,
            width: dialog_area.width.saturating_sub(PADDING * 2),
            height: dialog_area.height.saturating_sub(PADDING),
        };

        let mut constraints = vec![Constraint::Length(1), Constraint::Length(1)];
        for _ in 0..FIELD_COUNT {
            constraints.extend([
                Constraint::Length(1),
                Constraint::Length(1),
                Constraint::Length(1),
            ]);
        }
        constraints.extend([Constraint::Length(1), Constraint::Length(1)]);
        let rows = Layout::default()
            .direction(Direction::Vertical)
            .constraints(constraints)
            .split(content);

        let header = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Min(0), Constraint::Length(4)])
            .split(rows[0]);
        frame.render_widget(
            Paragraph::new(Span::styled(
                "Custom OpenAI-compatible provider",
                Style::default()
                    .fg(colors.text)
                    .add_modifier(Modifier::BOLD),
            )),
            header[0],
        );
        frame.render_widget(
            Paragraph::new(Span::styled(
                "esc",
                Style::default()
                    .fg(colors.primary)
                    .add_modifier(Modifier::BOLD),
            ))
            .alignment(Alignment::Right),
            header[1],
        );

        let mut cursor = None;
        for index in 0..FIELD_COUNT {
            let label_row = rows[2 + index * 3];
            let field_row = rows[3 + index * 3];
            let focused = index == self.focused;
            let marker = if focused { "› " } else { "  " };
            frame.render_widget(
                Paragraph::new(Line::from(vec![
                    Span::styled(marker, Style::default().fg(colors.primary)),
                    Span::styled(
                        LABELS[index],
                        if focused {
                            Style::default()
                                .fg(colors.text)
                                .add_modifier(Modifier::BOLD)
                        } else {
                            Style::default().fg(colors.text_weak)
                        },
                    ),
                ])),
                label_row,
            );

            let field_area = Rect {
                x: field_row.x + 2,
                width: field_row.width.saturating_sub(2),
                ..field_row
            };
            let field = &mut self.fields[index];
            // A single hardware caret marks the focused field.
            let text_style = field.style();
            field.set_cursor_style(text_style);
            frame.render_widget(&*field, field_area);

            if focused && field_area.width > 0 {
                use unicode_width::UnicodeWidthStr;
                let (_, col) = field.cursor();
                let shown: String = if index == API_KEY_FIELD {
                    "•".repeat(col)
                } else {
                    field.lines()[0].chars().take(col).collect()
                };
                let x = field_area
                    .x
                    .saturating_add((shown.width() as u16).min(field_area.width - 1));
                cursor = Some((x, field_area.y));
            }
        }
        if let Some(position) = cursor {
            frame.set_cursor_position(position);
        }

        let error_row = rows[2 + FIELD_COUNT * 3];
        if let Some(error) = &self.error {
            frame.render_widget(
                Paragraph::new(Span::styled(
                    error.as_str(),
                    Style::default().fg(colors.error),
                )),
                error_row,
            );
        }

        let key = |text: &'static str| {
            Span::styled(
                text,
                Style::default()
                    .fg(colors.primary)
                    .add_modifier(Modifier::BOLD),
            )
        };
        let hint = |text: &'static str| {
            Span::styled(
                text,
                Style::default()
                    .fg(colors.text_weak)
                    .add_modifier(Modifier::DIM),
            )
        };
        frame.render_widget(
            Paragraph::new(Line::from(vec![
                key("tab"),
                hint(" next  "),
                key("enter"),
                hint(if self.focused + 1 < FIELD_COUNT {
                    " next  "
                } else {
                    " save  "
                }),
                key("ctrl+s"),
                hint(" save"),
            ])),
            rows[3 + FIELD_COUNT * 3],
        );
    }
}

impl Default for CustomProviderForm {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    fn type_text(form: &mut CustomProviderForm, text: &str) {
        for ch in text.chars() {
            form.handle_key_event(press(KeyCode::Char(ch)));
        }
    }

    #[test]
    fn enter_advances_then_submits_trimmed_values() {
        let mut form = CustomProviderForm::new();
        form.show();
        type_text(&mut form, " my-gw ");
        form.handle_key_event(press(KeyCode::Enter));
        form.handle_key_event(press(KeyCode::Enter)); // skip optional name
        type_text(&mut form, "https://gw.example/v1");
        form.handle_key_event(press(KeyCode::Enter));
        type_text(&mut form, "sk-secret");

        let action = form.handle_key_event(press(KeyCode::Enter));
        assert_eq!(
            action,
            CustomProviderFormAction::Submitted(CustomProviderSubmission {
                id: "my-gw".to_string(),
                name: None,
                base_url: "https://gw.example/v1".to_string(),
                api_key: Some("sk-secret".to_string()),
            })
        );
        assert!(
            form.is_visible(),
            "form stays open until the app accepts it"
        );
    }

    #[test]
    fn tab_and_backtab_cycle_fields_and_paste_strips_newlines() {
        let mut form = CustomProviderForm::new();
        form.show();
        form.handle_key_event(press(KeyCode::BackTab));
        form.insert_text("sk-1\n");
        form.handle_key_event(press(KeyCode::Tab));
        type_text(&mut form, "gw");

        let CustomProviderFormAction::Submitted(submission) =
            form.handle_key_event(KeyEvent::new(KeyCode::Char('s'), KeyModifiers::CONTROL))
        else {
            panic!("ctrl+s should submit");
        };
        assert_eq!(submission.id, "gw");
        assert_eq!(submission.api_key.as_deref(), Some("sk-1"));
    }

    fn render_text(form: &mut CustomProviderForm, width: u16, height: u16) -> String {
        use ratatui::{backend::TestBackend, Terminal};
        let colors = crate::theme::Theme::load_builtin_default().get_colors(true);
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        terminal
            .draw(|frame| form.render(frame, frame.area(), &colors))
            .unwrap();
        let buffer = terminal.backend().buffer().clone();
        (0..buffer.area.height)
            .map(|y| {
                (0..buffer.area.width)
                    .map(|x| buffer[(x, y)].symbol().to_string())
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[test]
    fn renders_labels_masks_api_key_and_shows_errors() {
        let mut form = CustomProviderForm::new();
        form.show();
        type_text(&mut form, "gw");
        form.handle_key_event(press(KeyCode::BackTab));
        type_text(&mut form, "sk-visible-secret");
        form.set_error("Base URL is required");

        let text = render_text(&mut form, 100, 30);
        assert!(text.contains("Custom OpenAI-compatible provider"));
        assert!(text.contains("Base URL"));
        assert!(text.contains("gw"));
        assert!(!text.contains("sk-visible-secret"));
        assert!(text.contains("•••"));
        assert!(text.contains("Base URL is required"));
    }

    #[test]
    fn rendering_in_tiny_terminals_does_not_panic() {
        let mut form = CustomProviderForm::new();
        form.show();
        type_text(&mut form, "a-very-long-provider-identifier-that-overflows");
        for (width, height) in [(1, 1), (10, 4), (30, 8), (64, 20)] {
            render_text(&mut form, width, height);
        }
    }

    #[test]
    fn escape_cancels_and_clears_state() {
        let mut form = CustomProviderForm::new();
        form.show();
        type_text(&mut form, "gw");
        form.set_error("bad");

        assert_eq!(
            form.handle_key_event(press(KeyCode::Esc)),
            CustomProviderFormAction::Cancelled
        );
        assert!(!form.is_visible());
        form.show();
        assert!(form.submission().id.is_empty());
        assert!(form.error.is_none());
    }
}
