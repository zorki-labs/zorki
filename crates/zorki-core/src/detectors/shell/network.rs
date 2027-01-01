#[derive(Clone, Copy, Default)]
enum Operand {
    #[default]
    Positional,
    OptionValue,
    Url,
    Unsupported,
}

#[derive(Default)]
pub(super) struct NetworkArgs {
    next: Operand,
    end_of_options: bool,
    informational: bool,
    url: bool,
}

fn url_operand(command: &str, value: &str) -> bool {
    if value
        .bytes()
        .any(|byte| byte.is_ascii_whitespace() || byte.is_ascii_control())
    {
        return false;
    }
    if let Some(address) = value
        .strip_prefix("https://")
        .or_else(|| value.strip_prefix("http://"))
    {
        return address.starts_with(|ch: char| !matches!(ch, '/' | '?' | '#'));
    }
    command == "curl" && schemeless_address(value)
}

fn schemeless_address(value: &str) -> bool {
    let (authority, path) = value
        .split_once('/')
        .map_or((value, None), |(host, path)| (host, Some(path)));
    let host = if let Some((host, port)) = authority.split_once(':') {
        if port.parse::<u16>().is_err() || !port.bytes().all(|byte| byte.is_ascii_digit()) {
            return false;
        }
        host
    } else if path.is_some() {
        authority
    } else {
        // A bare dotted word can equally be a local filename.
        return false;
    };
    if host.parse::<std::net::Ipv4Addr>().is_ok() {
        return true;
    }
    let Some((labels, suffix)) = host.rsplit_once('.') else {
        return false;
    };
    host.len() <= 253
        && (2..=63).contains(&suffix.len())
        && suffix.bytes().all(|byte| byte.is_ascii_alphabetic())
        && labels.split('.').all(|label| {
            (1..=63).contains(&label.len())
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
        })
}

fn curl_option(option: &str) -> Operand {
    match option {
        "--cacert" | "--capath" | "--cert" | "--cert-type" | "--config" | "--connect-timeout"
        | "--cookie" | "--cookie-jar" | "--dump-header" | "--form" | "--form-string"
        | "--header" | "--json" | "--key" | "--key-type" | "--max-time" | "--output"
        | "--output-dir" | "--parallel-max" | "--pass" | "--proxy" | "--proxy-cacert"
        | "--proxy-capath" | "--proxy-cert" | "--proxy-cert-type" | "--proxy-key"
        | "--proxy-key-type" | "--quote" | "--range" | "--referer" | "--request" | "--retry"
        | "--retry-delay" | "--retry-max-time" | "--upload-file" | "--user" | "--user-agent"
        | "--write-out" | "--data" => Operand::OptionValue,
        name if name.starts_with("--data-") => Operand::OptionValue,
        "--compressed"
        | "--disable"
        | "--fail"
        | "--fail-with-body"
        | "--get"
        | "--globoff"
        | "--head"
        | "--http1.0"
        | "--http1.1"
        | "--http2"
        | "--http2-prior-knowledge"
        | "--http3"
        | "--include"
        | "--insecure"
        | "--ipv4"
        | "--ipv6"
        | "--location"
        | "--location-trusted"
        | "--next"
        | "--no-buffer"
        | "--no-progress-meter"
        | "--parallel"
        | "--parallel-immediate"
        | "--progress-bar"
        | "--remote-header-name"
        | "--remote-name"
        | "--remote-time"
        | "--show-error"
        | "--silent"
        | "--verbose" => Operand::Positional,
        // The next word might be the option's value rather than a URL.
        _ => Operand::Unsupported,
    }
}

impl NetworkArgs {
    pub(super) fn has_request(&self) -> bool {
        self.url && !self.informational && matches!(self.next, Operand::Positional)
    }

    pub(super) fn observe(
        &mut self,
        head: &str,
        literal: Option<&str>,
        spelling: &str,
        expands: bool,
    ) {
        let value = literal.unwrap_or(spelling);
        match std::mem::take(&mut self.next) {
            Operand::OptionValue => return,
            Operand::Url => {
                self.url |= expands || literal.is_some_and(|value| url_operand(head, value));
                return;
            }
            Operand::Unsupported => {
                self.next = Operand::Unsupported;
                return;
            }
            Operand::Positional => {}
        }
        if self.end_of_options || !value.starts_with('-') {
            self.url |= expands || literal.is_some_and(|value| url_operand(head, value));
            return;
        }
        if value == "--" {
            self.end_of_options = true;
        } else if value.starts_with("--") {
            let (option, attached) = value
                .split_once('=')
                .map_or((value, None), |(option, value)| (option, Some(value)));
            if matches!(option, "--help" | "--version" | "--manual") {
                self.informational = true;
            } else if head == "curl" && option == "--url" {
                let Some(attached) = attached else {
                    self.next = Operand::Url;
                    return;
                };
                let attached = attached
                    .strip_prefix('"')
                    .and_then(|value| value.strip_suffix('"'))
                    .or_else(|| {
                        attached
                            .strip_prefix('\'')
                            .and_then(|value| value.strip_suffix('\''))
                    })
                    .unwrap_or(attached);
                self.url |= expands || url_operand(head, attached);
            } else if head == "curl" {
                self.next = match curl_option(option) {
                    Operand::OptionValue if attached.is_some() => Operand::Positional,
                    operand => operand,
                };
            } else if head == "wget"
                && attached.is_none()
                && matches!(
                    option,
                    "--body-data"
                        | "--body-file"
                        | "--directory-prefix"
                        | "--header"
                        | "--input-file"
                        | "--output-document"
                        | "--output-file"
                        | "--post-data"
                        | "--post-file"
                        | "--referer"
                        | "--user-agent"
                )
            {
                self.next = Operand::OptionValue;
            }
        } else {
            let value_options: &[u8] = if head == "curl" {
                b"AbcCdDeEFHKmoPQrTtuUwxXyYz"
            } else {
                b"aeiOolPQRtTUA"
            };
            for (index, flag) in value.as_bytes()[1..].iter().enumerate() {
                if value_options.contains(flag) {
                    if index + 2 == value.len() {
                        self.next = Operand::OptionValue;
                    }
                    break;
                }
                self.informational |=
                    matches!(flag, b'h' | b'V') || (head == "curl" && *flag == b'M');
                if head == "curl" && !b"012346aBfgGhIiJjkLlMnNOpqRsSvVZ#:".contains(flag) {
                    self.next = Operand::Unsupported;
                    break;
                }
            }
        }
    }
}
