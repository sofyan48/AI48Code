//! Form for adding a remote MCP server from `/mcp` (connector-style).
//!
//! The user picks a name, URL, and how the server authenticates: browser
//! OAuth (optionally with a pre-registered client), static HTTP headers, or
//! nothing. The app persists the result through `crate::mcp::add`.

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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum McpAuthMode {
    OAuth,
    Headers,
    None,
}

impl McpAuthMode {
    const ALL: [Self; 3] = [Self::OAuth, Self::Headers, Self::None];

    fn label(self) -> &'static str {
        match self {
            Self::OAuth => "OAuth (sign in with browser)",
            Self::Headers => "Custom headers (API key / token)",
            Self::None => "None",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum McpServerAuth {
    OAuth {
        client_id: Option<String>,
        client_secret: Option<String>,
        scope: Option<String>,
    },
    Headers(Vec<(String, String)>),
    None,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct McpServerSubmission {
    pub name: String,
    pub url: String,
    pub auth: McpServerAuth,
    pub global: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum McpServerFormAction {
    Submitted(McpServerSubmission),
    Cancelled,
    Continue,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Field {
    Name,
    Url,
    Auth,
    ClientId,
    ClientSecret,
    Scope,
    Headers,
    Location,
}

const TEXT_FIELDS: [Field; 6] = [
    Field::Name,
    Field::Url,
    Field::ClientId,
    Field::ClientSecret,
    Field::Scope,
    Field::Headers,
];

impl Field {
    fn label(self) -> &'static str {
        match self {
            Self::Name => "Name",
            Self::Url => "Server URL",
            Self::Auth => "Authentication",
            Self::ClientId => "OAuth client ID (optional)",
            Self::ClientSecret => "OAuth client secret (optional)",
            Self::Scope => "OAuth scope (optional)",
            Self::Headers => "Headers (Name: value; separate with ;)",
            Self::Location => "Save to",
        }
    }

    fn placeholder(self) -> &'static str {
        match self {
            Self::Name => "linear",
            Self::Url => "https://mcp.example.com/mcp",
            Self::ClientId => "Leave empty for dynamic registration",
            Self::ClientSecret => "Paste here",
            Self::Scope => "Use the server default",
            Self::Headers => "Authorization: Bearer {env:MY_TOKEN}",
            Self::Auth | Self::Location => "",
        }
    }

    fn is_choice(self) -> bool {
        matches!(self, Self::Auth | Self::Location)
    }

    fn text_index(self) -> usize {
        TEXT_FIELDS
            .iter()
            .position(|field| *field == self)
            .expect("text field")
    }
}

#[derive(Debug, Clone)]
pub struct McpServerForm {
    visible: bool,
    focused: Field,
    auth: McpAuthMode,
    global: bool,
    fields: [TextArea<'static>; TEXT_FIELDS.len()],
    error: Option<String>,
}

fn new_field(index: usize) -> TextArea<'static> {
    let kind = TEXT_FIELDS[index];
    let mut field = TextArea::default();
    field.set_placeholder_text(kind.placeholder());
    if kind == Field::ClientSecret {
        field.set_mask_char('•');
    }
    field
}

impl McpServerForm {
    pub fn new() -> Self {
        Self {
            visible: false,
            focused: Field::Name,
            auth: McpAuthMode::OAuth,
            // User-level like Claude connectors; keeps secrets out of repos.
            global: true,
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
        if self.focused.is_choice() {
            return;
        }
        let single_line: String = text
            .chars()
            .filter(|ch| !matches!(ch, '\n' | '\r'))
            .collect();
        self.fields[self.focused.text_index()].insert_str(single_line);
    }

    fn visible_fields(&self) -> Vec<Field> {
        let mut fields = vec![Field::Name, Field::Url, Field::Auth];
        match self.auth {
            McpAuthMode::OAuth => {
                fields.extend([Field::ClientId, Field::ClientSecret, Field::Scope])
            }
            McpAuthMode::Headers => fields.push(Field::Headers),
            McpAuthMode::None => {}
        }
        fields.push(Field::Location);
        fields
    }

    fn value(&self, field: Field) -> String {
        self.fields[field.text_index()]
            .lines()
            .join("")
            .trim()
            .to_string()
    }

    fn optional(&self, field: Field) -> Option<String> {
        Some(self.value(field)).filter(|value| !value.is_empty())
    }

    fn submission(&self) -> Result<McpServerSubmission, String> {
        let name = self.value(Field::Name);
        if name.is_empty() {
            return Err("Name is required".to_string());
        }
        if name.chars().any(|ch| ch.is_control() || ch.is_whitespace()) {
            return Err("Name cannot contain spaces".to_string());
        }
        let url = self.value(Field::Url);
        if url.is_empty() {
            return Err("Server URL is required".to_string());
        }
        let valid_url = url::Url::parse(&url)
            .ok()
            .is_some_and(|parsed| matches!(parsed.scheme(), "http" | "https") && parsed.has_host());
        if !valid_url {
            return Err("Server URL must start with http:// or https://".to_string());
        }
        let auth = match self.auth {
            McpAuthMode::OAuth => McpServerAuth::OAuth {
                client_id: self.optional(Field::ClientId),
                client_secret: self.optional(Field::ClientSecret),
                scope: self.optional(Field::Scope),
            },
            McpAuthMode::Headers => {
                let headers = parse_headers(&self.value(Field::Headers))?;
                if headers.is_empty() {
                    return Err("Add at least one header, or choose another auth".to_string());
                }
                McpServerAuth::Headers(headers)
            }
            McpAuthMode::None => McpServerAuth::None,
        };
        Ok(McpServerSubmission {
            name,
            url,
            auth,
            global: self.global,
        })
    }

    fn submit(&mut self) -> McpServerFormAction {
        match self.submission() {
            Ok(submission) => McpServerFormAction::Submitted(submission),
            Err(error) => {
                self.error = Some(error);
                McpServerFormAction::Continue
            }
        }
    }

    fn move_focus(&mut self, delta: isize) {
        let fields = self.visible_fields();
        let current = fields
            .iter()
            .position(|field| *field == self.focused)
            .unwrap_or(0) as isize;
        let len = fields.len() as isize;
        self.focused = fields[((current + delta).rem_euclid(len)) as usize];
    }

    fn is_last(&self) -> bool {
        self.visible_fields().last() == Some(&self.focused)
    }

    fn cycle_choice(&mut self, delta: isize) {
        match self.focused {
            Field::Auth => {
                let index = McpAuthMode::ALL
                    .iter()
                    .position(|mode| *mode == self.auth)
                    .unwrap_or(0) as isize;
                let len = McpAuthMode::ALL.len() as isize;
                self.auth = McpAuthMode::ALL[((index + delta).rem_euclid(len)) as usize];
            }
            Field::Location => self.global = !self.global,
            _ => {}
        }
    }

    pub fn handle_key_event(&mut self, event: KeyEvent) -> McpServerFormAction {
        if !self.visible || event.kind != KeyEventKind::Press {
            return McpServerFormAction::Continue;
        }

        match event.code {
            KeyCode::Esc => {
                self.hide();
                McpServerFormAction::Cancelled
            }
            KeyCode::Tab | KeyCode::Down => {
                self.move_focus(1);
                McpServerFormAction::Continue
            }
            KeyCode::BackTab | KeyCode::Up => {
                self.move_focus(-1);
                McpServerFormAction::Continue
            }
            KeyCode::Char('s') if event.modifiers == KeyModifiers::CONTROL => self.submit(),
            KeyCode::Enter if self.is_last() => self.submit(),
            KeyCode::Enter => {
                self.move_focus(1);
                McpServerFormAction::Continue
            }
            KeyCode::Char('c') if event.modifiers == KeyModifiers::CONTROL => {
                McpServerFormAction::Continue
            }
            KeyCode::Left if self.focused.is_choice() => {
                self.error = None;
                self.cycle_choice(-1);
                McpServerFormAction::Continue
            }
            KeyCode::Right | KeyCode::Char(' ') if self.focused.is_choice() => {
                self.error = None;
                self.cycle_choice(1);
                McpServerFormAction::Continue
            }
            _ if self.focused.is_choice() => McpServerFormAction::Continue,
            _ => {
                self.error = None;
                input_textarea(&mut self.fields[self.focused.text_index()], event);
                McpServerFormAction::Continue
            }
        }
    }

    fn choice_text(&self, field: Field) -> String {
        match field {
            Field::Auth => self.auth.label().to_string(),
            Field::Location => if self.global {
                "Global (all projects)"
            } else {
                "This project"
            }
            .to_string(),
            _ => String::new(),
        }
    }

    fn hint_text(&self) -> &'static str {
        match self.auth {
            McpAuthMode::OAuth => "You'll sign in with your browser after saving.",
            McpAuthMode::Headers => "Sent on every request. Use {env:VAR} to keep secrets out.",
            McpAuthMode::None => "Connect without authentication.",
        }
    }

    pub fn render(&mut self, frame: &mut Frame, area: Rect, colors: &ThemeColors) {
        if !self.visible {
            return;
        }

        let fields = self.visible_fields();
        const DIALOG_WIDTH: u16 = 70;
        const PADDING: u16 = 2;
        // title + blank + N × (label + field + gap) + hint + error + footer
        let wanted_height = 2 + (fields.len() as u16) * 3 + 3 + PADDING;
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
        for _ in 0..fields.len() {
            constraints.extend([
                Constraint::Length(1),
                Constraint::Length(1),
                Constraint::Length(1),
            ]);
        }
        constraints.extend([
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Length(1),
        ]);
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
                "Add remote MCP server",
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
        for (index, field) in fields.iter().copied().enumerate() {
            let label_row = rows[2 + index * 3];
            let field_row = rows[3 + index * 3];
            let focused = field == self.focused;
            let marker = if focused { "› " } else { "  " };
            frame.render_widget(
                Paragraph::new(Line::from(vec![
                    Span::styled(marker, Style::default().fg(colors.primary)),
                    Span::styled(
                        field.label(),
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

            if field.is_choice() {
                let arrow = Style::default().fg(if focused {
                    colors.primary
                } else {
                    colors.text_weak
                });
                frame.render_widget(
                    Paragraph::new(Line::from(vec![
                        Span::styled("‹ ", arrow),
                        Span::styled(self.choice_text(field), Style::default().fg(colors.text)),
                        Span::styled(" ›", arrow),
                    ])),
                    field_area,
                );
                continue;
            }

            let textarea = &mut self.fields[field.text_index()];
            // A single hardware caret marks the focused field.
            let text_style = textarea.style();
            textarea.set_cursor_style(text_style);
            frame.render_widget(&*textarea, field_area);

            if focused && field_area.width > 0 {
                use unicode_width::UnicodeWidthStr;
                let (_, col) = textarea.cursor();
                let shown: String = if field == Field::ClientSecret {
                    "•".repeat(col)
                } else {
                    textarea.lines()[0].chars().take(col).collect()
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

        let base = 2 + fields.len() * 3;
        frame.render_widget(
            Paragraph::new(Span::styled(
                self.hint_text(),
                Style::default().fg(colors.text_weak),
            )),
            rows[base],
        );
        if let Some(error) = &self.error {
            frame.render_widget(
                Paragraph::new(Span::styled(
                    error.as_str(),
                    Style::default().fg(colors.error),
                )),
                rows[base + 1],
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
        let mut footer = vec![key("tab"), hint(" next  ")];
        if self.focused.is_choice() {
            footer.extend([key("←/→"), hint(" change  ")]);
        }
        footer.extend([
            key("enter"),
            hint(if self.is_last() { " save  " } else { " next  " }),
            key("ctrl+s"),
            hint(" save"),
        ]);
        frame.render_widget(Paragraph::new(Line::from(footer)), rows[base + 2]);
    }
}

impl Default for McpServerForm {
    fn default() -> Self {
        Self::new()
    }
}

/// Parses `Name: value; Other: value` (also accepts `Name=value`).
pub fn parse_headers(text: &str) -> Result<Vec<(String, String)>, String> {
    let mut headers = Vec::new();
    for entry in text.split(';').map(str::trim).filter(|e| !e.is_empty()) {
        let split = match (entry.find(':'), entry.find('=')) {
            (Some(colon), Some(eq)) => Some(colon.min(eq)),
            (Some(index), None) | (None, Some(index)) => Some(index),
            (None, None) => None,
        };
        let Some(index) = split else {
            return Err(format!("Invalid header '{entry}'. Use Name: value"));
        };
        let name = entry[..index].trim();
        let value = entry[index + 1..].trim();
        let valid_name = !name.is_empty()
            && name
                .chars()
                .all(|ch| ch.is_ascii_alphanumeric() || "!#$%&'*+-.^_`|~".contains(ch));
        if !valid_name {
            return Err(format!("Invalid header name '{name}'"));
        }
        if value.is_empty() {
            return Err(format!("Header '{name}' needs a value"));
        }
        headers.push((name.to_string(), value.to_string()));
    }
    Ok(headers)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    fn type_text(form: &mut McpServerForm, text: &str) {
        for ch in text.chars() {
            form.handle_key_event(press(KeyCode::Char(ch)));
        }
    }

    fn ctrl_s() -> KeyEvent {
        KeyEvent::new(KeyCode::Char('s'), KeyModifiers::CONTROL)
    }

    #[test]
    fn oauth_is_the_default_and_submits_optional_client() {
        let mut form = McpServerForm::new();
        form.show();
        type_text(&mut form, "linear");
        form.handle_key_event(press(KeyCode::Enter));
        type_text(&mut form, "https://mcp.linear.app/mcp");
        form.handle_key_event(press(KeyCode::Enter)); // auth
        form.handle_key_event(press(KeyCode::Enter)); // client id
        type_text(&mut form, "cid");

        let action = form.handle_key_event(ctrl_s());
        assert_eq!(
            action,
            McpServerFormAction::Submitted(McpServerSubmission {
                name: "linear".to_string(),
                url: "https://mcp.linear.app/mcp".to_string(),
                auth: McpServerAuth::OAuth {
                    client_id: Some("cid".to_string()),
                    client_secret: None,
                    scope: None,
                },
                global: true,
            })
        );
        assert!(
            form.is_visible(),
            "form stays open until the app accepts it"
        );
    }

    #[test]
    fn header_mode_parses_headers_and_project_scope() {
        let mut form = McpServerForm::new();
        form.show();
        type_text(&mut form, "api");
        form.handle_key_event(press(KeyCode::Tab));
        type_text(&mut form, "https://api.example.com/mcp");
        form.handle_key_event(press(KeyCode::Tab));
        form.handle_key_event(press(KeyCode::Right)); // Headers
        form.handle_key_event(press(KeyCode::Tab));
        form.insert_text("Authorization: Bearer a=b; X-Org=acme\n");
        form.handle_key_event(press(KeyCode::Tab));
        form.handle_key_event(press(KeyCode::Char(' '))); // project

        let McpServerFormAction::Submitted(submission) =
            form.handle_key_event(press(KeyCode::Enter))
        else {
            panic!("enter on the last field should submit");
        };
        assert!(!submission.global);
        assert_eq!(
            submission.auth,
            McpServerAuth::Headers(vec![
                ("Authorization".to_string(), "Bearer a=b".to_string()),
                ("X-Org".to_string(), "acme".to_string()),
            ])
        );
    }

    #[test]
    fn validation_errors_keep_the_form_open() {
        let mut form = McpServerForm::new();
        form.show();
        assert_eq!(
            form.handle_key_event(ctrl_s()),
            McpServerFormAction::Continue
        );
        assert_eq!(form.error.as_deref(), Some("Name is required"));

        type_text(&mut form, "x");
        form.handle_key_event(press(KeyCode::Tab));
        type_text(&mut form, "ftp://nope");
        form.handle_key_event(ctrl_s());
        assert!(form.error.as_deref().unwrap().contains("http"));

        assert!(parse_headers("NoSeparator").is_err());
        assert!(parse_headers("Bad Name: v").is_err());
        assert!(parse_headers("Empty:").is_err());
    }

    #[test]
    fn auth_choice_changes_visible_fields() {
        let mut form = McpServerForm::new();
        assert!(form.visible_fields().contains(&Field::ClientId));
        form.auth = McpAuthMode::None;
        assert_eq!(
            form.visible_fields(),
            vec![Field::Name, Field::Url, Field::Auth, Field::Location]
        );
    }

    #[test]
    fn rendering_masks_secret_and_survives_tiny_terminals() {
        use ratatui::{backend::TestBackend, Terminal};
        let colors = crate::theme::Theme::load_builtin_default().get_colors(true);
        let mut form = McpServerForm::new();
        form.show();
        form.focused = Field::ClientSecret;
        type_text(&mut form, "very-secret");
        for (width, height) in [(1, 1), (10, 4), (30, 8), (100, 40)] {
            let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
            terminal
                .draw(|frame| form.render(frame, frame.area(), &colors))
                .unwrap();
            if width == 100 {
                let buffer = terminal.backend().buffer().clone();
                let text: String = buffer.content().iter().map(|c| c.symbol()).collect();
                assert!(text.contains("Add remote MCP server"));
                assert!(!text.contains("very-secret"));
            }
        }
    }
}
