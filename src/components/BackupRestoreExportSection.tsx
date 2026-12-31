import { ChangeEvent, useRef } from "react";
import {
  BackupInspection,
  BackupRecord,
  CsvExportDataset,
  CsvExportResult,
  DEFAULT_MAX_BACKUP_BYTES,
  formatBackupReason,
  formatByteSize,
} from "../ipc";

export interface BackupRestoreExportSectionProps {
  backups: BackupRecord[];
  backupInspection: BackupInspection | null;
  backupBusy: boolean;
  restoreBusy: boolean;
  exportBusy: boolean;
  workspaceSwitching?: boolean;
  csvExportDataset: CsvExportDataset;
  lastCsvExport: CsvExportResult | null;
  backupNotice: string | null;
  backupError: string | null;
  onRefreshBackups: () => void;
  onCreateBackup: (downloadCopy: boolean) => void;
  onDownloadManagedBackup: (backupId: string) => void;
  onInspectManagedBackup: (backupId: string) => void;
  onBackupFileSelected: (file: File) => void;
  onDiscardBackupInspection: () => void;
  onConfirmRestore: () => void;
  onCsvExportDatasetChange: (dataset: CsvExportDataset) => void;
  onExportCsv: () => void;
  onDownloadLastCsvExport: () => void;
}

