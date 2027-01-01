use std::collections::BTreeMap;
use std::fmt;

use serde::{
    Deserialize, Deserializer,
    de::{DeserializeSeed, Error as _, IgnoredAny, MapAccess, Visitor},
};
use serde_json::value::RawValue;
use unicode_normalization::UnicodeNormalization;

use super::{
    InputIssue, LockEntry, LockEvidence, LockMatch, LockStatus, Origin, Scope, SkillLocation,
};
use crate::base::MAX_INPUT_BYTES;

const MAX_LOCK_ENTRIES: usize = 4096;

struct Document {
    version: u64,
    skills: Option<BTreeMap<String, Entry>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Entry {
    source: Option<String>,
    source_type: Option<String>,
    commit: Option<String>,
}

#[derive(Deserialize)]
#[serde(field_identifier, rename_all = "lowercase")]
enum Field {
    Version,
    Skills,
    #[serde(other)]
    Other,
}

struct DocumentReader<'a>(&'a mut bool);

impl<'de> DeserializeSeed<'de> for DocumentReader<'_> {
    type Value = Document;

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Document, D::Error> {
        deserializer.deserialize_map(self)
    }
}

impl<'de> Visitor<'de> for DocumentReader<'_> {
    type Value = Document;

    fn expecting(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str("a skills lock object")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Document, A::Error> {
        let mut version = None;
        let mut skills = None;
        while let Some(field) = map.next_key()? {
            match field {
                Field::Version if version.is_none() => version = Some(map.next_value()?),
                Field::Skills if skills.is_none() => {
                    skills = Some(map.next_value_seed(EntriesReader(self.0))?);
                }
                Field::Version => return Err(A::Error::duplicate_field("version")),
                Field::Skills => return Err(A::Error::duplicate_field("skills")),
                Field::Other => {
                    map.next_value::<IgnoredAny>()?;
                }
            }
        }
        let version = version.ok_or_else(|| A::Error::missing_field("version"))?;
        Ok(Document { version, skills })
    }
}

struct EntriesReader<'a>(&'a mut bool);

impl<'de> DeserializeSeed<'de> for EntriesReader<'_> {
    type Value = BTreeMap<String, Entry>;

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Self::Value, D::Error> {
        deserializer.deserialize_map(self)
    }
}

impl<'de> Visitor<'de> for EntriesReader<'_> {
    type Value = BTreeMap<String, Entry>;

    fn expecting(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str("a mapping of unique skill keys")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
        let mut entries = BTreeMap::new();
        while entries.len() < MAX_LOCK_ENTRIES {
            let Some(key) = map.next_key::<String>()? else {
                return Ok(entries);
            };
            let raw = map.next_value::<&RawValue>()?;
            if !raw.get().starts_with('{') {
                return Err(A::Error::custom("lock entries must be objects"));
            }
            let entry = serde_json::from_str(raw.get())
                .map_err(|_| A::Error::custom("invalid lock entry"))?;
            if entries.insert(key, entry).is_some() {
                return Err(A::Error::custom("duplicate lock key"));
            }
        }
        if map.next_key::<IgnoredAny>()?.is_some() {
            // Report the limit without scanning or allocating the next value.
            *self.0 = true;
            return Err(A::Error::custom("lock entry limit exceeded"));
        }
        Ok(entries)
    }
}

fn parse(input: Option<Result<&[u8], InputIssue>>) -> LockStatus {
    let bytes = match input {
        None => return LockStatus::NotChecked,
        Some(Err(issue)) => return LockStatus::Unavailable(issue),
        Some(Ok(bytes)) if bytes.len() > MAX_INPUT_BYTES => {
            return LockStatus::Unavailable(InputIssue::FileLimit);
        }
        Some(Ok(bytes)) => bytes,
    };
    if bytes.trim_ascii_start().first() != Some(&b'{') {
        return LockStatus::Invalid;
    }
    let mut limit_reached = false;
    let mut deserializer = serde_json::Deserializer::from_slice(bytes);
    let document = match DocumentReader(&mut limit_reached).deserialize(&mut deserializer) {
        Ok(document) if deserializer.end().is_ok() => document,
        Err(_) if limit_reached => return LockStatus::Unavailable(InputIssue::EntryLimit),
        _ => return LockStatus::Invalid,
    };
    if document.version != 2 {
        return LockStatus::UnsupportedVersion;
    }
    let Some(skills) = document.skills else {
        return LockStatus::Invalid;
    };
    let total = skills.len();
    let entries: Vec<_> = skills
        .into_iter()
        .filter_map(|(name, entry)| {
            let name = lock_key(&name)?;
            let repository = entry.source.filter(|source| {
                entry.source_type.as_deref() == Some("github") && valid_repository(source)
            });
            let commit = entry.commit.and_then(|commit| {
                ((7..=64).contains(&commit.len())
                    && commit.bytes().all(|byte| byte.is_ascii_hexdigit()))
                .then(|| commit[..commit.len().min(12)].to_ascii_lowercase())
            });
            Some(LockEntry {
                evidence: LockEvidence {
                    entry: name,
                    repository,
                    commit,
                },
                state: LockMatch::Unverified,
            })
        })
        .collect();
    LockStatus::Read {
        skipped: total - entries.len(),
        entries,
    }
}

