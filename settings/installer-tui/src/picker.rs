use super::*;
use uflinux_locale as locale;

pub struct Picker {
    pub kind: Kind,
    choices: Vec<locale::Choice>,
    results: Vec<usize>,
    query: String,
    cursor: usize,
    current: String,
    flags: bool,
}

impl Picker {
    pub fn new(kind: Kind, app: &App) -> Self {
        let current = app.wizard.preferences().selected(kind);
        let choices = locale::choices(
            kind,
            app.wizard.language.locale,
            &current,
            &app.tr(mark("Follow display language")),
        );
        let cursor = choices
            .iter()
            .position(|row| row.id == current)
            .unwrap_or_default();
        let flags = !matches!(
            std::env::var("TERM").as_deref(),
            Err(_) | Ok("linux" | "dumb" | "vt100" | "vt220")
        );
        Self {
            kind,
            results: (0..choices.len()).collect(),
            choices,
            query: String::new(),
            cursor,
            current,
            flags,
        }
    }
    pub fn selected(&self) -> Option<&str> {
        self.results
            .get(self.cursor)
            .map(|i| self.choices[*i].id.as_str())
    }
    pub fn key(&mut self, code: KeyCode) {
        let end = self.results.len().saturating_sub(1);
        match code {
            KeyCode::Up => self.cursor = self.cursor.saturating_sub(1),
            KeyCode::Down => self.cursor = (self.cursor + 1).min(end),
            KeyCode::Home => self.cursor = 0,
            KeyCode::End => self.cursor = end,
            KeyCode::PageUp => self.cursor = self.cursor.saturating_sub(8),
            KeyCode::PageDown => self.cursor = (self.cursor + 8).min(end),
            KeyCode::Char(_) | KeyCode::Backspace => {
                if let KeyCode::Char(c) = code {
                    if self.query.len() < 128 {
                        self.query.push(c)
                    }
                } else {
                    self.query.pop();
                }
                let q = locale::fold(&self.query);
                self.results.clear();
                self.results.extend(
                    self.choices
                        .iter()
                        .enumerate()
                        .filter(|(_, r)| r.matches(&q))
                        .map(|(i, _)| i),
                );
                self.cursor = 0;
            }
            _ => (),
        }
    }
    pub fn draw(&self, app: &App, frame: &mut Frame) {
        let tr = |s| app.tr(s);
        let title = match self.kind {
            Kind::Display => tr("Display language"),
            Kind::Region => tr("Regional formats"),
            Kind::Keyboard => tr("Keyboard layout"),
        };
        let area = frame.area();
        let border = Block::bordered()
            .border_type(BorderType::Rounded)
            .title(title);
        let inner = border.inner(area);
        frame.render_widget(border, area);
        let parts = Layout::vertical([
            Constraint::Length(2),
            Constraint::Min(1),
            Constraint::Length(2),
            Constraint::Length(2),
        ])
        .split(inner);
        frame.render_widget(
            Paragraph::new(format!(" {}  {}▏", tr("Search"), self.query)).bold(),
            parts[0],
        );
        let limit = usize::from(parts[1].height);
        let from = self
            .cursor
            .saturating_sub(limit / 2)
            .min(self.results.len().saturating_sub(limit));
        let mut lines = Vec::new();
        for (i, index) in self.results.iter().enumerate().skip(from).take(limit) {
            let row = &self.choices[*index];
            let prefix = if i == self.cursor { "›" } else { " " };
            let check = if row.id == self.current { "✓" } else { " " };
            let plain = if self.kind == Kind::Keyboard {
                row.id.split(':').next().unwrap_or_default()
            } else {
                locale::base(&row.id).rsplit('_').next().unwrap_or_default()
            };
            let icon = if self.flags {
                row.flag.clone()
            } else {
                format!("[{plain}]")
            };
            let line = format!("{prefix} {check} {icon} {}  {}", row.title, row.detail);
            lines.push(if i == self.cursor {
                Line::from(line.fg(Color::LightCyan).bold())
            } else {
                Line::from(line)
            });
        }
        if lines.is_empty() {
            lines.push(Line::from(tr("No matches")))
        }
        frame.render_widget(Paragraph::new(lines), parts[1]);
        if let Some(id) = self.selected() {
            let detail = match self.kind {
                Kind::Display if Language::from_code(id).fallback(catalog_domain()) => {
                    tr(if setup_process() {
                        setup_msg(
                            "Setup will continue in English. Your desktop will use the selected language.",
                        )
                    } else {
                        install_msg(
                            "The installer will use English. Your selected language will be installed.",
                        )
                    })
                }
                Kind::Display => tr("Translation available"),
                Kind::Region => {
                    let [number, date, _, time] = locale::preview(if id == "auto" {
                        app.wizard.language.locale
                    } else {
                        id
                    });
                    format!("{number} · {date} · {time}")
                }
                Kind::Keyboard => id.to_owned(),
            };
            frame.render_widget(Paragraph::new(detail).wrap(Wrap { trim: true }), parts[2]);
        }
        frame.render_widget(
            Paragraph::new(tr("↑↓ Move · Enter Select · Esc Cancel"))
                .block(Block::default().borders(Borders::TOP)),
            parts[3],
        );
    }
}
