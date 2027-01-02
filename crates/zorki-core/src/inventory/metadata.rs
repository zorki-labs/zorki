use serde::Deserialize;
use serde_json::Value;
use unicode_normalization::UnicodeNormalization;

use super::{InputIssue, MetadataIssue};
use crate::base::MAX_INPUT_BYTES;

#[derive(Deserialize)]
struct Frontmatter {
    name: Option<Value>,
    description: Option<Value>,
}

pub(crate) struct Manifest<'a> {
    pub(crate) bytes: &'a [u8],
    pub(crate) header: Header<'a>,
}

pub(crate) enum Header<'a> {
    Missing,
    Unclosed,
    Delimited { yaml: &'a [u8], body_start: usize },
}

impl<'a> Manifest<'a> {
    pub(crate) fn new(input: Result<&'a [u8], InputIssue>) -> Result<Self, InputIssue> {
        let bytes = input?;
        if bytes.len() > MAX_INPUT_BYTES {
            return Err(InputIssue::FileLimit);
        }
        let content = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
        Ok(Self {
            bytes: content,
            header: split_header(content),
        })
    }
}

fn split_header(content: &[u8]) -> Header<'_> {
    let bytes = content.trim_ascii_start();
    let mut lines = bytes.split_inclusive(|byte| *byte == b'\n');
    let Some(first_line) = lines.next().filter(|line| line.trim_ascii_end() == b"---") else {
        return Header::Missing;
    };
    let rest = &bytes[first_line.len()..];
    let mut offset = 0;
    for line in lines {
        if line.trim_ascii_end() == b"---" {
            return Header::Delimited {
                yaml: &rest[..offset],
                body_start: content.len() - rest.len() + offset + line.len(),
            };
        }
        offset += line.len();
    }
    Header::Unclosed
}

fn parse(input: Result<&Manifest<'_>, InputIssue>) -> Result<Frontmatter, MetadataIssue> {
    let manifest = input.map_err(MetadataIssue::Read)?;
    let header = match manifest.header {
        Header::Missing => return Err(MetadataIssue::MissingFrontmatter),
        // The metadata parser has historically required a complete opening line.
        Header::Unclosed if !manifest.bytes.trim_ascii_start().contains(&b'\n') => {
            return Err(MetadataIssue::MissingFrontmatter);
        }
        Header::Unclosed => return Err(MetadataIssue::InvalidFrontmatter),
        Header::Delimited { yaml, .. } => {
            std::str::from_utf8(yaml).map_err(|_| MetadataIssue::InvalidFrontmatter)?
        }
    };
    if header.trim().is_empty() {
        return Ok(Frontmatter {
            name: None,
            description: None,
        });
    }

    let mut options = serde_saphyr::Options::default();
    let mut budget = serde_saphyr::Budget::default();
    budget.max_depth = 16;
    budget.max_events = 4096;
    budget.max_aliases = 0;
    budget.max_anchors = 0;
    budget.max_documents = 1;
    budget.flow_nesting_limit = 16;
    options.budget = Some(budget);
    options.reject_unsupported_tags = true;
    serde_saphyr::from_str_with_options(header, options)
        .map_err(|_| MetadataIssue::InvalidFrontmatter)
}

pub(super) fn read(
    folder: &str,
    compare_folder_name: bool,
    input: Result<&Manifest<'_>, InputIssue>,
) -> (String, Option<String>, Vec<MetadataIssue>) {
    let frontmatter = match parse(input) {
        Ok(frontmatter) => frontmatter,
        Err(issue) => return (folder.into(), None, vec![issue]),
    };
    let mut issues = Vec::new();
    let declared_name = frontmatter.name.as_ref().and_then(Value::as_str);
    let name = match declared_name.and_then(normalized_name) {
        Some(name) => {
            if compare_folder_name && !folder.nfkc().eq(name.chars()) {
                issues.push(MetadataIssue::NameMismatch);
            }
            name
        }
        None => {
            issues.push(if frontmatter.name.is_none() {
                MetadataIssue::MissingName
            } else {
                MetadataIssue::InvalidName
            });
            folder.into()
        }
    };
    let description = match frontmatter.description {
        Some(Value::String(description)) if description.chars().count() > 1024 => {
            issues.push(MetadataIssue::InvalidDescription);
            None
        }
        Some(Value::String(description)) if !description.trim().is_empty() => {
            let display = display_description(&description);
            if display.is_none() {
                issues.push(MetadataIssue::DescriptionOmitted);
            }
            display
        }
        Some(Value::String(_)) | None => {
            issues.push(MetadataIssue::MissingDescription);
            None
        }
        Some(_) => {
            issues.push(MetadataIssue::InvalidDescription);
            None
        }
    };
    (name, description, issues)
}

pub(crate) fn normalized_name(input: &str) -> Option<String> {
    let name: String = input.trim().nfkc().take(65).collect();
    let valid = !name.is_empty()
        && name.chars().count() <= 64
        && !name.starts_with('-')
        && !name.ends_with('-')
        && !name.contains("--")
        && name.chars().all(|ch| ch.is_alphanumeric() || ch == '-')
        && name.chars().flat_map(char::to_lowercase).eq(name.chars());
    valid.then_some(name)
}

fn display_description(description: &str) -> Option<String> {
    const SENSITIVE: &[&str] = &[
        "authorization",
        "bearer",
        "password",
        "passwd",
        "secret",
        "credential",
        "api key",
        "api-key",
        "apikey",
        "access token",
        "private key",
        "token=",
    ];

    let lower = description.to_ascii_lowercase();
    let suspicious_fragment = description
        .split(|c: char| !c.is_ascii_alphanumeric() && c != '-' && c != '_')
        .any(|token| {
            token.len() >= 24
                && token.bytes().any(|b| b.is_ascii_digit())
                && token.bytes().any(|b| b.is_ascii_alphabetic())
        });
    if description.contains(['/', '\\', '@', '=', '$', '`', '<', '>'])
        || SENSITIVE.iter().any(|marker| lower.contains(marker))
        || suspicious_fragment
        || description.chars().any(|c| {
            (!matches!(c, '\n' | '\r' | '\t') && c.is_control())
                || matches!(c, '\u{061c}' | '\u{200e}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        })
    {
        return None;
    }
    let plain = description.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut chars = plain.chars();
    let mut display: String = chars.by_ref().take(159).collect();
    if chars.next().is_some() {
        display.push('…');
    }
    Some(display)
}
