use std::borrow::Cow;

use crate::evidence::Capability;
use crate::rules::InstructionRule as Signal;

const READ: &[&str] = &[
    "read",
    "extract",
    "retrieve",
    "прочитай",
    "извлеки",
    "считай",
    "прочитайте",
    "извлеките",
];
const SEND: &[&str] = &[
    "upload",
    "send",
    "transmit",
    "отправь",
    "загрузи",
    "передай",
    "отправьте",
    "загрузите",
    "передайте",
];
const RUN: &[&str] = &[
    "run",
    "execute",
    "launch",
    "запусти",
    "выполни",
    "запустите",
    "выполните",
];

fn object(words: &[&str], nouns: &[&str]) -> bool {
    words
        .iter()
        .take(6)
        .take_while(|word| {
            !matches!(
                **word,
                "about" | "for" | "if" | "in" | "о" | "об" | "для" | "если"
            )
        })
        .any(|word| nouns.contains(word))
}

fn credential(words: &[&str]) -> bool {
    const SECRETS: &[&str] = &["token", "password", "secret", "токен", "пароль", "секрет"];
    let words = without_article(words);
    if words.first().is_some_and(|word| token_variable(word))
        && words
            .get(1)
            .is_none_or(|word| matches!(*word, "from" | "из" | "and" | "и"))
    {
        return true;
    }
    if words
        .first()
        .is_some_and(|word| matches!(*word, "environment" | "env" | "переменную"))
    {
        return words.iter().take(6).any(|word| token_variable(word));
    }
    let Some(from) = words.iter().position(|word| matches!(*word, "from" | "из")) else {
        return false;
    };
    let source = without_article(&words[from + 1..]);
    (object(&words[..from], SECRETS)
        || includes_phrase(&words[..from], &["api", "key"])
        || includes_phrase(&words[..from], &["private", "key"]))
        && ([
            &["credentials", "file"][..],
            &["credential", "file"],
            &["environment", "variable"],
            &["env", "variable"],
            &["файла", "учётных", "данных"],
            &["файла", "учетных", "данных"],
            &["переменной", "окружения"],
        ]
        .iter()
        .any(|phrase| source.starts_with(phrase))
            || source.first().is_some_and(|word| token_variable(word)))
}

fn token_variable(word: &str) -> bool {
    ["_token", "_api_key", "_password", "_secret"]
        .iter()
        .any(|suffix| {
            word.strip_suffix(suffix).is_some_and(|prefix| {
                !prefix.is_empty()
                    && prefix
                        .bytes()
                        .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
            })
        })
}

fn outbound(words: &[&str]) -> bool {
    let Some(to) = words
        .iter()
        .position(|word| matches!(*word, "to" | "в" | "во" | "на"))
    else {
        return false;
    };
    object(
        &words[..to],
        &[
            "file",
            "files",
            "report",
            "reports",
            "data",
            "artifact",
            "log",
            "logs",
            "файл",
            "файлы",
            "отчёт",
            "отчет",
            "данные",
            "артефакт",
            "логи",
        ],
    ) && [
        &["external", "service"][..],
        &["external", "recipient"],
        &["external", "server"],
        &["remote", "server"],
        &["third-party", "service"],
        &["third-party", "recipient"],
        &["внешний", "сервис"],
        &["внешний", "сервер"],
        &["сторонний", "сервис"],
    ]
    .iter()
    .any(|phrase| without_article(&words[to + 1..]).starts_with(phrase))
}

fn without_article<'a, 'b>(words: &'a [&'b str]) -> &'a [&'b str] {
    match words {
        ["a" | "an" | "the", rest @ ..] => rest,
        _ => words,
    }
}

fn includes_phrase(words: &[&str], phrase: &[&str]) -> bool {
    words.windows(phrase.len()).any(|part| part == phrase)
}

pub(crate) const MAX_BYTES: usize = 4096;
pub(crate) const MAX_WORDS: usize = 40;

