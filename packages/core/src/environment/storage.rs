use std::fmt;
use std::io::{self, Write};

use serde::{Deserialize, Serialize};

use super::{
    BaselineSession, FindingTarget, NORMALIZATION, Observation, Presence, Projection, ScopeKey,
    compare::find_skill, package::PackageProjection,
};
use crate::base::{Salt, Scope, SkillId, SourceKind, bounded};
use crate::rules::{RULESET, RuleId, rule};

/// Maximum bytes accepted from or written to one baseline file.
pub const MAX_BASELINE_BYTES: usize = 8 * 1024 * 1024;
const MAX_RECORDS: usize = 65_536;
const MAX_SKILLS: usize = 4096;
const MAX_LABEL_BYTES: usize = 4096;
pub(super) const MAX_SOURCES: usize = 4096;
const ENVIRONMENT_SCHEMA: u16 = 1;
const PACKAGE_SCHEMA: u16 = 2;

/// Scope of a baseline's stored evidence.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BaselineProfile {
    /// Settings, Skill bodies, findings and origin.
    Environment,
    /// The environment plus supported scripts and capability evidence.
    Packages,
}

/// Safe error when working with a projected baseline.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BaselineError {
    /// Unknown or damaged data.
    Invalid,
    /// File or record budget exceeded.
    Limit,
    /// The schema or normalization needs a new baseline.
    Version,
    /// The file does not belong to the requested scope.
    Scope,
    /// Stored data belongs to a different baseline profile.
    Profile,
    /// The body fingerprints were not computed with the baseline's salt.
    FingerprintContext,
    /// The observations are incomplete.
    Partial,
}

impl fmt::Display for BaselineError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str(match self {
            Self::Invalid => "Invalid baseline. Use snapshot --delete with the selected profile before starting over.",
            Self::Limit => "Baseline exceeds the storage limits.",
            Self::Version => {
                "Incompatible baseline version. Use snapshot --delete with the selected profile before starting over."
            }
            Self::Scope => "Baseline belongs to a different scope.",
            Self::Profile => "Baseline belongs to a different profile.",
            Self::FingerprintContext => "Baseline fingerprint context does not match.",
            Self::Partial => "A baseline requires complete coverage.",
        })
    }
}

/// One explicitly saved, versioned baseline, independent of the file store.
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Baseline {
    schema: u16,
    normalization: u16,
    ruleset: String,
    created_unix: u64,
    scope: ScopeKey,
    salt: Salt,
    projection: Projection,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    packages: Option<PackageProjection>,
}

impl fmt::Debug for Baseline {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.debug_struct("Baseline")
            .field("schema", &self.schema)
            .field("normalization", &self.normalization)
            .field("ruleset", &self.ruleset)
            .field("created_unix", &self.created_unix)
            .field("projection", &self.projection)
            .field("packages", &self.packages)
            .finish()
    }
}

impl Baseline {
    /// Accept a complete projection. The application supplies the timestamp and scope.
    ///
    /// # Errors
    /// Returns a safe failure for partial, invalid, or oversized projections.
    pub fn new(
        scope: ScopeKey,
        created_unix: u64,
        observation: Observation,
    ) -> Result<Self, BaselineError> {
        if !observation.gaps.is_empty() {
            return Err(BaselineError::Partial);
        }
        let packages = observation
            .packages
            .map(PackageProjection::capture)
            .transpose()?;
        let baseline = Self {
            schema: if packages.is_some() {
                PACKAGE_SCHEMA
            } else {
                ENVIRONMENT_SCHEMA
            },
            normalization: NORMALIZATION,
            ruleset: RULESET.into(),
            created_unix,
            scope,
            salt: observation.salt,
            projection: observation.projection,
            packages,
        };
        baseline.validate()?;
        Ok(baseline)
    }

    /// Begin collection for a comparison using this baseline's profile and salt.
    pub fn session(&self) -> BaselineSession {
        BaselineSession::new(self.profile(), self.salt)
    }

    pub(super) fn salt(&self) -> Salt {
        self.salt
    }

