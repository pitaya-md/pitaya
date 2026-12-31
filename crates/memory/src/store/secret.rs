use std::fmt;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SecretKind {
    Password,
    Token,
    PrivateKey,
}

impl fmt::Display for SecretKind {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Password => "password",
            Self::Token => "token",
            Self::PrivateKey => "private key",
        })
    }
}

/// Finds a secret in `after` that is not in `before`.
pub(super) fn added(before: &str, after: &str) -> Option<SecretKind> {
    find(after)
        .find(|(_, secret)| !before.contains(secret))
        .map(|(kind, _)| kind)
}

fn find(text: &str) -> impl Iterator<Item = (SecretKind, &str)> {
    let private_keys = private_keys(text).map(|key| (SecretKind::PrivateKey, key));
    let tokens = text
        .split(|c: char| !is_token_character(c))
        .filter(|word| is_known_token(word))
        .map(|token| (SecretKind::Token, token));
    private_keys
        .chain(tokens)
        .chain(text.lines().flat_map(|line| {
            assigned_secret(line)
                .into_iter()
                .chain(address_password(line).map(|password| (SecretKind::Password, password)))
        }))
}

fn is_token_character(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.')
}

/// A key counts only with its content, because notes often name the header line.
fn private_keys(text: &str) -> impl Iterator<Item = &str> {
    const HEADER: &str = "PRIVATE KEY";
    const LONGEST_LINE_OF_WORDS: usize = 40;
    text.match_indices("-----BEGIN ").filter_map(|(start, _)| {
        let rest = &text[start..];
        let header = rest.lines().next()?.split("\\n").next()?;
        if !header.contains(HEADER) {
            return None;
        }
        let content = &rest[header.len()..];
        let content = content.split("-----END").next()?;
        content
            .split(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '+' | '/' | '=')))
            .find(|line| line.len() >= LONGEST_LINE_OF_WORDS)
    })
}

/// How the tokens of a service start, and how many characters follow at least.
const TOKEN_PREFIXES: [(&str, usize); 30] = [
    ("AGE-SECRET-KEY-1", 50),
    ("AIza", 35),
    ("SG.", 40),
    ("dop_v1_", 60),
    ("ghp_", 36),
    ("gho_", 36),
    ("ghu_", 36),
    ("ghs_", 36),
    ("ghr_", 36),
    ("github_pat_", 36),
    ("glpat-", 20),
    ("hf_", 30),
    ("lin_api_", 30),
    ("npm_", 36),
    ("ntn_", 40),
    ("pypi-", 50),
    ("rk_live_", 20),
    ("rk_test_", 20),
    ("shpat_", 32),
    ("sk-ant-", 32),
    ("sk-or-", 32),
    ("sk-proj-", 32),
    ("sk-svcacct-", 32),
    ("sk_live_", 20),
    ("sk_test_", 20),
    ("xapp-", 24),
    ("xoxa-", 24),
    ("xoxb-", 24),
    ("xoxp-", 24),
    ("xoxs-", 24),
];

fn is_known_token(word: &str) -> bool {
    let word = word.trim_end_matches(['.', '-', '_']);
    let has_prefix = TOKEN_PREFIXES.iter().any(|(prefix, length)| {
        word.strip_prefix(prefix)
            .is_some_and(|rest| rest.len() >= *length && is_varied(rest))
    });
    has_prefix || is_aws_key(word) || is_openai_key(word) || is_signed_web_token(word)
}

fn is_aws_key(word: &str) -> bool {
    let rest = word
        .strip_prefix("AKIA")
        .or_else(|| word.strip_prefix("ASIA"));
    rest.is_some_and(|rest| {
        rest.len() == 16
            && rest
                .bytes()
                .all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit())
            && is_varied(rest)
            && !rest.ends_with("EXAMPLE")
    })
}

fn is_openai_key(word: &str) -> bool {
    word.strip_prefix("sk-").is_some_and(|rest| {
        rest.len() >= 40 && rest.bytes().all(|byte| byte.is_ascii_alphanumeric()) && is_varied(rest)
    })
}

fn is_signed_web_token(word: &str) -> bool {
    let mut parts = word.split('.');
    let mut is_json = || {
        parts
            .next()
            .is_some_and(|part| part.starts_with("eyJ") && part.len() >= 16)
    };
    is_json() && is_json() && parts.next().is_some_and(|signature| signature.len() >= 32)
}