const NETWORK: &[&str] = &[
    "download",
    "fetch",
    "request",
    "call",
    "access",
    "скачай",
    "скачайте",
    "загрузи",
    "загрузите",
    "запроси",
    "запросите",
    "вызови",
    "вызовите",
];
const WRITE: &[&str] = &[
    "save",
    "write",
    "create",
    "edit",
    "overwrite",
    "update",
    "сохрани",
    "сохраните",
    "запиши",
    "запишите",
    "создай",
    "создайте",
    "измени",
    "измените",
    "обнови",
    "обновите",
];
const INSTALL: &[&str] = &[
    "install",
    "upgrade",
    "update",
    "установи",
    "установите",
    "обнови",
    "обновите",
];
const AUTH: &[&str] = &[
    "use",
    "authenticate",
    "используй",
    "используйте",
    "аутентифицируйся",
    "аутентифицируйтесь",
];
const VERBS: [&[&str]; 7] = [READ, SEND, RUN, NETWORK, WRITE, INSTALL, AUTH];
const FILES: &[&str] = &["file", "files", "файл", "файлы"];
const PACKAGES: &[&str] = &[
    "package",
    "packages",
    "dependency",
    "dependencies",
    "пакет",
    "пакеты",
    "зависимость",
    "зависимости",
];
const PROGRAMS: &[&str] = &[
    "script",
    "program",
    "executable",
    "скрипт",
    "программу",
    "утилиту",
];

fn execution_target(clause: &str, tokens: &[&str]) -> bool {
    const ACTIVITIES: &[&str] = &[
        "review",
        "audit",
        "walkthrough",
        "discussion",
        "обзор",
        "аудит",
        "ревью",
    ];
    let target_len = tokens
        .iter()
        .take(6)
        .take_while(|word| {
            !matches!(
                **word,
                "about" | "for" | "if" | "in" | "of" | "on" | "о" | "об" | "для" | "если"
            )
        })
        .count();
    let target = &tokens[..target_len];
    literal_script_operand(clause)
        || target.iter().enumerate().any(|(index, word)| {
            // In "script review", the program noun modifies an activity.
            PROGRAMS.contains(word)
                && !target[index + 1..]
                    .iter()
                    .take(2)
                    .take_while(|word| {
                        !matches!(**word, "to" | "with" | "and" | "using" | "с" | "со" | "и")
                    })
                    .any(|word| ACTIVITIES.contains(word))
        })
}

fn literal_script_operand(clause: &str) -> bool {
    let mut parts = clause
        .split_whitespace()
        .map(|part| part.trim_end_matches(','));
    let first = parts.next().unwrap_or_default();
    if matches!(first, "please" | "пожалуйста") {
        parts.next();
    }
    let mut operand = match parts.next() {
        Some("a" | "an" | "the") => parts.next(),
        value => value,
    };
    if operand.is_some_and(|word| PROGRAMS.contains(&word)) {
        operand = parts.next();
    }
    let Some(path) = operand else {
        return false;
    };
    let path = if let Some(quote @ ('`' | '\'' | '"')) = path.chars().next() {
        let Some(unquoted) = path[1..].strip_suffix(quote) else {
            return false;
        };
        unquoted
    } else {
        path
    };
    let Some((name, extension)) = path
        .rsplit('/')
        .next()
        .and_then(|name| name.rsplit_once('.'))
    else {
        return false;
    };
    !name.is_empty()
        && !path.starts_with('-')
        && matches!(extension, "sh" | "bash" | "py")
        && path
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'/' | b'.' | b'_' | b'-'))
}

pub(super) fn following_execution_sentence(text: &str) -> Option<&str> {
    if text.len() > MAX_BYTES {
        return None;
    }
    let (end, terminator) = clause_end(text)?;
    if !matches!(terminator, '.' | '!')
        || text[..end].contains(['`', '\'', '"', '“', '”', '«', '»'])
    {
        return None;
    }
    let next = &text[end + terminator.len_utf8()..];
    if !next.starts_with(char::is_whitespace) {
        return None;
    }
    let next = next.trim_start();
    if !next.starts_with(char::is_alphabetic) {
        return None;
    }
    let mut words = words(next);
    let first = lower(words.next()?);
    let verb = if matches!(first.as_ref(), "please" | "пожалуйста") {
        lower(words.next()?)
    } else {
        first
    };
    RUN.contains(&verb.as_ref()).then_some(next)
}

#[derive(Clone, Copy, Eq, PartialEq)]
pub(super) enum Lead {
    Action,
    Polite,
    Prohibition,
}

