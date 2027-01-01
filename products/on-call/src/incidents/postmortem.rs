//! The draft of a postmortem, made from the timeline. Pure: no database and no real clock.

use chrono::{DateTime, Utc};

use super::{
    domain::{Role, Status},
    store::Entry,
};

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

/// One entry as a sentence of the postmortem.
pub fn line(entry: &Entry, all: &[Entry], name: &impl Fn(&str) -> String) -> Line {
    use Part::{Number, Ours, Theirs, Time};

    let detail = |field: &str| entry.details[field].as_str().unwrap_or_default().to_owned();
    let number = |field: &str| Number(entry.details[field].as_i64().unwrap_or_default());
    let who = || {
        let mut parts = Vec::new();
        match &entry.person {
            Some(person) if entry.actor.as_deref() == Some("agent") => {
                parts.extend([Ours("An agent for "), Theirs(name(person))]);
            }
            Some(person) => parts.push(Theirs(name(person))),
            None => parts.push(Ours("Someone")),
        }
        parts
    };
    let mut text = None;
    let what = match (entry.source.as_str(), entry.kind.as_str()) {
        ("alert", "triggered") => vec![Ours("The alert came in.")],
        ("alert", "page_queued") => {
            let mut what = vec![Ours("A page for ")];
            what.extend(who());
            what.extend([
                Ours(" was queued (step "),
                number("step"),
                Ours("). Nothing was sent."),
            ]);
            what
        }
        ("alert", "nobody_on_call") => vec![
            Ours("Step "),
            number("step"),
            Ours(" reached nobody, because nobody was on call."),
        ],
        ("alert", "acknowledged") => {
            let mut what = who();
            what.push(Ours(" acknowledged the alert."));
            what
        }
        ("alert", "escalated") => {
            let mut what = who();
            what.push(Ours(" asked to page the next person."));
            what
        }
        ("alert", "resolved") if entry.person.is_none() => {
            vec![Ours("The monitoring tool reported that the alert is over.")]
        }
        ("alert", "resolved") => {
            let mut what = who();
            what.push(Ours(" resolved the alert."));
            what
        }
        (_, "declared") => {
            let mut what = who();
            what.extend([
                Ours(" declared the incident as SEV "),
                number("severity"),
                Ours("."),
            ]);
            what
        }
        (_, "update") => {
            text = Some(detail("text"));
            let mut what = who();
            what.push(match detail("audience").as_str() {
                "public" => Ours(" wrote a public update (sent nowhere)"),
                _ => Ours(" wrote an update"),
            });
            if let Some(status) = Status::parse(&detail("status")) {
                what.extend([Ours(" and set the status to "), Ours(status.as_str())]);
            }
            let corrected = entry
                .corrects
                .as_ref()
                .and_then(|id| all.iter().find(|other| other.id.as_ref() == Some(id)));
            if let Some(corrected) = corrected {
                what.extend([Ours(", correcting the entry of "), Time(corrected.at)]);
            }
            what.push(Ours(":"));
            what
        }
        (_, "role") => {
            let mut what = who();
            let role = Role::parse(&detail("role")).map_or("a role", Role::as_str);
            match entry.details["person"].as_str() {
                Some(person) => {
                    what.extend([Ours(" made "), Theirs(name(person)), Ours(" "), Ours(role)]);
                }
                None => what.extend([Ours(" left the role of "), Ours(role), Ours(" empty")]),
            }
            what.push(Ours("."));
            what
        }
        (_, kind) => {
            text = Some(detail("text"));
            let mut what = who();
            what.push(match kind {
                "follow_up" => Ours(" added a follow-up:"),
                "follow_up_done" => Ours(" ticked off a follow-up:"),
                "follow_up_reopened" => Ours(" opened a follow-up again:"),
                _ => Ours(" changed something."),
            });
            what
        }
    };
    Line {
        at: entry.at,
        what,
        text,
    }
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
