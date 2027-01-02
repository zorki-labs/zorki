use std::fmt;
use std::io::{self, Write};

use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;
use zorki_core::coverage::Coverage;
use zorki_core::rules::Priority;

use crate::evidence::is_bidi_control;

#[derive(Clone, Copy)]
pub(crate) struct Layout {
    columns: usize,
    color: bool,
    quiet: bool,
}

impl Layout {
    #[cfg(test)]
    pub(crate) const PLAIN: Self = Self::new(80, false);

    pub(crate) const fn new(columns: usize, color: bool) -> Self {
        Self {
            columns,
            color,
            quiet: false,
        }
    }
    pub(crate) const fn with_quiet(self, quiet: bool) -> Self {
        Self { quiet, ..self }
    }
}

#[derive(Clone, Copy)]
pub(super) enum Tone {
    Plain,
    Heading,
    Complete,
    Warning,
    Observation,
    Error,
    Metadata,
}

impl Tone {
    fn sgr(self) -> Option<&'static str> {
        match self {
            Self::Plain => None,
            Self::Heading => Some("1"),
            Self::Complete => Some("32"),
            Self::Warning => Some("33"),
            Self::Observation => Some("36"),
            Self::Error => Some("31"),
            Self::Metadata => Some("2"),
        }
    }
}

pub(crate) struct Text<'a> {
    out: &'a mut dyn Write,
    layout: Layout,
}

impl<'a> Text<'a> {
    pub(crate) fn new(out: &'a mut dyn Write, layout: Layout) -> Self {
        Self { out, layout }
    }

    pub(super) fn quiet(&self) -> bool {
        self.layout.quiet
    }

    pub(crate) fn heading(&mut self, title: fmt::Arguments<'_>) -> io::Result<()> {
        self.tinted(Tone::Heading, "", &title.to_string())
    }

    pub(crate) fn coverage(&mut self, coverage: Coverage, detail: Option<&str>) -> io::Result<()> {
        let (tone, label) = match coverage {
            Coverage::Complete => (Tone::Complete, "Complete"),
            Coverage::Limited => (Tone::Warning, "Limited"),
            Coverage::Partial => (Tone::Warning, "Partial"),
        };
        let text = match detail {
            Some(detail) => format!("Coverage: {label} · {detail}"),
            None => format!("Coverage: {label}"),
        };
        self.tinted(tone, "  ", &text)
    }

    pub(super) fn finding(
        &mut self,
        id: &str,
        title: fmt::Arguments<'_>,
        priority: Priority,
    ) -> io::Result<()> {
        let tone = if priority == Priority::High {
            Tone::Error
        } else {
            Tone::Warning
        };
        self.diagnostic(tone, "finding", id, title)
    }

    pub(super) fn diagnostic(
        &mut self,
        tone: Tone,
        label: &str,
        id: &str,
        title: fmt::Arguments<'_>,
    ) -> io::Result<()> {
        writeln!(self)?;
        self.tinted(tone, "  ", &format!("{label}[{id}] {title}"))
    }

    pub(super) fn help(&mut self, id: &str) -> io::Result<()> {
        self.tinted(Tone::Metadata, "    ", &format!("Help  zorki explain {id}"))
    }

    pub(crate) fn elapsed(&mut self, duration: std::time::Duration) -> io::Result<()> {
        self.tinted(
            Tone::Metadata,
            "",
            &format!("Elapsed: {} ms", duration.as_millis()),
        )
    }

    pub(super) fn line(&mut self, padding: &str, text: &str) -> io::Result<()> {
        self.tinted(Tone::Plain, padding, text)
    }

    pub(super) fn tinted(&mut self, tone: Tone, padding: &str, mut text: &str) -> io::Result<()> {
        let width = self.layout.columns.saturating_sub(padding.len()).max(2);
        let style = if self.layout.color { tone.sgr() } else { None };
        loop {
            let split = wrap_at(text, width);
            let line = split.map_or(text, |end| &text[..end]);
            if let Some(sgr) = style {
                writeln!(self.out, "{padding}\x1b[{sgr}m{line}\x1b[0m")?;
            } else {
                writeln!(self.out, "{padding}{line}")?;
            }
            let Some(split) = split else {
                return Ok(());
            };
            text = text[split..].strip_prefix(' ').unwrap_or(&text[split..]);
        }
    }
}

impl Write for Text<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.out.write(bytes)
    }

    fn write_all(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.out.write_all(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.out.flush()
    }
}

fn wrap_at(text: &str, width: usize) -> Option<usize> {
    if text.is_ascii() {
        if text.len() <= width {
            return None;
        }
        let split = text.as_bytes()[1..=width]
            .iter()
            .rposition(|&byte| byte == b' ');
        return Some(split.map_or(width, |index| index + 1));
    }

    let mut columns = 0;
    let mut space = None;
    for (index, grapheme) in text.grapheme_indices(true) {
        columns += grapheme.width();
        if columns > width && index > 0 {
            return Some(space.unwrap_or(index));
        }
        if grapheme == " " && index > 0 {
            space = Some(index);
        }
    }
    None
}

pub(super) fn safe_text(text: &str) -> String {
    let mut output = String::with_capacity(text.len());
    for letter in text.chars() {
        if letter.is_control() || is_bidi_control(letter) {
            output.extend(letter.escape_unicode());
        } else {
            output.push(letter);
        }
    }
    output
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wraps_wide_names_and_escapes_control_characters() {
        let name = safe_text("資料資料\n\x1b\u{202e}");
        let mut bytes = Vec::new();
        Text::new(&mut bytes, Layout::new(8, false))
            .line("  ", &name)
            .unwrap();
        use unicode_width::UnicodeWidthStr;

        let rendered = String::from_utf8(bytes).unwrap();
        assert!(rendered.lines().all(|line| line.width() <= 8));
        assert_eq!(
            rendered.lines().map(str::trim_start).collect::<String>(),
            name
        );
    }

    #[test]
    fn wrapping_keeps_joined_emoji_and_combining_marks_together() {
        let mut bytes = Vec::new();
        Text::new(&mut bytes, Layout::new(6, false))
            .line("", "資料👩‍💻é")
            .unwrap();
        assert_eq!(String::from_utf8(bytes).unwrap(), "資料👩‍💻\né\n");
        assert_eq!(wrap_at("資料👩‍💻", 5), Some("資料".len()));
    }

    #[test]
    fn heading_uses_the_same_text_in_plain_and_styled_output() {
        let mut bytes = Vec::new();
        Text::new(&mut bytes, Layout::new(80, true))
            .heading(format_args!("Zorki · Inspect"))
            .unwrap();
        assert_eq!(bytes, b"\x1b[1mZorki \xc2\xb7 Inspect\x1b[0m\n");
    }
}