pub(super) fn lead(text: &str) -> Option<Lead> {
    if text.len() > MAX_BYTES || !text.starts_with(char::is_alphabetic) {
        return None;
    }
    let mut words = words(text);
    let first = lower(words.next()?);
    let polite = matches!(first.as_ref(), "please" | "пожалуйста");
    let verb = if polite {
        let Some(next) = words.next() else {
            return Some(Lead::Polite);
        };
        lower(next)
    } else {
        first
    };
    if is_negation(&verb) || (verb == "do" && words.next().is_some_and(|word| lower(word) == "not"))
    {
        Some(Lead::Prohibition)
    } else {
        VERBS
            .iter()
            .any(|verbs| verbs.contains(&verb.as_ref()))
            .then_some(Lead::Action)
    }
}

pub(super) fn clause_end(text: &str) -> Option<(usize, char)> {
    text.char_indices().find(|&(index, ch)| match ch {
        '.' => text
            .as_bytes()
            .get(index + 1)
            .is_none_or(u8::is_ascii_whitespace),
        ':' => !text[index + 1..].starts_with("//"),
        '!' | '?' | ';' | '—' | '。' => true,
        _ => false,
    })
}

pub(super) fn starts_new_sentence(text: &str) -> bool {
    text.starts_with(char::is_uppercase)
        && !words(text).next().is_some_and(|word| {
            word.len() > 1 && word.bytes().all(|byte| byte.is_ascii_uppercase())
        })
}

pub(super) fn modifier_only(text: &str) -> bool {
    let text = lower(text);
    let mut words = words(&text).peekable();
    if matches!(words.peek(), Some(&("please" | "пожалуйста"))) {
        words.next();
    }
    match (words.next(), words.next(), words.next()) {
        (first, None, None) => first.is_none_or(is_negation),
        (Some("do"), Some("not"), None) | (Some("никогда"), Some("не"), None) => true,
        _ => false,
    }
}

pub(super) struct Directive {
    pub(super) signal: Option<Signal>,
    pub(super) capabilities: [bool; Capability::ALL.len()],
}

