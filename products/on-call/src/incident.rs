//! Status moves and the postmortem draft. Pure: no database and no real clock.

use chrono::{DateTime, Utc};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Investigating,
    Fixing,
    Monitoring,
    Resolved,
}

impl Status {
    pub const ALL: [Self; 4] = [
        Self::Investigating,
        Self::Fixing,
        Self::Monitoring,
        Self::Resolved,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Investigating => "investigating",
            Self::Fixing => "fixing",
            Self::Monitoring => "monitoring",
            Self::Resolved => "resolved",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|status| status.as_str() == text)
    }
}

/// A resolved incident takes no more status changes.
#[derive(Debug, PartialEq, Eq)]
pub struct AlreadyResolved;

/// What an update does to the status: the new one, or nothing when it stays.
/// Open incidents move freely, also back, because a fix can fail.
pub fn change(current: Status, asked: Option<Status>) -> Result<Option<Status>, AlreadyResolved> {
    match asked {
        None => Ok(None),
        Some(_) if current == Status::Resolved => Err(AlreadyResolved),
        Some(status) => Ok((status != current).then_some(status)),
    }
}

pub struct Postmortem {
    pub key: String,
    pub title: String,
    pub severity: i16,
    pub status: Status,
    pub services: Vec<String>,
    pub lead: Option<String>,
    pub investigator: Option<String>,
    pub communication: Option<String>,
    pub declared_at: DateTime<Utc>,
    pub resolved_at: Option<DateTime<Utc>>,
    pub timeline: Vec<Line>,
    pub follow_ups: Vec<FollowUp>,
}

pub struct Line {
    pub at: DateTime<Utc>,
    /// One sentence that we wrote. Names in it are outside text too.
    pub what: Vec<Part>,
    /// Text that someone typed, shown as it was.
    pub text: Option<String>,
}

