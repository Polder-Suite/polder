//! The emoji in front of the title of a page.

use polder_core::domain::Invalid;
use serde::Serialize;

/// Exactly one emoji.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, sqlx::Type)]
#[serde(transparent)]
#[sqlx(transparent)]
pub(crate) struct Emoji(String);

impl Emoji {
    /// The most characters in one emoji: a family with skin tones has eleven.
    const MAX: usize = 16;

    pub fn parse(emoji: &str) -> Result<Self, Invalid> {
        if emoji.chars().count() <= Self::MAX && is_one(emoji) {
            Ok(Self(emoji.to_owned()))
        } else {
            Err(Invalid::new(
                "The emoji is not one emoji",
                "Send one emoji, such as 🚀, or leave it out",
            ))
        }
    }

    /// Empty text is not the same as leaving it out.
    pub fn parse_optional(emoji: Option<&str>) -> Result<Option<Self>, Invalid> {
        emoji.map(Self::parse).transpose()
    }
}

/// A person with a skin tone, a family or a flag is one emoji of several characters.
fn is_one(text: &str) -> bool {
    let mut rest = text.chars().peekable();
    let Some(first) = rest.next() else {
        return false;
    };
    // A flag is two letters of its own alphabet.
    if is_flag_letter(first) {
        return rest.next().is_some_and(is_flag_letter) && rest.next().is_none();
    }
    // A digit, # or * is one only as a key on a keypad.
    if matches!(first, '0'..='9' | '#' | '*') {
        rest.next_if_eq(&'\u{FE0F}');
        return rest.next() == Some('\u{20E3}') && rest.next().is_none();
    }
    let mut base = first;
    loop {
        if !is_picture(base) {
            return false;
        }
        rest.next_if_eq(&'\u{FE0F}');
        rest.next_if(|c| matches!(c, '\u{1F3FB}'..='\u{1F3FF}'));
        // The letters of a region, as in the flag of Scotland.
        while rest
            .next_if(|c| matches!(c, '\u{E0020}'..='\u{E007F}'))
            .is_some()
        {}
        // Only a joiner makes one emoji of two.
        match (rest.next(), rest.next()) {
            (None, _) => return true,
            (Some('\u{200D}'), Some(next)) => base = next,
            _ => return false,
        }
    }
}

fn is_flag_letter(c: char) -> bool {
    matches!(c, '\u{1F1E6}'..='\u{1F1FF}')
}

fn is_picture(c: char) -> bool {
    matches!(c,
        '©' | '®' | '‼' | '⁉' | '™' | 'ℹ' | '〰' | '〽' | '㊗' | '㊙'
        | '\u{2194}'..='\u{21AA}'
        | '\u{2300}'..='\u{23FF}'
        | '\u{24C2}'
        | '\u{25A0}'..='\u{27BF}'
        | '\u{2934}'..='\u{2935}'
        | '\u{2B00}'..='\u{2BFF}'
        | '\u{1F000}'..='\u{1F1E5}'
        | '\u{1F200}'..='\u{1F3FA}'
        | '\u{1F400}'..='\u{1FAFF}')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_emoji_is_taken() {
        for text in ["🔥", "✅", "❤️", "👍🏽", "👩‍💻", "👨‍👩‍👧‍👦", "🇳🇱", "1️⃣", "🏴󠁧󠁢󠁳󠁣󠁴󠁿", "🏳️‍🌈"]
        {
            assert!(is_one(text), "{text}");
        }
    }

    #[test]
    fn anything_else_is_not() {
        for text in [
            "",
            "a",
            "1",
            "é",
            " ",
            "🔥🔥",
            "🔥 ",
            "a🔥",
            "🇳",
            "👩\u{200D}",
            "…",
        ] {
            assert!(!is_one(text), "{text:?}");
        }
    }

    #[test]
    fn empty_text_is_refused_and_leaving_it_out_is_not() {
        assert_eq!(Emoji::parse_optional(None), Ok(None));
        assert!(Emoji::parse_optional(Some("🚀")).is_ok());
        for text in ["", &"\u{1F468}\u{200D}".repeat(20)] {
            assert!(Emoji::parse_optional(Some(text)).is_err(), "{text:?}");
        }
    }
}
