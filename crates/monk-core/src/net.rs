//! Small checks on URLs: which host one names, and whether that host is
//! this machine. Used where vault data would leave the machine (long-term
//! memory, a local model server) unless the user allowed it.

/// The host of `url` (`scheme://[user@]host[:port][/path]`), without the
/// brackets of an IPv6 address. `None` when there is no scheme or host.
pub fn url_host(url: &str) -> Option<&str> {
    let rest = url.split_once("://")?.1;
    let authority = rest.split(['/', '?', '#']).next()?;
    let authority = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
    let host = if let Some(inner) = authority.strip_prefix('[') {
        &inner[..inner.find(']')?]
    } else {
        match authority.rsplit_once(':') {
            Some((h, p)) if p.bytes().all(|b| b.is_ascii_digit()) => h,
            _ => authority,
        }
    };
    (!host.is_empty()).then_some(host)
}

/// The port `url` names, else the scheme's (80 for http, 443 for https).
pub fn url_port(url: &str) -> Option<u16> {
    let (scheme, rest) = url.split_once("://")?;
    let authority = rest.split(['/', '?', '#']).next()?;
    let authority = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
    let after_host = match authority.strip_prefix('[') {
        Some(inner) => &inner[inner.find(']')? + 1..],
        None => authority.rsplit_once(':').map_or("", |(_, p)| p),
    };
    let port = after_host.trim_start_matches(':');
    if !port.is_empty() {
        return port.parse().ok();
    }
    match scheme {
        "http" => Some(80),
        "https" => Some(443),
        _ => None,
    }
}

/// Whether `url` names this machine: `localhost` or a loopback address.
pub fn is_loopback_url(url: &str) -> bool {
    url_host(url).is_some_and(|h| {
        h.eq_ignore_ascii_case("localhost")
            || h.parse::<std::net::IpAddr>()
                .is_ok_and(|ip| ip.is_loopback())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hosts_and_loopback() {
        assert_eq!(url_host("http://localhost:1234"), Some("localhost"));
        assert_eq!(
            url_host("https://api.anthropic.com/v1"),
            Some("api.anthropic.com")
        );
        assert_eq!(url_host("http://[::1]:11434"), Some("::1"));
        assert_eq!(url_host("http://u:p@10.0.0.2:80/x"), Some("10.0.0.2"));
        assert_eq!(url_host("localhost:1234"), None);
        assert_eq!(url_host("http://"), None);
        assert_eq!(url_port("http://127.0.0.1:30000/v1"), Some(30000));
        assert_eq!(url_port("http://[::1]:8080"), Some(8080));
        assert_eq!(url_port("http://localhost"), Some(80));
        assert_eq!(url_port("https://api.anthropic.com"), Some(443));
        assert_eq!(url_port("http://h:notaport"), None);
        for local in [
            "http://localhost:1234",
            "http://127.0.0.1:11434",
            "http://127.3.4.5",
            "http://[::1]:1234/",
            "http://LOCALHOST",
        ] {
            assert!(is_loopback_url(local), "{local}");
        }
        for remote in [
            "http://192.168.1.5:1234",
            "https://api.anthropic.com",
            "http://localhost.example.com",
            "http://evil.com@",
            "nonsense",
        ] {
            assert!(!is_loopback_url(remote), "{remote}");
        }
    }
}
