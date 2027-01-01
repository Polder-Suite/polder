-- People sign in with GitHub or with an OpenID Connect provider. The provider is "github"
-- or the issuer, and the subject is what says who someone is there: the number at GitHub,
-- and `sub` elsewhere.
ALTER TABLE github_accounts RENAME TO linked_accounts;
ALTER TABLE linked_accounts RENAME COLUMN github_id TO subject;
ALTER TABLE linked_accounts
    ALTER COLUMN subject TYPE text,
    ADD COLUMN provider text NOT NULL DEFAULT 'github';
ALTER TABLE linked_accounts ALTER COLUMN provider DROP DEFAULT;
DROP INDEX github_accounts_github_id_idx;
CREATE INDEX ON linked_accounts (provider, subject);
