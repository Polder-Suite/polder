//! The queries on passages.

use polder_core::{access::ChangeableWorkspace, auth::Actor};
use serde::Serialize;
use sqlx::PgConnection;

use super::passages::{self, searchable};

/// A cut-off after the words that Postgres picks, for words without an end.
const MAX_EXCERPT: usize = 300;

#[derive(Serialize, sqlx::FromRow)]
pub(super) struct Found {
    pub page: String,
    pub title: String,
    /// The key of the workspace of the page.
    pub workspace: String,
    pub kind: String,
    /// Empty for the text before the first heading.
    pub heading: Option<String>,
    pub anchor: Option<String>,
    /// Plain text, not Markdown and not HTML.
    pub excerpt: String,
    /// The path in the screens of Docs, with the anchor.
    pub link: String,
}

/// Pages with every word in the title first, then by how well a passage fits. A
/// page gives at most 3 passages. When only the title fits, it gives its first.
pub(super) async fn find(
    connection: &mut PgConnection,
    actor: &Actor,
    words: &str,
    workspace_id: Option<&str>,
    limit: i64,
    skip: i64,
) -> Result<Vec<Found>, sqlx::Error> {
    let mut found: Vec<Found> = sqlx::query_as(
        r#"WITH asked AS (
             SELECT websearch_to_tsquery('english', $2) AS query,
                 tsvector_to_array(to_tsvector('english', $2)) AS words),
         fits AS (
             SELECT s.page, s.position, s.heading, s.anchor, s.text, p.title, w.key AS workspace, p.kind,
                 ts_filter(s.words, '{a}') @@ asked.query AS in_title,
                 ts_rank(s.words, asked.query) AS rank
             FROM passages s
             JOIN pages p ON p.organisation_id = s.organisation_id AND p.id = s.page
             JOIN workspaces w ON w.id = p.workspace_id
             CROSS JOIN asked
             WHERE s.organisation_id = $1 AND p.archived_at IS NULL
               AND ($3::text IS NULL OR p.workspace_id = $3)
               AND ($6::text[] IS NULL OR p.workspace_id = ANY($6))
               AND s.words @@ asked.query
               AND (s.position = 0
                    OR tsvector_to_array(ts_filter(s.words, '{b,d}')) && asked.words)),
         best AS (
             SELECT *, row_number() OVER (PARTITION BY page ORDER BY rank DESC, position) AS place
             FROM fits),
         shown AS (
             SELECT * FROM best WHERE place <= 3
             ORDER BY in_title DESC, rank DESC, page, position LIMIT $4 OFFSET $5)
         SELECT page, title, workspace, kind, heading, anchor,
             ts_headline('english', text, asked.query,
                 'StartSel="", StopSel="", MaxWords=35, MinWords=15') AS excerpt,
             '/pages/' || page || coalesce('#' || anchor, '') AS link
         FROM shown CROSS JOIN asked
         ORDER BY in_title DESC, rank DESC, page, position"#,
    )
    .bind(&actor.organisation_id)
    .bind(searchable(words))
    .bind(workspace_id)
    .bind(limit)
    .bind(skip)
    .bind(actor.readable())
    .fetch_all(connection)
    .await?;
    for passage in &mut found {
        if passage.excerpt.chars().count() > MAX_EXCERPT {
            passage.excerpt = passage.excerpt.chars().take(MAX_EXCERPT).collect();
        }
    }
    Ok(found)
}

/// Fills `passages` again from the current title and text of a page. The workspace is
/// only asked for as the proof that it may be changed.
pub(crate) async fn index(
    connection: &mut PgConnection,
    organisation_id: &str,
    _: &ChangeableWorkspace,
    page: &str,
    title: &str,
    body: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query("DELETE FROM passages WHERE organisation_id = $1 AND page = $2")
        .bind(organisation_id)
        .bind(page)
        .execute(&mut *connection)
        .await?;
    let mut headings = Vec::new();
    let mut anchors = Vec::new();
    let mut heading_words = Vec::new();
    let mut texts = Vec::new();
    let mut text_words = Vec::new();
    for passage in passages::split(body) {
        let mut words = passage.under.join("\n");
        if let Some(heading) = &passage.heading {
            words.push('\n');
            words.push_str(&heading.text);
        }
        heading_words.push(passages::searchable(&words));
        let (heading, anchor) = passage.heading.map(|h| (h.text, h.anchor)).unzip();
        headings.push(heading);
        anchors.push(anchor);
        text_words.push(passages::searchable(&passage.text));
        texts.push(passage.text);
    }
    sqlx::query(
        "INSERT INTO passages (organisation_id, page, position, heading, anchor, text, words)
         SELECT $1, $2, new.place - 1, new.heading, new.anchor, new.text,
             setweight(to_tsvector('english', $3), 'A')
             || setweight(to_tsvector('english', new.heading_words), 'B')
             || setweight(to_tsvector('english', new.text_words), 'D')
         FROM unnest($4::text[], $5::text[], $6::text[], $7::text[], $8::text[])
             WITH ORDINALITY AS new (heading, anchor, heading_words, text, text_words, place)",
    )
    .bind(organisation_id)
    .bind(page)
    .bind(passages::searchable(title))
    .bind(headings)
    .bind(anchors)
    .bind(heading_words)
    .bind(texts)
    .bind(text_words)
    .execute(connection)
    .await?;
    Ok(())
}
