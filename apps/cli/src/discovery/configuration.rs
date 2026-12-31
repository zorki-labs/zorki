use std::ffi::OsStr;

use zorki_core::inventory::InputIssue;
pub(crate) use zorki_core::inventory::{
    AssistantConfiguration as LocalSource, ConfigurationIssue as LocalError,
};
use zorki_core::mcp::{Format, Source, scan};

use super::locations::{RootOverride, UserRoots, borrow, open_relative};
use crate::local_fs::ReadBudget;

pub(super) struct Configuration {
    pub(super) id: &'static str,
    pub(super) format: Format,
    pub(super) filename: &'static str,
    pub(super) label: &'static str,
    pub(super) root: ConfigRoot,
    pub(super) extension: Option<&'static str>,
}

#[derive(Clone, Copy)]
pub(super) enum ConfigRoot {
    Home,
    UnderHome(&'static str),
    Override(RootOverride, &'static str),
}

impl ConfigRoot {
    pub(super) fn override_root(self) -> Option<RootOverride> {
        match self {
            Self::Home | Self::UnderHome(_) => None,
            Self::Override(root, _) => Some(root),
        }
    }
}

impl Configuration {
    fn read(
        &self,
        roots: &UserRoots,
        budget: &mut ReadBudget,
    ) -> (&'static str, Result<Vec<u8>, InputIssue>) {
        let filename = OsStr::new(self.filename);
        match self.root {
            ConfigRoot::Home => (
                self.label,
                borrow(&roots.home).and_then(|home| home.read(filename, budget)),
            ),
            ConfigRoot::UnderHome(path) => (
                self.label,
                borrow(&roots.home)
                    .and_then(|home| open_relative(home, path))
                    .and_then(|directory| directory.read(filename, budget)),
            ),
            ConfigRoot::Override(root, override_label) => {
                let (customized, directory) = roots.override_directory(root);
                let label = if customized {
                    override_label
                } else {
                    self.label
                };
                (
                    label,
                    directory.and_then(|directory| directory.read(filename, budget)),
                )
            }
        }
    }
}

pub(super) fn collect(
    configurations: &[Configuration],
    roots: &UserRoots,
    budget: &mut ReadBudget,
) -> Vec<LocalSource> {
    configurations
        .iter()
        .map(|configuration| {
            let (location, bytes) = configuration.read(roots, budget);
            let result = bytes.map_err(config_issue).and_then(|bytes| {
                scan(Source::new(configuration.format, location, &bytes))
                    .map_err(LocalError::Invalid)
            });
            LocalSource {
                format: configuration.format,
                location,
                result,
            }
        })
        .collect()
}

fn config_issue(issue: InputIssue) -> LocalError {
    match issue {
        InputIssue::Missing => LocalError::Missing,
        InputIssue::NotChecked | InputIssue::Unavailable => LocalError::LocationUnavailable,
        InputIssue::Link | InputIssue::UnsafeEntry => LocalError::UnsafePath,
        InputIssue::FileLimit | InputIssue::ByteLimit => LocalError::TooLarge,
        InputIssue::Unreadable
        | InputIssue::EntryLimit
        | InputIssue::DepthLimit
        | InputIssue::PathLimit
        | InputIssue::UnstableRead
        | InputIssue::AmbiguousIdentity => LocalError::Read,
    }
}