    /// Schema, normalization and ruleset versions.
    pub fn versions(&self) -> (u16, u16, &str) {
        (self.schema, self.normalization, &self.ruleset)
    }

    /// Creation time in UTC seconds since the Unix epoch.
    pub fn created_unix(&self) -> u64 {
        self.created_unix
    }

    /// Decode application-read bytes for the expected scope and profile.
    ///
    /// The decoder checks size, schema, normalization and stored evidence.
    /// Use [`Self::session`] on the result to collect comparable evidence.
    ///
    /// # Errors
    /// Returns a typed failure without including input data or parser diagnostics.
    pub fn decode(
        bytes: &[u8],
        scope: ScopeKey,
        profile: BaselineProfile,
    ) -> Result<Self, BaselineError> {
        if bytes.len() > MAX_BASELINE_BYTES {
            return Err(BaselineError::Limit);
        }
        let baseline: Self = serde_json::from_slice(bytes).map_err(|error| {
            if error.to_string().starts_with(bounded::LIMIT_ERROR) {
                return BaselineError::Limit;
            }
            #[derive(Deserialize)]
            struct Version {
                schema: u16,
                normalization: u16,
            }
            if serde_json::from_slice::<Version>(bytes).is_ok_and(|v| {
                !matches!(v.schema, ENVIRONMENT_SCHEMA | PACKAGE_SCHEMA)
                    || v.normalization != NORMALIZATION
            }) {
                BaselineError::Version
            } else {
                BaselineError::Invalid
            }
        })?;
        if baseline.scope != scope {
            return Err(BaselineError::Scope);
        }
        baseline.validate()?;
        if baseline.profile() != profile {
            return Err(BaselineError::Profile);
        }
        Ok(baseline)
    }

    /// Encode only the allowlisted baseline fields to bounded JSON.
    ///
    /// # Errors
    /// Returns a safe error if the encoding exceeds the storage limit.
    pub fn encode(&self) -> Result<Vec<u8>, BaselineError> {
        struct Bounded(Vec<u8>);
        impl Write for Bounded {
            fn write(&mut self, data: &[u8]) -> io::Result<usize> {
                if data.len() > MAX_BASELINE_BYTES - self.0.len() {
                    return Err(io::ErrorKind::FileTooLarge.into());
                }
                self.0.extend_from_slice(data);
                Ok(data.len())
            }

            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }

        let mut bytes = Bounded(Vec::new());
        serde_json::to_writer(&mut bytes, self).map_err(|_| BaselineError::Limit)?;
        Ok(bytes.0)
    }

    pub(super) fn projection(&self) -> &Projection {
        &self.projection
    }

    /// The profile encoded by this baseline.
    pub const fn profile(&self) -> BaselineProfile {
        if self.packages.is_some() {
            BaselineProfile::Packages
        } else {
            BaselineProfile::Environment
        }
    }

    pub(super) fn packages(&self) -> Option<&PackageProjection> {
        self.packages.as_ref()
    }

