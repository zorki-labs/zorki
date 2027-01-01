use std::fmt::Write as _;

use zorki_core::mcp::Format;

pub(crate) fn lookup_key(format: Format, name: &str) -> String {
    let section = format.server_section();
    let json = format != Format::CodexToml;
    if !json && bare_key(name) {
        return format!("{section}.{name}");
    }

    let mut key = String::from(section);
    key.push_str(if json { "[\"" } else { ".\"" });
    for character in name.chars() {
        match character {
            '"' | '\\' => {
                key.push('\\');
                key.push(character);
            }
            character if character.is_control() || is_bidi_control(character) => {
                let _ = write!(key, "\\u{:04X}", u32::from(character));
            }
            character => key.push(character),
        }
    }
    key.push('"');
    if json {
        key.push(']');
    }
    key
}

pub(crate) fn terminal_key(format: Format, name: &str) -> String {
    if format == Format::CodexToml && !bare_key(name) {
        format!("{}.{name:?}", format.server_section())
    } else {
        lookup_key(format, name)
    }
}

fn bare_key(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
}

pub(crate) fn is_bidi_control(character: char) -> bool {
    // Unicode Bidi_Control characters can reorder visible terminal text.
    matches!(
        character,
        '\u{061C}' | '\u{200E}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}'
    )
}
