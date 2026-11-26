//! Secret redaction for anything that reaches the command log or the screen.
//!
//! Covers credentials embedded in URLs (`https://user:token@host`), well-known
//! token shapes (GitHub, GitLab, Bitbucket app passwords in URLs, bearer
//! headers) and `password=`/`token=` style key/value pairs.

const MASK: &str = "***";

/// Redact secrets from a single string.
pub fn redact(input: &str) -> String {
    let s = redact_url_userinfo(input);
    let s = redact_token_prefixes(&s);
    redact_key_values(&s)
}

/// Redact every argument of a command line.
pub fn redact_args(args: &[String]) -> Vec<String> {
    args.iter().map(|a| redact(a)).collect()
}

/// `scheme://user:secret@host` -> `scheme://user:***@host`, and
/// `scheme://token@host` (no colon, long opaque user) -> `scheme://***@host`.
fn redact_url_userinfo(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(pos) = rest.find("://") {
        let (head, tail) = rest.split_at(pos + 3);
        out.push_str(head);
        // userinfo ends at the first '@' before any '/', whitespace or quote.
        let end_of_authority = tail
            .find(|c: char| c == '/' || c.is_whitespace() || c == '"' || c == '\'')
            .unwrap_or(tail.len());
        let authority = &tail[..end_of_authority];
        if let Some(at) = authority.rfind('@') {
            let userinfo = &authority[..at];
            if let Some(colon) = userinfo.find(':') {
                out.push_str(&userinfo[..colon]);
                out.push(':');
                out.push_str(MASK);
            } else if looks_like_token(userinfo) {
                out.push_str(MASK);
            } else {
                out.push_str(userinfo);
            }
            out.push_str(&authority[at..]);
            rest = &tail[end_of_authority..];
        } else {
            rest = tail;
        }
    }
    out.push_str(rest);
    out
}

fn looks_like_token(s: &str) -> bool {
    s.len() >= 20 && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

/// Known token prefixes: GitHub (ghp_, gho_, ghu_, ghs_, ghr_, github_pat_),
/// GitLab (glpat-), Bitbucket/Atlassian (ATBB, ATATT), Slack-like xox*.
fn redact_token_prefixes(input: &str) -> String {
    const PREFIXES: [&str; 10] = [
        "github_pat_", "ghp_", "gho_", "ghu_", "ghs_", "ghr_", "glpat-", "ATBB", "ATATT", "xoxb-",
    ];
    let mut out = input.to_string();
    for p in PREFIXES {
        let mut search_from = 0;
        while let Some(rel) = out[search_from..].find(p) {
            let start = search_from + rel;
            let tok_end = out[start..]
                .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '-'))
                .map(|e| start + e)
                .unwrap_or(out.len());
            if tok_end - start >= p.len() + 8 {
                out.replace_range(start..tok_end, MASK);
                search_from = start + MASK.len();
            } else {
                search_from = tok_end.max(start + 1);
            }
            if search_from >= out.len() {
                break;
            }
        }
    }
    out
}

/// `password=xyz`, `token: xyz`, `Authorization: Bearer xyz`.
fn redact_key_values(input: &str) -> String {
    let lower = input.to_ascii_lowercase();
    let keys = ["password=", "password:", "passwd=", "token=", "access_token=", "authorization: bearer ", "authorization: basic ", "private-token: "];
    let mut ranges: Vec<(usize, usize)> = Vec::new();
    for key in keys {
        let mut from = 0;
        while let Some(rel) = lower[from..].find(key) {
            let vstart = from + rel + key.len();
            let vstart = vstart + input[vstart..].len() - input[vstart..].trim_start().len();
            let vend = input[vstart..]
                .find(|c: char| c.is_whitespace() || c == '&' || c == '"' || c == '\'')
                .map(|e| vstart + e)
                .unwrap_or(input.len());
            if vend > vstart && &input[vstart..vend] != MASK {
                ranges.push((vstart, vend));
            }
            from = vend.max(from + rel + 1);
            if from >= lower.len() {
                break;
            }
        }
    }
    if ranges.is_empty() {
        return input.to_string();
    }
    ranges.sort();
    let mut out = String::with_capacity(input.len());
    let mut last = 0;
    for (s, e) in ranges {
        if s < last {
            continue;
        }
        out.push_str(&input[last..s]);
        out.push_str(MASK);
        last = e;
    }
    out.push_str(&input[last..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn url_password_is_masked() {
        assert_eq!(redact("https://bob:s3cret@github.com/a/b.git"), "https://bob:***@github.com/a/b.git");
    }

    #[test]
    fn url_token_user_is_masked() {
        let t = "https://abcdefghijklmnopqrstuvwxyz123456@gitlab.com/x.git";
        assert_eq!(redact(t), "https://***@gitlab.com/x.git");
    }

    #[test]
    fn plain_user_is_kept() {
        assert_eq!(redact("https://git@github.com/a/b"), "https://git@github.com/a/b");
        assert_eq!(redact("git@github.com:a/b.git"), "git@github.com:a/b.git");
    }

    #[test]
    fn tokens_are_masked() {
        let s = "remote: token ghp_ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789 used";
        assert_eq!(redact(s), "remote: token *** used");
        assert_eq!(redact("glpat-abcdefghijklmnop1234"), "***");
    }

    #[test]
    fn key_values_are_masked() {
        assert_eq!(redact("password=hunter2&x=1"), "password=***&x=1");
        assert_eq!(redact("Authorization: Bearer abc.def"), "Authorization: Bearer ***");
    }
}
