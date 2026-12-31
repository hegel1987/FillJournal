-- FillJournal local SQLite schema migration v2: stored declarative JSON column mappings.
-- Every column uses STRICT TEXT or INTEGER types (never REAL).

CREATE TABLE import_mappings (
    mapping_id TEXT PRIMARY KEY NOT NULL CHECK (
        length(trim(mapping_id)) > 0 AND mapping_id = trim(mapping_id)
    ),
    name TEXT NOT NULL CHECK (length(trim(name)) > 0),
    description TEXT,
    source_format TEXT NOT NULL CHECK (source_format IN ('csv')),
    row_mode TEXT NOT NULL CHECK (row_mode IN ('execution', 'completedTrade')),
    mapping_schema_version INTEGER NOT NULL CHECK (mapping_schema_version > 0),
    mapping_json TEXT NOT NULL CHECK (length(trim(mapping_json)) > 0),
    created_at_utc TEXT NOT NULL CHECK (length(trim(created_at_utc)) > 0),
    updated_at_utc TEXT NOT NULL CHECK (length(trim(updated_at_utc)) > 0)
) STRICT;
