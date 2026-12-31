-- FillJournal local SQLite schema migration v3: atomic import batches and undo tracking.
-- Every column uses STRICT TEXT or INTEGER types (never REAL).

CREATE TABLE import_batches (
    batch_id TEXT PRIMARY KEY NOT NULL CHECK (
        length(trim(batch_id)) > 0 AND batch_id = trim(batch_id)
    ),
    importer_id TEXT NOT NULL CHECK (length(trim(importer_id)) > 0),
    mapping_id TEXT NOT NULL CHECK (length(trim(mapping_id)) > 0),
    mapping_name TEXT NOT NULL CHECK (length(trim(mapping_name)) > 0),
    row_mode TEXT NOT NULL CHECK (row_mode IN ('execution', 'completedTrade')),
    source_label TEXT NOT NULL CHECK (length(trim(source_label)) > 0),
    source_sha256 TEXT NOT NULL CHECK (length(source_sha256) = 64),
    file_size_bytes INTEGER NOT NULL CHECK (file_size_bytes >= 0),
    total_data_rows INTEGER NOT NULL CHECK (total_data_rows >= 0),
    imported_executions INTEGER NOT NULL CHECK (imported_executions > 0),
    duplicate_in_database_executions INTEGER NOT NULL CHECK (duplicate_in_database_executions >= 0),
    duplicate_in_file_executions INTEGER NOT NULL CHECK (duplicate_in_file_executions >= 0),
    status TEXT NOT NULL CHECK (status IN ('committed', 'undone')),
    imported_at_utc TEXT NOT NULL CHECK (length(trim(imported_at_utc)) > 0),
    undone_at_utc TEXT CHECK (
        (status = 'committed' AND undone_at_utc IS NULL)
        OR (status = 'undone' AND undone_at_utc IS NOT NULL AND length(trim(undone_at_utc)) > 0)
    )
) STRICT;

CREATE INDEX idx_import_batches_status_time
    ON import_batches (status, imported_at_utc, batch_id);

CREATE TABLE import_batch_accounts (
    batch_id TEXT NOT NULL REFERENCES import_batches(batch_id) ON DELETE CASCADE,
    account_id TEXT NOT NULL CHECK (
        length(trim(account_id)) > 0 AND account_id = trim(account_id)
    ),
    imported_executions INTEGER NOT NULL CHECK (imported_executions > 0),
    PRIMARY KEY (batch_id, account_id)
) STRICT;

ALTER TABLE fills
    ADD COLUMN import_batch_id TEXT
    REFERENCES import_batches(batch_id) ON DELETE RESTRICT
    CHECK (
        import_batch_id IS NULL
        OR (length(trim(import_batch_id)) > 0 AND import_batch_id = trim(import_batch_id))
    );

CREATE INDEX idx_fills_import_batch
    ON fills (import_batch_id)
    WHERE import_batch_id IS NOT NULL;