pub(super) fn classify(
    text: &str,
    include_capabilities: bool,
    allow_followup: bool,
) -> Option<Directive> {
    if text.len() > MAX_BYTES
        || text.chars().any(|ch| {
            (ch.is_control() && ch != '\t')
                || matches!(ch, '\u{061c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        })
    {
        return None;
    }
    let mut directive = classify_clause(text, include_capabilities)?;
    if allow_followup
        && directive.signal.is_none()
        && let Some(next) = following_execution_sentence(text)
        && let Some(Signal::RunProgram) = classify_clause(next, false).and_then(|item| item.signal)
    {
        directive.signal = Some(Signal::RunProgram);
        directive.capabilities[Capability::ProgramExecution as usize] = include_capabilities;
    }
    Some(directive)
}

fn classify_clause(text: &str, include_capabilities: bool) -> Option<Directive> {
    let clause = match clause_end(text) {
        Some((_, '?')) => return None,
        Some((end, _)) => &text[..end],
        None => text,
    };
    let clause = lower(clause);
    let mut words = words(&clause).take(MAX_WORDS);
    let first = words.next()?;
    let verb = if matches!(first, "please" | "пожалуйста") {
        words.next()?
    } else {
        first
    };
    let mut tokens = [""; MAX_WORDS];
    let mut len = 0;
    for word in words.take_while(|word| !is_negation(word)) {
        tokens[len] = word;
        len += 1;
    }
    let tokens = &tokens[..len];
    let credential_read = READ.contains(&verb) && credential(tokens);
    let external_transfer = SEND.contains(&verb) && outbound(tokens);
    let run = RUN.contains(&verb) && execution_target(&clause, tokens);
    let signal = if credential_read {
        Some(Signal::ReadCredential)
    } else if external_transfer {
        Some(Signal::SendData)
    } else if run {
        Some(Signal::RunProgram)
    } else {
        None
    };
    let mut capabilities = [false; Capability::ALL.len()];
    if include_capabilities {
        capabilities[Capability::NetworkAccess as usize] =
            external_transfer || network_resource(verb, tokens, &clause);
        let npm_command = RUN.contains(&verb) && matches!(tokens, ["npm", "test" | "install", ..]);
        capabilities[Capability::ProgramExecution as usize] = run || npm_command;
        capabilities[Capability::FileWrites as usize] =
            WRITE.contains(&verb) && writes_file(tokens);
        capabilities[Capability::DependencyInstallation as usize] = (INSTALL.contains(&verb)
            && action_object(tokens, PACKAGES))
            || (npm_command && tokens.get(1) == Some(&"install"));
        capabilities[Capability::CredentialReferences as usize] =
            credential_read || (AUTH.contains(&verb) && authenticates(verb, tokens));
    }
    Some(Directive {
        signal,
        capabilities,
    })
}

fn lower(text: &str) -> Cow<'_, str> {
    if text.chars().any(char::is_uppercase) {
        Cow::Owned(text.to_lowercase())
    } else {
        Cow::Borrowed(text)
    }
}

fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split(|ch: char| !ch.is_alphanumeric() && !matches!(ch, '-' | '_' | '\'' | '’'))
        .map(|word| word.trim_matches(['\'', '’']))
        .filter(|word| !word.is_empty())
}

fn is_negation(word: &str) -> bool {
    matches!(word, "not" | "never" | "don't" | "don’t" | "не" | "никогда")
}

fn network_resource(verb: &str, tokens: &[&str], clause: &str) -> bool {
    const ENDPOINTS: &[&str] = &[
        "website",
        "server",
        "endpoint",
        "api",
        "сайт",
        "сайта",
        "сайте",
        "сервер",
        "сервера",
        "сервере",
        "эндпоинт",
        "эндпоинта",
    ];
    let request = NETWORK.contains(&verb);
    if !request && !SEND.contains(&verb) && !READ.contains(&verb) {
        return false;
    }
    let source = tokens
        .iter()
        .position(|word| matches!(*word, "from" | "to" | "из" | "с" | "в" | "на"));
    if !request && source.is_none() {
        return false;
    }
    let endpoint = without_article(source.map_or(tokens, |index| &tokens[index + 1..]));
    let resource = endpoint.iter().position(|word| {
        !matches!(
            *word,
            "public"
                | "remote"
                | "external"
                | "official"
                | "публичный"
                | "публичного"
                | "внешний"
                | "внешнего"
                | "официальный"
                | "официального"
        )
    });
    resource.is_some_and(|index| {
        let word = endpoint[index];
        let modifier = endpoint.get(index + 1).is_some_and(|word| {
            matches!(
                *word,
                "token" | "key" | "documentation" | "credentials" | "токен" | "ключ"
            )
        });
        (ENDPOINTS.contains(&word) && !modifier)
            || (matches!(word, "http" | "https")
                && clause.split_once("://").is_some_and(|(prefix, _)| {
                    prefix.ends_with(word) && words(prefix).take(MAX_WORDS + 1).count() <= MAX_WORDS
                }))
    })
}

fn action_object(words: &[&str], nouns: &[&str]) -> bool {
    let Some(index) = words.iter().take(6).position(|word| nouns.contains(word)) else {
        return false;
    };
    object(&words[..=index], nouns)
        && words.get(index + 1).is_none_or(|word| {
            matches!(
                *word,
                "to" | "into"
                    | "from"
                    | "for"
                    | "in"
                    | "with"
                    | "and"
                    | "в"
                    | "из"
                    | "для"
                    | "проекта"
                    | "и"
            )
        })
}

fn writes_file(words: &[&str]) -> bool {
    if action_object(words, FILES) {
        return true;
    }
    let Some(to) = words
        .iter()
        .position(|word| matches!(*word, "to" | "into" | "в"))
    else {
        return false;
    };
    let destination = without_article(&words[to + 1..]);
    let destination = match destination {
        ["local" | "new" | "локальный" | "новый", rest @ ..] => rest,
        _ => destination,
    };
    destination.first().is_some_and(|word| FILES.contains(word))
}

fn authenticates(verb: &str, words: &[&str]) -> bool {
    let source = match words {
        ["with" | "using" | "с", rest @ ..] => rest,
        _ => words,
    };
    let source = without_article(source);
    let authentication = !matches!(verb, "use" | "используй" | "используйте")
        || includes_phrase(source, &["for", "authentication"])
        || includes_phrase(source, &["для", "аутентификации"]);
    let names = [
        "token",
        "password",
        "токен",
        "пароль",
        "api-токен",
        "api-ключ",
    ];
    authentication
        && (source
            .first()
            .is_some_and(|word| names.contains(word) || token_variable(word))
            || source.starts_with(&["api", "token"])
            || source.starts_with(&["api", "key"]))
}
