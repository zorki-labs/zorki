use std::fmt;
use std::io::{self, Write};

use unicode_width::UnicodeWidthChar;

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
        self.styled("1", title)
    }

    pub(crate) fn elapsed(&mut self, duration: std::time::Duration) -> io::Result<()> {
        self.styled("2", format_args!("Elapsed: {} ms", duration.as_millis()))
    }

    fn styled(&mut self, sgr: &str, text: fmt::Arguments<'_>) -> io::Result<()> {
        if self.layout.color {
            writeln!(self.out, "\x1b[{sgr}m{text}\x1b[0m")
        } else {
            writeln!(self.out, "{text}")
        }
    }

    pub(super) fn line(&mut self, padding: &str, mut text: &str) -> io::Result<()> {
        let width = self.layout.columns.saturating_sub(padding.len()).max(2);
        loop {
            let Some(split) = wrap_at(text, width) else {
                return writeln!(self.out, "{padding}{text}");
            };
            writeln!(self.out, "{padding}{}", &text[..split])?;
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
    let mut columns = 0;
    let mut space = None;
    for (index, letter) in text.char_indices() {
        columns += letter.width().unwrap_or_default();
        if columns > width {
            return Some(space.unwrap_or(index));
        }
        if letter == ' ' && index > 0 {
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
    fn heading_uses_the_same_text_in_plain_and_styled_output() {
        let mut bytes = Vec::new();
        Text::new(&mut bytes, Layout::new(80, true))
            .heading(format_args!("Zorki · Inspect"))
            .unwrap();
        assert_eq!(bytes, b"\x1b[1mZorki \xc2\xb7 Inspect\x1b[0m\n");
    }
}