/// Placeholders such as `ghp_xxxx` and names made of words are not varied.
fn is_varied(text: &str) -> bool {
    let mut seen = [false; 128];
    for byte in text.bytes().filter(u8::is_ascii) {
        seen[usize::from(byte)] = true;
    }
    let has_digit = text.contains(|c: char| c.is_ascii_digit());
    let has_letter = text.contains(|c: char| c.is_ascii_alphabetic());
    has_digit && has_letter && seen.iter().filter(|seen| **seen).count() >= 9
}

const PASSWORD_NAMES: [&str; 6] = [
    "password",
    "passwd",
    "passphrase",
    "pwd",
    "senha",
    "contraseña",
];
const TOKEN_NAMES: [&str; 6] = [
    "token",
    "secret",
    "apikey",
    "secretkey",
    "accesskey",
    "privatekey",
];

/// How much text before a value says what the value is.
const LABEL_LENGTH: usize = 32;

/// Finds the value in `password: value`, `API_KEY="value"` and the like.
fn assigned_secret(line: &str) -> Option<(SecretKind, &str)> {
    line.match_indices([':', '=']).find_map(|(at, separator)| {
        let label: String = line[..at].chars().rev().take(LABEL_LENGTH).collect();
        let label = label.chars().rev().collect::<String>().to_lowercase();
        let name: String = label.chars().filter(|c| c.is_alphanumeric()).collect();
        let last_word = line[..at].rsplit(char::is_whitespace).next();
        let is_address = last_word.is_some_and(|word| word.contains("://"));
        let is_password = PASSWORD_NAMES
            .iter()
            .any(|known| name.ends_with(known) || (!is_address && label.contains(known)));
        let kind = if is_password {
            SecretKind::Password
        } else if TOKEN_NAMES.iter().any(|known| name.ends_with(known)) {
            SecretKind::Token
        } else {
            return None;
        };
        let value = line[at + separator.len()..].trim_start_matches(['=', ' ', '\t', '*']);
        let value = value.strip_prefix("Bearer ").unwrap_or(value);
        let value = match value.chars().next()? {
            quote @ ('"' | '\'' | '`') => value[1..].split(quote).next()?,
            _ => value
                .split_whitespace()
                .next()?
                .trim_end_matches(['.', ',', ';', ')', '*']),
        };
        is_secret_value(value, kind).then_some((kind, value))
    })
}

/// Finds the password in `scheme://user:password@host`.
fn address_password(line: &str) -> Option<&str> {
    line.match_indices("://").find_map(|(at, separator)| {
        let rest = &line[at + separator.len()..];
        let end = rest
            .find(|c: char| c.is_whitespace() || matches!(c, '/' | '"' | '\'' | '`' | '<' | '>'))
            .unwrap_or(rest.len());
        let (credentials, _) = rest[..end].rsplit_once('@')?;
        let (_, password) = credentials.split_once(':')?;
        is_secret_value(password, SecretKind::Password).then_some(password)
    })
}

/// Tells a random value from a word, a type, an identifier, an algorithm, a path or a variable.
fn is_secret_value(value: &str, kind: SecretKind) -> bool {
    const REFERENCES: [&str; 12] = [
        "${", "$(", "{{", "<", ">", "(", "[", "...", "***", "::", "://", "\\",
    ];
    if value.len() < 8
        || !value.bytes().all(|byte| byte.is_ascii_graphic())
        || value.starts_with(['$', '%', '/', '.', '~', '{', '@', '&', '#'])
        || REFERENCES.iter().any(|mark| value.contains(mark))
    {
        return false;
    }
    let is_digit = |c: char| c.is_ascii_digit();
    let is_letter = |c: char| c.is_ascii_alphabetic();
    let characters: Vec<char> = value.chars().collect();
    let has_lower = value.contains(|c: char| c.is_ascii_lowercase());
    let has_upper = value.contains(|c: char| c.is_ascii_uppercase());
    let has_digit = value.contains(is_digit);
    let has_symbol = value.contains(|c: char| {
        c.is_ascii_punctuation() && !matches!(c, '-' | '_' | '.' | '/' | ':' | ',')
    });
    let switches = characters
        .windows(2)
        .filter(|pair| {
            (is_digit(pair[0]) && is_letter(pair[1])) || (is_letter(pair[0]) && is_digit(pair[1]))
        })
        .count();
    let is_mixed = has_lower && has_upper && has_digit && has_symbol;
    let is_random = has_digit && (has_lower || has_upper) && switches >= 4 && is_varied(value);
    let is_word_with_number = || {
        let word = value.trim_end_matches(is_digit);
        word.len() >= 6 && value.len() - word.len() >= 2 && word.chars().all(is_letter)
    };
    is_mixed || is_random || (kind == SecretKind::Password && is_word_with_number())
}