export function BackupRestoreExportSection({
  backups,
  backupInspection,
  backupBusy,
  restoreBusy,
  exportBusy,
  workspaceSwitching = false,
  csvExportDataset,
  lastCsvExport,
  backupNotice,
  backupError,
  onRefreshBackups,
  onCreateBackup,
  onDownloadManagedBackup,
  onInspectManagedBackup,
  onBackupFileSelected,
  onDiscardBackupInspection,
  onConfirmRestore,
  onCsvExportDatasetChange,
  onExportCsv,
  onDownloadLastCsvExport,
}: BackupRestoreExportSectionProps) {
  const fileInputRef = useRef<HTMLInputElement | null>(null);
  const anyBusy = backupBusy || restoreBusy || exportBusy || workspaceSwitching;

  function handleFileChange(event: ChangeEvent<HTMLInputElement>) {
    const file = event.target.files?.[0];
    if (file) {
      onBackupFileSelected(file);
    }
    if (fileInputRef.current) {
      fileInputRef.current.value = "";
    }
  }

  return (
    <section
      id="backup-restore-export"
      aria-label="Backup, restore, and export"
      className="panel panel-section"
    >
      <div className="section-header">
        <div>
          <h2>Backup, Restore &amp; Export</h2>
          <p className="hint-text">
            Create WAL-safe SQLite backups with embedded schema version, verify
            and restore backups with an automatic pre-restore safety snapshot,
            and export formula-safe CSV files.
          </p>
        </div>
        <div className="inline-actions">
          <button
            type="button"
            className="primary-button"
            onClick={() => onCreateBackup(false)}
            disabled={anyBusy}
          >
            {backupBusy ? "Working..." : "Create Backup"}
          </button>
          <button
            type="button"
            className="secondary-button"
            onClick={() => onCreateBackup(true)}
            disabled={anyBusy}
          >
            Create &amp; Download Copy
          </button>
          <button
            type="button"
            className="small-button"
            onClick={onRefreshBackups}
            disabled={anyBusy}
          >
            Refresh Backups
          </button>
        </div>
      </div>

      {backupError && (
        <div role="alert" className="panel panel-error">
          <strong>Backup / Export Error:</strong> {backupError}
        </div>
      )}

      {backupNotice && (
        <div role="status" className="panel panel-success">
          {backupNotice}
        </div>
      )}

      <div className="backup-grid">
        <div className="backup-card">
          <h3>Managed Backups</h3>
          <p className="hint-text">
            Stored strictly in the application&apos;s managed backups folder.
            Automatic backups are also saved here before restores and schema
            upgrades.
          </p>
          {backups.length === 0 ? (
            <p className="empty-state">
              No managed backups loaded yet. Create a backup or click Refresh
              Backups.
            </p>
          ) : (
            <div className="table-scroll">
              <table className="trades-table">
                <thead>
                  <tr>
                    <th>Backup</th>
                    <th>Reason</th>
                    <th>Schema</th>
                    <th>Created (UTC)</th>
                    <th>Size</th>
                    <th>Contents</th>
                    <th>Actions</th>
                  </tr>
                </thead>
                <tbody>
                  {backups.map((item) => (
                    <tr key={item.backupId}>
                      <td className="mono-cell">{item.backupId}</td>
                      <td>
                        <span className="pill pill-muted">
                          {formatBackupReason(item.reason)}
                        </span>
                      </td>
                      <td>v{item.schemaVersion}</td>
                      <td className="mono-cell">{item.createdAtUtc}</td>
                      <td>{formatByteSize(item.sizeBytes)}</td>
                      <td>
                        {item.accountCount} acct, {item.fillCount} fills,{" "}
                        {item.tradeCount} trades, {item.tagCount} tags,{" "}
                        {item.noteCount} notes
                      </td>
                      <td>
                        <div className="inline-actions">
                          <button
                            type="button"
                            className="small-button"
                            onClick={() =>
                              onDownloadManagedBackup(item.backupId)
                            }
                            disabled={anyBusy}
                          >
                            Download
                          </button>
                          <button
                            type="button"
                            className="small-button"
                            onClick={() =>
                              onInspectManagedBackup(item.backupId)
                            }
                            disabled={anyBusy}
                          >
                            Inspect
                          </button>
                        </div>
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          )}
        </div>

        <div className="backup-card">
          <h3>Restore from Backup</h3>
          <p className="hint-text">
            Select a FillJournal SQLite backup file (max{" "}
            {formatByteSize(DEFAULT_MAX_BACKUP_BYTES)}). Integrity, application
            ID, and schema are checked read-only before an automatic backup of
            your current database is taken and the restore runs.
          </p>
          <div className="backup-file-row">
            <label htmlFor="backup-restore-file-input" className="field-label">
              Backup SQLite file
            </label>
            <input
              ref={fileInputRef}
              id="backup-restore-file-input"
              aria-label="Backup SQLite file"
              type="file"
              accept=".sqlite3,.sqlite,.db"
              onChange={handleFileChange}
              disabled={anyBusy}
            />
          </div>

          {backupInspection && (
            <div className="backup-inspection-box" aria-label="Backup inspection">
              <div className="section-header">
                <strong>Verified Backup Ready to Restore</strong>
                <span className="pill">
                  Schema v{backupInspection.schemaVersion}
                </span>
              </div>
              <dl className="status-list">
                <div>
                  <dt>Source</dt>
                  <dd className="mono-cell">{backupInspection.sourceLabel}</dd>
                </div>
                <div>
                  <dt>Size</dt>
                  <dd>{formatByteSize(backupInspection.sizeBytes)}</dd>
                </div>
                <div>
                  <dt>SHA-256</dt>
                  <dd className="mono-cell">
                    {backupInspection.sha256.slice(0, 16)}…
                  </dd>
                </div>
                <div>
                  <dt>Records</dt>
                  <dd>
                    {backupInspection.accountCount} accounts,{" "}
                    {backupInspection.instrumentCount} instruments,{" "}
                    {backupInspection.fillCount} fills,{" "}
                    {backupInspection.tradeCount} trades,{" "}
                    {backupInspection.tagCount} tags,{" "}
                    {backupInspection.noteCount} notes
                  </dd>
                </div>
              </dl>
              {backupInspection.willUpgradeSchema && (
                <p className="hint-text">
                  Older schema v{backupInspection.schemaVersion} will be
                  upgraded to v{backupInspection.currentSchemaVersion} on a
                  staged copy before replacing the current journal.
                </p>
              )}
              <div className="inline-actions">
                <button
                  type="button"
                  className="primary-button"
                  onClick={onConfirmRestore}
                  disabled={anyBusy}
                >
                  {restoreBusy
                    ? "Restoring..."
                    : "Restore Verified Backup"}
                </button>
                <button
                  type="button"
                  className="secondary-button"
                  onClick={onDiscardBackupInspection}
                  disabled={anyBusy}
                >
                  Discard
                </button>
              </div>
            </div>
          )}
        </div>

        <div className="backup-card">
          <h3>Safe CSV Export</h3>
          <p className="hint-text">
            Exports exact base-10 decimal text from Rust using active Trade Log
            filters and neutralizes spreadsheet formula prefixes (=, +, -, @,
            tab, CR, LF) so Excel and Calc never execute cells as formulas.
          </p>
          <div className="inline-actions">
            <label htmlFor="csv-export-dataset" className="field-label">
              Dataset
            </label>
            <select
              id="csv-export-dataset"
              aria-label="CSV export dataset"
              value={csvExportDataset}
              onChange={(event) =>
                onCsvExportDatasetChange(
                  event.target.value as CsvExportDataset,
                )
              }
              disabled={anyBusy}
            >
              <option value="trades">
                Trades (active Trade Log filters, with tags &amp; notes)
              </option>
              <option value="fills">
                Executions / Fills (active account, instrument &amp; date
                filters)
              </option>
            </select>
            <button
              type="button"
              className="secondary-button"
              onClick={onExportCsv}
              disabled={anyBusy}
            >
              {exportBusy ? "Exporting..." : "Export Safe CSV"}
            </button>
          </div>

          {lastCsvExport && (
            <div className="backup-inspection-box" aria-label="Last CSV export">
              <div className="section-header">
                <strong className="mono-cell">
                  {lastCsvExport.suggestedFileName}
                </strong>
                <button
                  type="button"
                  className="small-button"
                  onClick={onDownloadLastCsvExport}
                  disabled={anyBusy}
                >
                  Download Again
                </button>
              </div>
              <dl className="status-list">
                <div>
                  <dt>Rows</dt>
                  <dd>{lastCsvExport.rowCount}</dd>
                </div>
                <div>
                  <dt>Formula Cells Neutralized</dt>
                  <dd>{lastCsvExport.sanitizedCellCount}</dd>
                </div>
                <div>
                  <dt>Size</dt>
                  <dd>{formatByteSize(lastCsvExport.sizeBytes)}</dd>
                </div>
                <div>
                  <dt>SHA-256</dt>
                  <dd className="mono-cell">
                    {lastCsvExport.sha256.slice(0, 16)}…
                  </dd>
                </div>
              </dl>
            </div>
          )}
        </div>
      </div>
    </section>
  );
}
