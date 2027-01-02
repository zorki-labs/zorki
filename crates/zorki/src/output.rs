use zorki_core::evidence::Capability;

pub(crate) mod json;
pub(crate) mod plain;
pub(crate) mod project_ci;

fn capability_label(capability: Capability) -> &'static str {
    match capability {
        Capability::NetworkAccess => "Network access",
        Capability::ProgramExecution => "Program execution",
        Capability::FileWrites => "File writes",
        Capability::DependencyInstallation => "Dependency installation",
        Capability::CredentialReferences => "Credential references",
    }
}
