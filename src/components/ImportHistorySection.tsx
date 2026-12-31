import { ImportBatchRecord, formatByteSize } from "../ipc";

export interface ImportHistorySectionProps {
  batches: ImportBatchRecord[];
  includeUndone: boolean;
  loading: boolean;
  confirmLoading: boolean;
  undoingBatchId: string | null;
  onToggleShowUndone: (checked: boolean) => void;
  onLoadBatches: () => void;
  onUndoBatch: (batchId: string) => void;
}

export function ImportHistorySection({
  batches,
  includeUndone,
  loading,
  confirmLoading,
  undoingBatchId,
  onToggleShowUndone,
  onLoadBatches,
  onUndoBatch,
}: ImportHistorySectionProps) {
  const busy = loading || confirmLoading || undoingBatchId !== null;

  return (
    <section
      id="import-batches"
      aria-label="Import batches"
      className="panel panel-section"
    >
      <div className="section-header">
        <div>
          <h2>Import History</h2>
          <p className="muted-line">
            Committed CSV import batches stored in SQLite. Undoing a batch
            atomically removes only its executions and recalculates affected
            accounts via filljournal-calc.
          </p>
        </div>
        <div className="item-actions">
          <label className="checkbox-label">
            <input
              type="checkbox"
              checked={includeUndone}
              onChange={(event) => onToggleShowUndone(event.target.checked)}
              disabled={busy}
            />
            Show undone
          </label>
          <button
            type="button"
            className="small-button"
            onClick={onLoadBatches}
            disabled={busy}
          >
            Load Batches
          </button>
        </div>
      </div>

      {batches.length === 0 ? (
        <p className="empty-state">
          No import batches loaded yet. Confirm a CSV preview or load existing
          batches to inspect import history and undo imports.
        </p>
      ) : (
        <ul className="account-list" aria-label="Import batch history">
          {batches.map((batch) => (
            <li key={batch.batchId} className="account-item batch-item">
              <div className="batch-item-body">
                <div className="batch-item-title">
                  <strong className="mono-cell">{batch.batchId}</strong> —{" "}
                  <span>{batch.sourceLabel}</span>{" "}
                  <span className="pill pill-muted">
                    {formatByteSize(batch.fileSizeBytes)}
                  </span>{" "}
                  <span className="pill">{batch.mappingName}</span>{" "}
                  <span className="pill pill-muted">{batch.rowMode}</span>{" "}
                  <span
                    className={
                      batch.status === "undone"
                        ? "pill pill-muted"
                        : "pill pill-long"
                    }
                  >
                    {batch.status}
                  </span>
                </div>

                <div className="muted-line mono-cell">
                  Imported: {batch.importedExecutions} execution(s) | DB
                  duplicates: {batch.duplicateInDatabaseExecutions} | In-file
                  duplicates: {batch.duplicateInFileExecutions} | Rows:{" "}
                  {batch.totalDataRows}
                </div>

                <div className="muted-line mono-cell">
                  At: {batch.importedAtUtc}
                  {batch.undoneAtUtc && ` | Undone: ${batch.undoneAtUtc}`} |{" "}
                  <span title={batch.sourceSha256}>
                    SHA-256: {batch.sourceSha256.slice(0, 12)}…
                  </span>
                </div>

                {batch.accounts.length > 0 && (
                  <div className="batch-accounts-row">
                    <span className="muted-line">Accounts:</span>
                    {batch.accounts.map((acc) => (
                      <span
                        key={acc.accountId}
                        className="pill pill-account mono-cell"
                      >
                        {acc.accountId} ({acc.importedExecutions})
                      </span>
                    ))}
                  </div>
                )}
              </div>

              <div className="item-actions">
                {batch.status === "committed" && (
                  <button
                    type="button"
                    className="small-button small-button-danger"
                    onClick={() => onUndoBatch(batch.batchId)}
                    disabled={busy}
                  >
                    {undoingBatchId === batch.batchId
                      ? "Undoing..."
                      : "Undo Import"}
                  </button>
                )}
              </div>
            </li>
          ))}
        </ul>
      )}
    </section>
  );
}
