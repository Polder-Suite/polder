-- There are no passwords anymore. People sign in with an outside account, through Polder
-- Hub. Accounts, people and workspaces all stay.

-- Links for a new password. In a product this is also the link of the command `sign-in`,
-- which lasts minutes and can be made again.
DELETE FROM sign_in_links WHERE is_reset;

-- What is left is an invitation in Hub, or the link of the command in a product.
ALTER TABLE sign_in_links DROP COLUMN is_reset CASCADE;

ALTER TABLE local_accounts DROP COLUMN password_hash;
