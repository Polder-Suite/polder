//! Which addresses the app may open.

use url::{Host, Url};

/// Reads what someone typed as the address of an installation. Without a scheme
/// it means https. Plain http is only for this computer.
pub fn parse(input: &str) -> Result<Url, &'static str> {
    let input = input.trim();
    if input.is_empty() {
        return Err("Enter the address of your server.");
    }
    let with_scheme = if input.contains("://") {
        input.to_owned()
    } else {
        format!("https://{input}")
    };
    let url = Url::parse(&with_scheme).map_err(|_| "This is not a valid address.")?;
    if !url.username().is_empty() || url.password().is_some() {
        return Err("Leave the user name and password out of the address.");
    }
    let local = match url.host() {
        Some(Host::Domain(name)) => name == "localhost",
        Some(Host::Ipv4(ip)) => ip.is_loopback(),
        Some(Host::Ipv6(ip)) => ip.is_loopback(),
        None => false,
    };
    match url.scheme() {
        "https" => Ok(url),
        "http" if local => Ok(url),
        _ => Err("The address must start with https."),
    }
}

#[cfg(test)]
mod tests {
    use super::parse;

    #[test]
    fn adds_https_when_there_is_no_scheme() {
        let url = parse(" app.poldersuite.com ").map(String::from);
        assert_eq!(url, Ok("https://app.poldersuite.com/".to_owned()));
    }

    #[test]
    fn allows_http_only_on_this_computer() {
        assert!(parse("http://127.0.0.1:4290").is_ok());
        assert!(parse("http://localhost:4290").is_ok());
        assert!(parse("http://[::1]:4290").is_ok());
        assert!(parse("http://example.com").is_err());
        assert!(parse("http://localhost.example.com").is_err());
    }

    #[test]
    fn refuses_what_is_not_a_web_address() {
        assert!(parse("").is_err());
        assert!(parse("file:///C:/secret.txt").is_err());
        assert!(parse("javascript://alert(1)").is_err());
        assert!(parse("https://user:secret@example.com").is_err());
    }
}
