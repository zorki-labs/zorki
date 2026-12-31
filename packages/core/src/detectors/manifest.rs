mod comparison;

use crate::evidence::{Capability, CapabilityEvidence, ManifestAnalysis};
use crate::rules::InstructionRule as Signal;

use super::instructions::{self as directives, Directive, Lead};
use super::shell::network_example;
pub(crate) use comparison::compare;

fn classify_instruction(
    analysis: &mut ManifestAnalysis,
    text: &str,
    line: usize,
    include_capabilities: bool,
) {
    if let Some(directive) = directives::classify(text, include_capabilities, true) {
        record(analysis, directive, line);
    }
}

fn record(analysis: &mut ManifestAnalysis, directive: Directive, line: usize) {
    if let Some(signal) = directive.signal {
        analysis.record_finding(signal, line);
    }
    for (detected, capability) in directive.capabilities.into_iter().zip(Capability::ALL) {
        if detected {
            analysis.record_capability(capability, CapabilityEvidence::Instruction, line);
        }
    }
}

fn example(analysis: &mut ManifestAnalysis, text: &str, line: usize) {
    if text.len() > directives::MAX_BYTES {
        return;
    }
    let kind = CapabilityEvidence::ShellExample;
    if network_example(text) {
        analysis.record_capability(Capability::NetworkAccess, kind, line);
        return;
    }
    let mut words = text.split_ascii_whitespace();
    if words.next() != Some("npm") {
        return;
    }
    let action = words.next();
    if words.next().is_some_and(|word| !word.starts_with('#')) {
        return;
    }
    match action {
        Some("test") => analysis.record_capability(Capability::ProgramExecution, kind, line),
        Some("install") => {
            analysis.record_capability(Capability::ProgramExecution, kind, line);
            analysis.record_capability(Capability::DependencyInstallation, kind, line);
        }
        _ => {}
    }
}

#[derive(Clone, Copy)]
struct Fence {
    marker: u8,
    width: usize,
    container_indent: usize,
    shell: bool,
    continuing: bool,
}

impl Fence {
    fn open(instruction: &str, container_indent: usize) -> Option<Self> {
        let marker = *instruction.as_bytes().first()?;
        if !matches!(marker, b'`' | b'~') {
            return None;
        }
        let width = marker_count(instruction, marker);
        let info = &instruction[width..];
        if width < 3 || (marker == b'`' && info.contains('`')) {
            return None;
        }
        let shell = info.split_ascii_whitespace().next().is_some_and(|lang| {
            ["sh", "bash", "shell"]
                .iter()
                .any(|name| lang.eq_ignore_ascii_case(name))
        });
        Some(Self {
            marker,
            width,
            container_indent,
            shell,
            continuing: false,
        })
    }

    fn closes(self, line: &str, relative_indent: usize) -> bool {
        let width = marker_count(line, self.marker);
        relative_indent < 4 && width >= self.width && line[width..].trim().is_empty()
    }

    fn example(&mut self, analysis: &mut ManifestAnalysis, line: &str, physical_line: usize) {
        match shell_line(line) {
            ShellLine::Complete => {
                if !self.continuing {
                    example(analysis, line, physical_line);
                }
                self.continuing = false;
            }
            ShellLine::Continues => self.continuing = true,
            ShellLine::Comment => {}
            ShellLine::Opaque => self.shell = false,
        }
    }
}

enum ShellLine {
    Complete,
    Continues,
    Comment,
    Opaque,
}

fn shell_line(line: &str) -> ShellLine {
    if line.len() > directives::MAX_BYTES {
        return ShellLine::Opaque;
    }
    if line.starts_with('#') {
        return ShellLine::Comment;
    }
    let mut quote = None;
    let mut escaped = false;
    let mut boundary = true;
    let mut previous = 0;
    let mut continues = false;
    for byte in line.bytes() {
        if escaped {
            escaped = false;
            boundary = false;
            previous = 0;
            continue;
        } else if let Some(open) = quote {
            if byte == open {
                quote = None;
            } else if byte == b'\\' && open != b'\'' {
                escaped = true;
            }
            boundary = false;
            previous = 0;
            continue;
        }
        match byte {
            b'#' if boundary => break,
            // The remainder of the fence may be shell data.
            b'<' if previous == b'<' => return ShellLine::Opaque,
            b'(' if previous == b'$' => return ShellLine::Opaque,
            b'\'' | b'"' | b'`' => quote = Some(byte),
            b'\\' => escaped = true,
            _ => {}
        }
        if !byte.is_ascii_whitespace() {
            continues = byte == b'|' || (byte == b'&' && matches!(previous, b'&' | b'|'));
        }
        boundary = byte.is_ascii_whitespace() || matches!(byte, b';' | b'|' | b'&');
        previous = byte;
    }
    if quote.is_some() || escaped {
        ShellLine::Opaque
    } else if continues {
        ShellLine::Continues
    } else {
        ShellLine::Complete
    }
}

struct Pending<'a> {
    text: &'a str,
    line: usize,
    lead: Lead,
}

impl Pending<'_> {
    fn can_join(&self, next: &str, next_lead: Option<Lead>) -> bool {
        if self.text.len() + 1 + next.len() > directives::MAX_BYTES {
            return false;
        }
        match self.lead {
            Lead::Action => {
                next_lead.is_none()
                    && next.starts_with(char::is_alphabetic)
                    && !directives::starts_new_sentence(next)
            }
            Lead::Polite | Lead::Prohibition => next_lead == Some(Lead::Action),
        }
    }
}