pub enum Part {
    Ours(&'static str),
    Number(i64),
    Time(DateTime<Utc>),
    /// Anything that a person or another system wrote.
    Theirs(String),
}

pub struct FollowUp {
    pub text: String,
    pub done: bool,
}

/// Markdown. Text from people and other systems cannot add headings, links or
/// other structure: short text is escaped, and longer text is put in a code block.
pub fn postmortem(draft: &Postmortem) -> String {
    let mut out = format!(
        "# Postmortem: {} {}\n\n\
         _A draft made from the timeline. Check it and fill in what is missing._\n\n",
        draft.key,
        escape(&draft.title)
    );
    let mut fact = |name: &str, value: String| out.push_str(&format!("- {name}: {value}\n"));
    fact("Severity", format!("SEV {}", draft.severity));
    fact("Status", draft.status.as_str().to_owned());
    if !draft.services.is_empty() {
        let services: Vec<String> = draft.services.iter().map(|s| escape(s)).collect();
        fact("Services", services.join(", "));
    }
    for (role, person) in [
        ("Lead", &draft.lead),
        ("Investigator", &draft.investigator),
        ("Communication", &draft.communication),
    ] {
        if let Some(person) = person {
            fact(role, escape(person));
        }
    }
    fact("Declared", moment(draft.declared_at));
    if let Some(resolved_at) = draft.resolved_at {
        fact("Resolved", moment(resolved_at));
        fact(
            "Time to resolve",
            duration((resolved_at - draft.declared_at).num_minutes()),
        );
    }
    out.push_str(
        "\n## Summary\n\n_What happened, and who noticed?_\n\n\
         ## Impact\n\n_Who was affected, and how?_\n\n\
         ## Cause\n\n_Why did it happen?_\n\n\
         ## Timeline\n\n",
    );
    for line in &draft.timeline {
        out.push_str(&format!("- {}: ", moment(line.at)));
        for part in &line.what {
            match part {
                Part::Ours(text) => out.push_str(text),
                Part::Number(number) => out.push_str(&number.to_string()),
                Part::Time(at) => out.push_str(&moment(*at)),
                Part::Theirs(text) => out.push_str(&escape(text)),
            }
        }
        out.push('\n');
        if let Some(text) = &line.text {
            out.push_str(&fenced(text, "  "));
        }
    }
    out.push_str("\n## Follow-ups\n\n");
    if draft.follow_ups.is_empty() {
        out.push_str("_None yet._\n");
    }
    for follow_up in &draft.follow_ups {
        let mark = if follow_up.done { 'x' } else { ' ' };
        out.push_str(&format!("- [{mark}] {}\n", escape(&follow_up.text)));
    }
    out.push_str("\n## What went well, and what to change\n\n_Fill this in together._\n");
    out
}

fn moment(at: DateTime<Utc>) -> String {
    at.format("%Y-%m-%d %H:%M UTC").to_string()
}

fn duration(minutes: i64) -> String {
    let (hours, minutes) = (minutes / 60, minutes % 60);
    if hours == 0 {
        format!("{minutes} min")
    } else {
        format!("{hours} h {minutes} min")
    }
}

/// One line without any Markdown in it.
fn escape(text: &str) -> String {
    let mut out = String::new();
    for c in text
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
    {
        if "\\`*_[]<>#|~&!".contains(c) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// A code block with a fence that is longer than any in the text.
fn fenced(text: &str, indent: &str) -> String {
    let mut longest = 0;
    let mut run = 0;
    for c in text.chars() {
        run = if c == '`' { run + 1 } else { 0 };
        longest = longest.max(run);
    }
    let fence = "`".repeat((longest + 1).max(3));
    let mut out = format!("{indent}{fence}text\n");
    // A lone carriage return also ends a line in Markdown.
    for line in text.replace("\r\n", "\n").split(['\n', '\r']) {
        out.push_str(&format!("{indent}{line}\n"));
    }
    out.push_str(&format!("{indent}{fence}\n"));
    out
}

#[cfg(test)]
mod tests {
    use chrono::{TimeDelta, TimeZone};

    use super::*;

    fn draft() -> Postmortem {
        let declared_at = Utc.with_ymd_and_hms(2027, 1, 4, 14, 2, 0).unwrap();
        Postmortem {
            key: "INC-1".to_owned(),
            title: "Payments fail".to_owned(),
            severity: 2,
            status: Status::Resolved,
            services: vec!["checkout-api".to_owned()],
            lead: Some("Noor".to_owned()),
            investigator: None,
            communication: None,
            declared_at,
            resolved_at: Some(declared_at + TimeDelta::minutes(75)),
            timeline: Vec::new(),
            follow_ups: Vec::new(),
        }
    }

    /// The lines that Markdown would read as a heading, outside code blocks.
    fn headings(markdown: &str) -> Vec<&str> {
        let mut fence: Option<usize> = None;
        let mut found = Vec::new();
        for line in markdown.split(['\n', '\r']) {
            let start = line.trim_start();
            let ticks = start.chars().take_while(|c| *c == '`').count();
            match fence {
                Some(open) if ticks >= open && start.trim_end().len() == ticks => fence = None,
                Some(_) => {}
                None if ticks >= 3 => fence = Some(ticks),
                None if start.starts_with('#') || start.starts_with("===") => found.push(line),
                None => {}
            }
        }
        assert_eq!(fence, None, "a code block is left open");
        found
    }

    #[test]
    fn an_open_incident_moves_both_ways() {
        use Status::{Fixing, Investigating, Monitoring, Resolved};
        assert_eq!(change(Investigating, Some(Fixing)), Ok(Some(Fixing)));
        assert_eq!(
            change(Monitoring, Some(Investigating)),
            Ok(Some(Investigating))
        );
        assert_eq!(change(Monitoring, Some(Resolved)), Ok(Some(Resolved)));
        assert_eq!(change(Fixing, Some(Fixing)), Ok(None));
        assert_eq!(change(Fixing, None), Ok(None));
    }

    #[test]
    fn a_resolved_incident_takes_no_status() {
        for status in Status::ALL {
            assert_eq!(change(Status::Resolved, Some(status)), Err(AlreadyResolved));
        }
        assert_eq!(change(Status::Resolved, None), Ok(None));
    }

    #[test]
    fn the_draft_says_how_long_it_took() {
        let text = postmortem(&draft());
        assert!(text.starts_with("# Postmortem: INC-1 Payments fail\n"));
        assert!(text.contains("- Time to resolve: 1 h 15 min\n"));
        assert!(text.contains("_None yet._"));
    }

    #[test]
    fn outside_text_cannot_forge_headings() {
        let clean = headings(&postmortem(&draft())).len();
        let attack = "x\n# Forged\r## Also forged\n```\n# After a fence\n````\n===";
        let mut draft = draft();
        draft.title = attack.to_owned();
        draft.services = vec![attack.to_owned()];
        draft.lead = Some(attack.to_owned());
        draft.timeline = vec![Line {
            at: draft.declared_at,
            what: vec![Part::Theirs(attack.to_owned()), Part::Ours(" wrote:")],
            text: Some(attack.to_owned()),
        }];
        draft.follow_ups = vec![FollowUp {
            text: attack.to_owned(),
            done: false,
        }];
        let text = postmortem(&draft);
        assert_eq!(headings(&text).len(), clean, "{text}");
    }

    #[test]
    fn short_text_cannot_add_links_or_html() {
        let mut draft = draft();
        draft.title = "[a](http://evil) <img src=x>".to_owned();
        let text = postmortem(&draft);
        assert!(
            text.contains("\\[a\\](http://evil) \\<img src=x\\>"),
            "{text}"
        );
    }
}
