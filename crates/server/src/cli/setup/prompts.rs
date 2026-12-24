//! What the menu needs of a terminal, so that tests can answer in its place.

use inquire::{
    Confirm, InquireError, Password, PasswordDisplayMode, Select, Text,
    ui::{Attributes, Color, RenderConfig, StyleSheet, Styled},
};

/// Why a question got no answer.
#[derive(Debug, PartialEq, Eq)]
pub enum Leave {
    /// Esc: back to where one came from.
    Back,
    /// Ctrl+C.
    Quit,
    /// A sentence to show, after which it goes on.
    Failed(String),
}

pub type Answer<T> = Result<T, Leave>;

pub fn failed(error: impl std::fmt::Display) -> Leave {
    Leave::Failed(error.to_string())
}

/// So many lines that the question stays on a small window.
const PAGE: usize = 12;
/// More than this and typing finds a line sooner than the arrow keys.
const MANY: usize = 15;

pub trait Prompts {
    /// Returns the place of the line that was picked.
    fn choose(&mut self, question: &str, lines: &[String], start: usize) -> Answer<usize>;
    fn text(&mut self, question: &str, already: &str, help: &str) -> Answer<String>;
    /// Shows nothing of what is typed but its length.
    fn secret(&mut self, question: &str, help: &str) -> Answer<String>;
    fn agree(&mut self, question: &str) -> Answer<bool>;
    fn say(&mut self, sentence: &str);
}

/// What to do without an answer that is needed.
pub fn required(ui: &mut dyn Prompts, question: &str, already: &str, help: &str) -> Answer<String> {
    match ui.text(question, already, help)? {
        text if text.is_empty() => Err(Leave::Failed("沒有填寫，維持原本的設定".into())),
        text => Ok(text),
    }
}

/// The state and the remarks of a line belong to the menu, not to the answer.
fn picked(line: &str) -> &str {
    let end = line.find("  ").or_else(|| line.find('，'));
    &line[..end.unwrap_or(line.len())]
}

pub struct Terminal;

impl Terminal {
    pub fn new() -> Self {
        let accent = StyleSheet::new().with_fg(Color::LightCyan);
        let look = RenderConfig::default_colored()
            .with_prompt_prefix(Styled::new(""))
            .with_answered_prompt_prefix(Styled::new(""))
            .with_highlighted_option_prefix(Styled::new(">").with_fg(Color::LightCyan))
            .with_selected_option(Some(accent.with_attr(Attributes::BOLD)))
            .with_help_message(StyleSheet::new().with_fg(Color::DarkGrey))
            .with_canceled_prompt_indicator(Styled::new(""));
        inquire::set_global_render_config(match std::env::var_os("NO_COLOR") {
            Some(_) => RenderConfig::empty(),
            None => look,
        });
        Self
    }
}

fn given<T>(answer: Result<T, InquireError>) -> Answer<T> {
    answer.map_err(|error| match error {
        InquireError::OperationCanceled => Leave::Back,
        InquireError::OperationInterrupted => Leave::Quit,
        error => failed(error),
    })
}

impl Prompts for Terminal {
    fn choose(&mut self, question: &str, lines: &[String], start: usize) -> Answer<usize> {
        let contains = |typed: &str, _: &String, line: &str, _: usize| {
            line.to_lowercase()
                .contains(&typed.to_lowercase())
                .then_some(0)
        };
        let mut select = Select::new(question, lines.to_vec())
            .with_page_size(PAGE)
            .with_starting_cursor(start.min(lines.len().saturating_sub(1)))
            .with_scorer(&contains)
            .with_formatter(&|line| picked(line.value).to_owned());
        if lines.len() > MANY {
            select = select.with_help_message("輸入文字可以篩選，↑↓ 移動，Enter 選擇，Esc 返回");
        } else {
            select = select
                .without_filtering()
                .with_help_message("↑↓ 移動，Enter 選擇，Esc 返回");
        }
        given(select.raw_prompt()).map(|line| line.index)
    }

    fn text(&mut self, question: &str, already: &str, help: &str) -> Answer<String> {
        let mut text = Text::new(question).with_initial_value(already);
        if !help.is_empty() {
            text = text.with_help_message(help);
        }
        given(text.prompt()).map(|text| text.trim().to_owned())
    }

    fn secret(&mut self, question: &str, help: &str) -> Answer<String> {
        let mut secret = Password::new(question)
            .with_display_mode(PasswordDisplayMode::Masked)
            .without_confirmation();
        if !help.is_empty() {
            secret = secret.with_help_message(help);
        }
        given(secret.prompt()).map(|text| text.trim().to_owned())
    }

    fn agree(&mut self, question: &str) -> Answer<bool> {
        let confirm = Confirm::new(question)
            .with_default(true)
            .with_help_message("Enter 是，n 否")
            .with_default_value_formatter(&|_| "是".into())
            .with_formatter(&|is_agreed| if is_agreed { "是" } else { "否" }.into())
            .with_error_message("請輸入 y 或 n");
        given(confirm.prompt())
    }

    fn say(&mut self, sentence: &str) {
        println!("{sentence}");
    }
}

/// Replaces the last thing that was shown this way. A download calls it from
/// other threads, so it stands apart from the questions.
pub fn show_progress(sentence: &str) {
    use std::io::Write;
    let mut screen = std::io::stdout();
    // Only a line that was not drawn, so nothing is lost.
    let _ = write!(screen, "\r{sentence}").and_then(|()| screen.flush());
}

#[cfg(test)]
pub mod tests {
    use std::collections::VecDeque;

    use super::*;

    #[test]
    fn an_answer_is_shown_without_remarks() {
        assert_eq!(picked("朗讀      關閉"), "朗讀");
        assert_eq!(picked("內建，要下載 0.7 GB"), "內建");
        assert_eq!(picked("qwen3.8:27b"), "qwen3.8:27b");
    }

    /// Picks lines by how they start and types what it was given.
    #[derive(Default)]
    pub struct Script {
        pub answers: VecDeque<&'static str>,
        pub said: Vec<String>,
    }

    impl Script {
        pub fn new(answers: &[&'static str]) -> Self {
            Self {
                answers: answers.iter().copied().collect(),
                said: Vec::new(),
            }
        }

        fn next(&mut self) -> Answer<&'static str> {
            self.answers.pop_front().ok_or(Leave::Back)
        }
    }

    impl Prompts for Script {
        fn choose(&mut self, question: &str, lines: &[String], _: usize) -> Answer<usize> {
            let wanted = self.next()?;
            let place = lines.iter().position(|line| line.starts_with(wanted));
            Ok(place.unwrap_or_else(|| panic!("{question}: no {wanted} in {lines:?}")))
        }

        fn text(&mut self, _: &str, already: &str, _: &str) -> Answer<String> {
            Ok(match self.next()? {
                "" => already.to_owned(),
                typed => typed.to_owned(),
            })
        }

        fn secret(&mut self, _: &str, _: &str) -> Answer<String> {
            self.next().map(str::to_owned)
        }

        fn agree(&mut self, _: &str) -> Answer<bool> {
            Ok(self.next()? == "y")
        }

        fn say(&mut self, sentence: &str) {
            self.said.push(sentence.to_owned());
        }
    }
}