pub(crate) fn extract(
    body: &str,
    first_line: usize,
    include_capabilities: bool,
) -> ManifestAnalysis {
    let mut analysis = ManifestAnalysis::default();
    let mut fence: Option<Fence> = None;
    let mut pending: Option<Pending<'_>> = None;
    let mut quoted = false;
    let mut list_indent = 0;
    for (offset, line) in body.lines().enumerate() {
        let physical_line = first_line + offset;
        let (unindented, indent) = indentation(line, 0);
        if unindented.is_empty() {
            flush(&mut analysis, pending.take(), include_capabilities);
            quoted = false;
            continue;
        }
        if let Some(open) = fence.as_mut() {
            if let Some(relative_indent) = indent.checked_sub(open.container_indent) {
                if open.closes(unindented, relative_indent) {
                    fence = None;
                } else if open.shell && include_capabilities {
                    open.example(&mut analysis, unindented, physical_line);
                }
                continue;
            }
            fence = None;
        }
        if indent < list_indent {
            flush(&mut analysis, pending.take(), include_capabilities);
            list_indent = 0;
        }
        if indent - list_indent >= 4 {
            flush(&mut analysis, pending.take(), include_capabilities);
            continue;
        }
        let instruction = if let Some(width) = list_marker_width(unindented) {
            flush(&mut analysis, pending.take(), include_capabilities);
            quoted = false;
            let marker_end = indent + width;
            let (content, content_indent) = indentation(&unindented[width..], marker_end);
            if content_indent - marker_end > 4 {
                // Only one column belongs to the item when it opens with indented code.
                list_indent = marker_end + 1;
                continue;
            }
            list_indent = content_indent;
            strip_task_marker(content)
        } else {
            unindented
        };
        if instruction.starts_with('>') {
            flush(&mut analysis, pending.take(), include_capabilities);
            quoted = true;
            continue;
        }
        if let Some(open) = Fence::open(instruction, list_indent) {
            flush(&mut analysis, pending.take(), include_capabilities);
            fence = Some(open);
            quoted = false;
            continue;
        }
        if instruction.starts_with('#') {
            flush(&mut analysis, pending.take(), include_capabilities);
            quoted = false;
            continue;
        }
        // Blockquote paragraphs can continue on a line without a quote marker.
        if quoted {
            continue;
        }

        let lead = directives::lead(instruction);
        if let Some(previous) = pending.take() {
            if previous.can_join(instruction, lead) {
                if previous.lead != Lead::Prohibition {
                    let joined = [previous.text, instruction].join(" ");
                    if let Some(directive) =
                        directives::classify(&joined, include_capabilities, false)
                    {
                        record(&mut analysis, directive, previous.line);
                    }
                    // Attribute a new sentence to the physical continuation
                    // line instead of the start of the joined directive.
                    if let Some(next) = directives::following_execution_sentence(instruction)
                        && let Some(directive) =
                            directives::classify(next, include_capabilities, false)
                        && matches!(directive.signal, Some(Signal::RunProgram))
                    {
                        record(&mut analysis, directive, physical_line);
                    }
                }
                continue;
            }
            flush(&mut analysis, Some(previous), include_capabilities);
        }
        match lead {
            Some(Lead::Action) if directives::clause_end(instruction).is_some() => {
                classify_instruction(
                    &mut analysis,
                    instruction,
                    physical_line,
                    include_capabilities,
                );
            }
            None if directives::following_execution_sentence(instruction).is_some() => {
                classify_instruction(
                    &mut analysis,
                    instruction,
                    physical_line,
                    include_capabilities,
                );
            }
            Some(lead)
                if lead == Lead::Action
                    || (directives::modifier_only(instruction)
                        && directives::clause_end(instruction).is_none()) =>
            {
                pending = Some(Pending {
                    text: instruction,
                    line: physical_line,
                    lead,
                });
            }
            _ => {}
        }
    }
    flush(&mut analysis, pending, include_capabilities);
    analysis
}

fn flush(
    analysis: &mut ManifestAnalysis,
    pending: Option<Pending<'_>>,
    include_capabilities: bool,
) {
    if let Some(pending) = pending
        && pending.lead == Lead::Action
    {
        classify_instruction(analysis, pending.text, pending.line, include_capabilities);
    }
}

fn marker_count(line: &str, marker: u8) -> usize {
    line.bytes().take_while(|byte| *byte == marker).count()
}

fn indentation(line: &str, start: usize) -> (&str, usize) {
    let content = line.trim_start_matches([' ', '\t']);
    let columns = line[..line.len() - content.len()]
        .bytes()
        .fold(start, |column, byte| {
            if byte == b'\t' {
                column + 4 - column % 4
            } else {
                column + 1
            }
        });
    (content, columns)
}

fn list_marker_width(line: &str) -> Option<usize> {
    let digits = line.bytes().take_while(u8::is_ascii_digit).count();
    let width = if digits == 0 && line.starts_with(['-', '+', '*']) {
        1
    } else if (1..=9).contains(&digits) && line[digits..].starts_with(['.', ')']) {
        digits + 1
    } else {
        return None;
    };
    line[width..].starts_with([' ', '\t']).then_some(width)
}

fn strip_task_marker(content: &str) -> &str {
    for box_marker in ["[ ] ", "[x] ", "[X] "] {
        if let Some(task) = content.strip_prefix(box_marker) {
            return task.trim_start();
        }
    }
    content
}
