//! What a product sends along when somebody signs in to it.

use openidconnect::{PkceCodeChallenge, PkceCodeVerifier, url::form_urlencoded};
use polder_core::domain::Invalid;

/// Long enough for a browser to go back and a server to ask.
pub(super) const CODE_SECONDS: i32 = 60;

/// A PKCE challenge: SHA-256 in base64url without padding.
#[derive(Debug, sqlx::Type)]
#[sqlx(transparent)]
pub(super) struct Challenge(String);

impl Challenge {
    pub fn parse(challenge: String) -> Result<Self, Invalid> {
        let is_valid = challenge.len() == 43
            && challenge
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
        if is_valid {
            Ok(Self(challenge))
        } else {
            Err(Invalid::new(
                "The challenge is not valid",
                "Start again from the product",
            ))
        }
    }

    /// Whether whoever has this verifier made the challenge.
    pub fn is_proved_by(&self, verifier: String) -> bool {
        let verifier = PkceCodeVerifier::new(verifier);
        // The library panics on a length outside the standard.
        (43..=128).contains(&verifier.secret().len())
            && PkceCodeChallenge::from_code_verifier_sha256(&verifier).as_str() == self.0
    }
}

/// A state or nonce. It comes back unchanged, so any short text is fine.
#[derive(Debug, sqlx::Type)]
#[sqlx(transparent)]
pub(super) struct Echo(String);

impl Echo {
    pub fn parse(text: String) -> Result<Self, Invalid> {
        if (1..=500).contains(&text.len()) && text.bytes().all(|b| b.is_ascii_graphic()) {
            Ok(Self(text))
        } else {
            Err(Invalid::new(
                "The state or nonce is missing or not valid",
                "Start again from the product",
            ))
        }
    }

    pub fn into_string(self) -> String {
        self.0
    }
}

/// Where the browser goes with a code. Only ever the page of the product for this.
pub(super) fn return_url(redirect_uri: &str, code: &str, state: &Echo) -> String {
    let query = form_urlencoded::Serializer::new(String::new())
        .append_pair("code", code)
        .append_pair("state", &state.0)
        .finish();
    format!("{redirect_uri}?{query}")
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_challenge_belongs_to_one_verifier() {
        // The example of RFC 7636.
        let verifier = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
        let text = "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM";
        let challenge = Challenge::parse(text.to_owned()).unwrap();
        assert!(challenge.is_proved_by(verifier.to_owned()));
        assert!(!challenge.is_proved_by(verifier.replace('d', "e")));
        assert!(!challenge.is_proved_by(String::new()));
        assert!(!challenge.is_proved_by("a".repeat(1000)));
        // As with the method `plain`, where the challenge is the verifier itself.
        assert!(!challenge.is_proved_by(text.to_owned()));
        for wrong in ["short", &"+".repeat(43), &"a".repeat(44)] {
            assert!(Challenge::parse(wrong.to_owned()).is_err());
        }
    }

    #[test]
    fn a_state_goes_back_as_it_came() {
        let state = Echo::parse("a&b=c".to_owned()).unwrap();
        assert_eq!(
            return_url("http://a.example/signed-in", "code", &state),
            "http://a.example/signed-in?code=code&state=a%26b%3Dc"
        );
        assert!(Echo::parse("x".repeat(500)).is_ok());
        for wrong in ["", "a b", "é", &"x".repeat(501)] {
            assert!(Echo::parse(wrong.to_owned()).is_err());
        }
    }
}