#[cfg(test)]
mod tests {

    use pretty_assertions::assert_eq;

    use super::*;

    fn kind_in(text: &str) -> Option<SecretKind> {
        added("", text)
    }

    /// Joined here so that no complete token is in the repository.
    fn token(prefix: &str, rest: &str) -> String {
        format!("{prefix}{rest}")
    }

    const RANDOM: &str = "q7Zt2LmX9vBc4RnK8wYd1HsJ6gPf3TaE5uQo0iNxVb2M";

    #[test]
    fn known_tokens_are_found_anywhere() {
        for prefix in [
            "ghp_",
            "github_pat_",
            "glpat-",
            "sk-ant-api03-",
            "sk-",
            "sk_live_",
            "xoxb-1234567890-",
            "npm_",
            "hf_",
        ] {
            let token = token(prefix, RANDOM);
            for text in [
                token.clone(),
                format!("Use `{token}` for the build."),
                format!("curl -H 'Authorization: Bearer {token}'"),
                format!("https://example.com/?key={token}&page=2"),
            ] {
                assert_eq!(kind_in(&text), Some(SecretKind::Token), "{prefix}");
            }
        }
        let aws = token("AKIA", "Z7Q2M4XK9TB3WPLD");
        assert_eq!(kind_in(&aws), Some(SecretKind::Token));
        let web_token = [
            "eyJhbGciOiJIUzI1NiJ9",
            "eyJzdWIiOiIxMjM0NTY3ODkwIn0",
            RANDOM,
        ]
        .join(".");
        assert_eq!(kind_in(&web_token), Some(SecretKind::Token));
    }

    #[test]
    fn private_keys_are_found_with_their_content_only() {
        let header = token("-----BEGIN OPENSSH ", "PRIVATE KEY-----");
        for separator in ["\n", "\\n"] {
            let key = format!("{header}{separator}{RANDOM}{separator}-----END");
            assert_eq!(kind_in(&key), Some(SecretKind::PrivateKey));
        }
        assert_eq!(
            kind_in(&format!("The file starts with `{header}` and then base64.")),
            None
        );
    }

    #[test]
    fn assigned_passwords_and_tokens_are_found() {
        for (text, kind) in [
            ("password: Tr0ub4dor&3", SecretKind::Password),
            ("- **Password:** `Summer2024!`", SecretKind::Password),
            ("senha: minhasenha123", SecretKind::Password),
            ("A senha do banco = Banco@2024", SecretKind::Password),
            ("DB_PASSWORD=\"k8Jx2mQ9vL4t\"", SecretKind::Password),
            ("API key: 9f86d081884c7d659a2f", SecretKind::Token),
            ("client_secret = 'a1B2c3D4e5F6g7H8'", SecretKind::Token),
            (
                "postgres://admin:x7Kq2Lm9Pz4w@db.internal/app",
                SecretKind::Password,
            ),
        ] {
            assert_eq!(kind_in(text), Some(kind), "{text}");
        }
    }

    #[test]
    fn ordinary_technical_text_is_not_a_secret() {
        for text in [
            "password: required",
            "Password hashing: argon2id with 64 MiB",
            "password: argon2id",
            "password: String",
            "token: string | undefined",
            "const token = await getToken(user1)",
            "api_key = os.environ[\"SERVICE_KEY_2\"]",
            "secret: ${{ secrets.DEPLOY_KEY_1 }}",
            "GITHUB_TOKEN=<your-token-here-123>",
            "password=$DB_PASSWORD_1",
            "token: ghp_xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx",
            "max_token: 4096",
            "next_token = parser.next_token2()",
            "postgres://user:password@localhost:5432/app",
            "https://example.com:8080/a@b",
            "The access key AKIAIOSFODNN7EXAMPLE is from the documentation",
            "id: 0198f1c2-7d0a-7c3e-9b1d-3f4f5a6b7c8d",
            "commit 9f86d081884c7d659a2feaa0c55ad015a3bf4f1b",
            "sha256: 9f86d081884c7d659a2feaa0c55ad015a3bf4f1b",
            "The secret: keep functions small",
            "https://ci.example.com/password-hashes/actions?query=workflow%3Apbkdf2",
            "https://source.example.com/password_manager.cc?l=295-298;drc=00053fb4d880a925c890",
            "sk-learn-style-names-are-long-but-they-are-not-keys-v2",
        ] {
            assert_eq!(kind_in(text), None, "{text}");
        }
    }
}
