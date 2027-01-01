-- The theme of the screens. Hub keeps it, and every product keeps a copy. People are
-- named by their subject, as in `workspace_members`. No row means never chosen.
CREATE TABLE themes (
    subject text PRIMARY KEY,
    theme   text NOT NULL CHECK (theme IN ('system', 'light', 'dark'))
);
