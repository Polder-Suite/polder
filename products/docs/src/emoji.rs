//! Whether a text is one emoji, as it is typed in front of the title of a page.

/// A person with a skin tone, a family or a flag is one emoji of several characters.
pub fn is_one(text: &str) -> bool {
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
    use super::is_one;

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
}
