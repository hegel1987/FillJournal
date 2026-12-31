-- FillJournal local SQLite schema migration v4: trade tags and notes bound to
-- stable opening-fill trade identities (account_id, contract, opening_fill_id).
-- Every column uses STRICT TEXT or INTEGER types (never REAL).

CREATE TABLE tags (
    tag_id INTEGER PRIMARY KEY AUTOINCREMENT,
    name TEXT NOT NULL CHECK (
        length(trim(name)) > 0 AND name = trim(name)
    ),
    normalized_name TEXT NOT NULL UNIQUE CHECK (
        length(trim(normalized_name)) > 0
        AND normalized_name = lower(trim(normalized_name))
    ),
    created_at_utc TEXT NOT NULL CHECK (length(trim(created_at_utc)) > 0),
    updated_at_utc TEXT NOT NULL CHECK (length(trim(updated_at_utc)) > 0)
) STRICT;

CREATE TABLE trade_tags (
    account_id TEXT NOT NULL REFERENCES accounts(account_id) ON DELETE RESTRICT,
    contract TEXT NOT NULL REFERENCES instruments(symbol) ON DELETE RESTRICT,
    opening_fill_id TEXT NOT NULL CHECK (
        length(trim(opening_fill_id)) > 0 AND opening_fill_id = trim(opening_fill_id)
    ),
    tag_id INTEGER NOT NULL REFERENCES tags(tag_id) ON DELETE CASCADE,
    attached_at_utc TEXT NOT NULL CHECK (length(trim(attached_at_utc)) > 0),
    PRIMARY KEY (account_id, contract, opening_fill_id, tag_id),
    FOREIGN KEY (account_id, contract, opening_fill_id)
        REFERENCES fills(account_id, contract, fill_id) ON DELETE CASCADE
) STRICT;

CREATE INDEX idx_trade_tags_tag_id
    ON trade_tags (tag_id, account_id, contract, opening_fill_id);

CREATE TABLE trade_notes (
    account_id TEXT NOT NULL REFERENCES accounts(account_id) ON DELETE RESTRICT,
    contract TEXT NOT NULL REFERENCES instruments(symbol) ON DELETE RESTRICT,
    opening_fill_id TEXT NOT NULL CHECK (
        length(trim(opening_fill_id)) > 0 AND opening_fill_id = trim(opening_fill_id)
    ),
    body TEXT NOT NULL CHECK (length(trim(body)) > 0),
    created_at_utc TEXT NOT NULL CHECK (length(trim(created_at_utc)) > 0),
    updated_at_utc TEXT NOT NULL CHECK (length(trim(updated_at_utc)) > 0),
    PRIMARY KEY (account_id, contract, opening_fill_id),
    FOREIGN KEY (account_id, contract, opening_fill_id)
        REFERENCES fills(account_id, contract, fill_id) ON DELETE CASCADE
) STRICT;

CREATE UNIQUE INDEX idx_trades_opening_anchor
    ON trades (account_id, contract, opening_fill_id);