fn lock_key(value: &str) -> Option<String> {
    let key: String = value.nfkc().take(129).collect();
    let safe = !key.is_empty()
        && key.chars().count() <= 128
        && !key.starts_with('.')
        && key
            .chars()
            .all(|ch| ch.is_alphanumeric() || matches!(ch, '-' | '_' | '.'));
    safe.then_some(key)
}

fn valid_repository(source: &str) -> bool {
    source
        .split_once('/')
        .is_some_and(|(owner, repo)| safe_identifier(owner, 64) && safe_identifier(repo, 100))
}

pub(crate) fn valid_evidence(evidence: &LockEvidence) -> bool {
    lock_key(&evidence.entry).as_deref() == Some(&evidence.entry)
        && evidence.repository.as_deref().is_none_or(valid_repository)
        && evidence.commit.as_ref().is_none_or(|commit| {
            (7..=12).contains(&commit.len())
                && commit
                    .bytes()
                    .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
        })
}

fn safe_identifier(value: &str, max: usize) -> bool {
    !value.is_empty()
        && value.len() <= max
        && !value.starts_with('.')
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
}

pub(super) fn match_entries(
    input: Option<Result<&[u8], InputIssue>>,
    locations: &mut [SkillLocation],
) -> LockStatus {
    let mut lock = parse(input);
    let LockStatus::Read { entries, skipped } = &mut lock else {
        return lock;
    };

    let mut candidates: BTreeMap<String, Vec<(usize, usize)>> = BTreeMap::new();
    let mut incomplete = *skipped != 0;
    for (root, location) in locations.iter().enumerate() {
        if location.source.scope != Scope::Project {
            continue;
        }
        incomplete |= !matches!(location.status, Ok(()) | Err(InputIssue::Missing))
            || location
                .notices
                .iter()
                .any(|notice| notice.affects_skill_identity);
        for (index, skill) in location.skills.iter().enumerate() {
            incomplete |= skill.name_unverified();
            for key in candidate_keys(&skill.name, &skill.folder) {
                candidates.entry(key).or_default().push((root, index));
            }
        }
    }

    let matched: Vec<_> = entries
        .iter()
        .map(|entry| {
            candidates
                .get(entry.evidence.entry.as_str())
                .cloned()
                .unwrap_or_default()
        })
        .collect();
    let mut matches_per_skill = BTreeMap::<_, usize>::new();
    for &candidate in matched.iter().flatten() {
        *matches_per_skill.entry(candidate).or_default() += 1;
    }

    for location in locations
        .iter_mut()
        .filter(|location| location.source.scope == Scope::Project)
    {
        for skill in &mut location.skills {
            skill.origin = if skill.name_unverified() || *skipped != 0 {
                Origin::Unverified
            } else {
                Origin::NoLockEntry
            };
        }
    }
    for (entry, candidates) in entries.iter_mut().zip(matched) {
        entry.state = match candidates.as_slice() {
            [] if incomplete => LockMatch::Unverified,
            [] => LockMatch::NoSkill,
            &[candidate] if matches_per_skill.get(&candidate) == Some(&1) => {
                let (root, index) = candidate;
                let skill = &mut locations[root].skills[index];
                if incomplete {
                    skill.origin = Origin::Unverified;
                    LockMatch::Unverified
                } else {
                    skill.origin = Origin::LockFile(entry.evidence.clone());
                    LockMatch::Matched(skill.id.clone())
                }
            }
            multiple => {
                for &(root, index) in multiple {
                    locations[root].skills[index].origin = Origin::Ambiguous;
                }
                LockMatch::Ambiguous
            }
        };
    }
    lock
}

pub(crate) fn candidate_keys(name: &str, folder: &str) -> impl Iterator<Item = String> {
    let name: String = name.nfkc().collect();
    let folder: String = folder.nfkc().collect();
    (folder != name).then_some(folder).into_iter().chain([name])
}
