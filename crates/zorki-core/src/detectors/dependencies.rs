pub(super) fn installs(command: &[&str]) -> bool {
    matches!(
        command,
        ["pip" | "pip3" | "npm", "install", ..]
            | ["npm", "ci", ..]
            | ["python" | "python3", "-m", "pip", "install", ..]
    )
}
