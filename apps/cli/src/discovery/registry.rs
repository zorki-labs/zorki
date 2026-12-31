#[cfg(any(target_os = "linux", target_os = "macos"))]
pub(super) mod baseline;

use std::path::Path;

#[cfg(unix)]
use zorki_core::inventory::SourceKind;
use zorki_core::mcp::Format;

use super::agents::{claude_code, codex, cursor};
use super::configuration::Configuration;
use super::locations::SkillGroup;
use super::shared;

pub(super) const CONFIGURATIONS: [Configuration; 3] =
    [codex::CONFIG, cursor::CONFIG, claude_code::CONFIG];

pub(super) fn skill_groups() -> impl Iterator<Item = &'static SkillGroup> {
    // Keep the collection order stable because groups share a read budget.
    [
        shared::SKILLS,
        claude_code::SKILLS,
        cursor::SKILLS,
        codex::SKILLS,
    ]
    .into_iter()
    .flatten()
}

#[cfg(unix)]
pub(super) fn skill_location(
    kind: SourceKind,
) -> Option<(&'static SkillGroup, Option<&'static str>)> {
    skill_groups().find_map(|group| {
        if group.kind == kind {
            return Some((group, None));
        }
        group
            .nested
            .iter()
            .find(|child| child.kind == kind)
            .map(|child| (group, Some(child.name)))
    })
}

pub(crate) fn parse_format(id: &str) -> Result<Format, &'static str> {
    CONFIGURATIONS
        .iter()
        .find(|config| config.id == id)
        .map(|config| config.format)
        .ok_or("Unknown configuration format.")
}

pub(crate) fn file_format(path: &Path, explicit: Option<Format>) -> Result<Format, &'static str> {
    let filename = path.file_name().unwrap_or_default();
    let extension = path.extension();
    explicit
        .or_else(|| {
            CONFIGURATIONS
                .iter()
                .find(|config| {
                    filename == config.filename
                        || extension
                            .zip(config.extension)
                            .is_some_and(|(actual, supported)| {
                                actual.eq_ignore_ascii_case(supported)
                            })
                })
                .map(|config| config.format)
        })
        .ok_or(
            "Cannot infer the configuration format from this filename. Select a format explicitly.",
        )
}

#[cfg(feature = "browser")]
pub(crate) fn configuration_formats() -> impl Iterator<Item = (&'static str, Format)> {
    CONFIGURATIONS
        .iter()
        .map(|config| (config.id, config.format))
}
