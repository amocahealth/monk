//! A git remote's host and repository, read from its URL.

/// What a remote URL points at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Remote {
    /// The host, without a port or user: `github.com`.
    pub host: String,
    /// `owner/name`, without `.git`, when the path has both.
    pub repo: Option<String>,
    /// Reached over SSH, so git signs in with an SSH key, not a token.
    pub ssh: bool,
}

/// Read `https://host/owner/name(.git)`, `ssh://[user@]host[:port]/owner/name`
/// and `user@host:owner/name`. Local paths and `file://` give `None`.
pub fn parse_remote(url: &str) -> Option<Remote> {
    let url = url.trim();
    let (rest, ssh) = if let Some(r) = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))
    {
        (r, false)
    } else if let Some(r) = url
        .strip_prefix("ssh://")
        .or_else(|| url.strip_prefix("git+ssh://"))
    {
        (r, true)
    } else if let Some((user_host, path)) = url.split_once(':')
        && user_host.contains('@')
        && !user_host.contains('/')
    {
        // scp-like: git@github.com:owner/name.git
        let host = user_host.rsplit('@').next()?;
        return Some(Remote {
            host: host.to_ascii_lowercase(),
            repo: repo_of(path),
            ssh: true,
        });
    } else {
        return None;
    };
    let (authority, path) = rest.split_once('/').unwrap_or((rest, ""));
    let host = authority.rsplit('@').next()?;
    let host = host.split(':').next()?.to_ascii_lowercase();
    if host.is_empty() {
        return None;
    }
    Some(Remote {
        host,
        repo: repo_of(path),
        ssh,
    })
}

fn repo_of(path: &str) -> Option<String> {
    let path = path.trim_matches('/');
    let path = path.strip_suffix(".git").unwrap_or(path);
    let mut parts = path.split('/').filter(|p| !p.is_empty());
    let (owner, name) = (parts.next()?, parts.next()?);
    parts.next().is_none().then(|| format!("{owner}/{name}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(host: &str, repo: Option<&str>, ssh: bool) -> Option<Remote> {
        Some(Remote {
            host: host.into(),
            repo: repo.map(str::to_owned),
            ssh,
        })
    }

    #[test]
    fn reads_every_usual_form() {
        assert_eq!(
            parse_remote("https://github.com/amocahealth/monk.git"),
            r("github.com", Some("amocahealth/monk"), false)
        );
        assert_eq!(
            parse_remote("https://me@GitHub.com/o/r"),
            r("github.com", Some("o/r"), false)
        );
        assert_eq!(
            parse_remote("git@github.com:o/r.git"),
            r("github.com", Some("o/r"), true)
        );
        assert_eq!(
            parse_remote("ssh://git@git.corp.example:2222/team/notes.git"),
            r("git.corp.example", Some("team/notes"), true)
        );
        assert_eq!(
            parse_remote("https://git.corp.example/"),
            r("git.corp.example", None, false)
        );
        assert_eq!(parse_remote("/srv/git/notes.git"), None);
        assert_eq!(parse_remote("file:///srv/git/notes.git"), None);
        assert_eq!(parse_remote("C:/repos/notes"), None);
    }
}
