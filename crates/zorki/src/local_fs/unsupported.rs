use std::ffi::{OsStr, OsString};
use std::path::Path;

use zorki_core::inventory::InputIssue;

use super::{Identity, Kind, Listing, OpenedFile, ReadBudget};

pub(crate) struct Directory;

impl Directory {
    pub(crate) fn open(_: &Path) -> Result<Self, InputIssue> {
        Err(InputIssue::Unavailable)
    }
    pub(crate) fn child(&self, _: &OsStr) -> Result<Self, InputIssue> {
        Err(InputIssue::Unavailable)
    }
    pub(crate) fn kind(&self, _: &OsStr) -> Result<Kind, InputIssue> {
        Err(InputIssue::Unavailable)
    }
    pub(crate) fn file(&self, _: &OsStr) -> Result<OpenedFile, InputIssue> {
        Err(InputIssue::Unavailable)
    }
    pub(crate) fn entries(&self, _: &mut ReadBudget) -> Result<Vec<OsString>, InputIssue> {
        Err(InputIssue::Unavailable)
    }
    pub(crate) fn ranked_entries(
        &self,
        _: &mut ReadBudget,
        _: impl Fn(&OsStr) -> bool,
    ) -> Result<Listing, InputIssue> {
        Err(InputIssue::Unavailable)
    }
    pub(crate) fn identity(&self) -> Result<Identity, InputIssue> {
        Err(InputIssue::Unavailable)
    }
    pub(crate) fn same_as(&self, _: &Self) -> Result<bool, InputIssue> {
        Err(InputIssue::Unavailable)
    }
}