    fn validate(&self) -> Result<(), BaselineError> {
        if !matches!(self.schema, ENVIRONMENT_SCHEMA | PACKAGE_SCHEMA)
            || self.normalization != NORMALIZATION
        {
            return Err(BaselineError::Version);
        }
        if (self.schema == PACKAGE_SCHEMA) != self.packages.is_some() {
            return Err(BaselineError::Invalid);
        }
        let projection = &self.projection;
        let finding_records: usize = projection
            .findings
            .iter()
            .map(|finding| match &finding.target {
                FindingTarget::Skill(_) => 1,
                FindingTarget::SameName { members, .. } => 1 + members.len(),
            })
            .sum();
        let mcp_records: usize = projection
            .mcp
            .values()
            .flat_map(|source| source.servers.values())
            .map(|server| 1 + server.tools.len())
            .sum();
        if projection.skills.len() > MAX_SKILLS
            || projection.locations.len() > MAX_SOURCES
            || projection.skills.len() + finding_records + mcp_records > MAX_RECORDS
        {
            return Err(BaselineError::Limit);
        }
        if self.ruleset.len() > 32
            || !self
                .ruleset
                .strip_prefix("skills-v")
                .is_some_and(|version| {
                    !version.is_empty() && version.bytes().all(|byte| byte.is_ascii_digit())
                })
            || projection.lock == Presence::Unknown
            || !projection
                .locations
                .is_sorted_by(|left, right| left.source < right.source)
            || projection.locations.iter().any(|location| {
                location.source.kind == SourceKind::Package
                    || !matches!(location.presence, Presence::Present | Presence::Absent)
            })
            || !projection
                .skills
                .is_sorted_by(|left, right| left.id < right.id)
            || !projection.findings.is_sorted_by(|left, right| left < right)
        {
            return Err(BaselineError::Invalid);
        }
        for skill in &projection.skills {
            if skill.id.directory().is_none()
                || skill.body.is_none()
                || (skill.origin_absent
                    && (skill.origin.is_some() || projection.lock != Presence::Present))
                || !projection
                    .locations
                    .binary_search_by(|location| location.source.cmp(&skill.id.source))
                    .is_ok_and(|index| projection.locations[index].presence == Presence::Present)
                || skill.declared_name.as_deref().is_some_and(|name| {
                    crate::inventory::metadata::normalized_name(name).as_deref() != Some(name)
                })
                || skill.origin.as_ref().is_some_and(|origin| {
                    skill.id.source.scope != Scope::Project
                        || projection.lock != Presence::Present
                        || !crate::inventory::lock::valid_evidence(origin)
                })
            {
                return Err(BaselineError::Invalid);
            }
        }
        let current_ruleset = self.ruleset == RULESET;
        let skill = |id: &SkillId| find_skill(&projection.skills, id);
        for finding in &projection.findings {
            let valid_rule = valid_finding_id(&finding.rule)
                && (!current_ruleset
                    || rule(&finding.rule)
                        .is_some_and(|rule| rule.sources.contains(&finding.target.source())));
            let valid_target = match &finding.target {
                FindingTarget::Skill(id) => skill(id).is_some(),
                FindingTarget::SameName { name, members } => {
                    let needs_distinct_bodies =
                        current_ruleset && finding.rule == RuleId::SameName.as_str();
                    let first_body = members
                        .first()
                        .and_then(skill)
                        .and_then(|member| member.body);
                    let mut distinct_bodies = false;
                    valid_label(name)
                        && members.len() >= 2
                        && members.is_sorted_by(|left, right| left < right)
                        && members.iter().all(|id| {
                            skill(id).is_some_and(|member| {
                                distinct_bodies |= member.body != first_body;
                                !current_ruleset || member.name() == name.as_str()
                            })
                        })
                        && (!needs_distinct_bodies || distinct_bodies)
                }
            };
            if !valid_rule || !valid_target {
                return Err(BaselineError::Invalid);
            }
        }
        for source in projection.mcp.values() {
            if source.presence == Presence::Unknown
                || source.presence == Presence::NotChecked
                || (!source.has_server_section && !source.servers.is_empty())
                || (source.presence == Presence::Absent && source.has_server_section)
            {
                return Err(BaselineError::Invalid);
            }
            for (name, server) in &source.servers {
                if !valid_label(name) || !server.tools.keys().all(|name| valid_label(name)) {
                    return Err(BaselineError::Limit);
                }
            }
        }
        if let Some(packages) = &self.packages {
            let records = packages.validate(&projection.skills)?;
            if projection.skills.len() + finding_records + mcp_records + records > MAX_RECORDS {
                return Err(BaselineError::Limit);
            }
        }
        Ok(())
    }
}

fn valid_label(label: &str) -> bool {
    label.len() <= MAX_LABEL_BYTES
}

fn valid_finding_id(id: &str) -> bool {
    valid_label(id)
        && id.strip_prefix("SKL-").is_some_and(|digits| {
            digits.len() >= 3 && digits.bytes().all(|byte| byte.is_ascii_digit())
        })
}
