import { ChangeEvent, DragEvent, useEffect, useMemo, useRef, useState } from "react";
import {
  AccountRecord,
  CsvFormatConfig,
  CsvInspectResult,
  DEFAULT_MAX_CSV_BYTES,
  DstResolutionChoice,
  ImportPreviewResult,
  InstrumentRecord,
  PreviewExecution,
  StoredImportMapping,
  decimalSign,
  formatByteSize,
  formatDuplicateStatus,
  formatExecutionOrigin,
  formatMonetaryAmount,
  formatRMultiple,
} from "../ipc";
import {
  createBuiltinStarterProfile,
  formatDelimiterDisplay,
  parseMappingProfileJson,
  stringifyMappingProfile,
} from "../csvMapping";
import { CsvColumnMappingEditor } from "./CsvColumnMappingEditor";

type PreviewFilterTab = "all" | "new" | "duplicates" | "errors";

export interface CsvImportSectionProps {
  accounts: AccountRecord[];
  instruments: InstrumentRecord[];
  importMappings: StoredImportMapping[];
  selectedMappingId: string;
  useInlineMappingJson: boolean;
  mappingJsonDraft: string;
  csvLabel: string;
  csvContent: string;
  csvRawBytesBase64: string | null;
  csvByteLength: number | null;
  csvHasInvalidUtf8: boolean;
  csvInspectResult: CsvInspectResult | null;
  csvInspectLoading: boolean;
  previewDefaultAccountId: string;
  previewDefaultContract: string;
  timezoneOverride: string;
  abbreviationResolutions: Record<string, string>;
  dstResolutions: Record<string, DstResolutionChoice>;
  csvPreview: ImportPreviewResult | null;
  loading: boolean;
  workspaceSwitching?: boolean;
  previewLoading: boolean;
  confirmLoading: boolean;
  csvFileLoading: boolean;
  undoingBatchId: string | null;
  onLoadImportMappings: () => void;
  onSelectMapping: (mappingId: string) => void;
  onToggleInlineMapping: (checked: boolean) => void;
  onMappingJsonChange: (nextJson: string) => void;
  onSaveCustomMapping: () => void;
  onDeleteCustomMapping: (mappingId: string) => void;
  onSelectDefaultAccount: (accountId: string) => void;
  onSelectDefaultContract: (contract: string) => void;
  onCsvFileChange: (event: ChangeEvent<HTMLInputElement>) => void;
  onCsvFileDropped: (file: File) => void;
  onClearCsv: () => void;
  onCsvContentChange: (content: string) => void;
  onInspectCsv: (csvFormat?: CsvFormatConfig) => void;
  onUnmapAccountToUseTarget: () => void;
  onTimezoneOverrideChange: (value: string) => void;
  onAbbreviationResolutionChange: (abbreviation: string, value: string) => void;
  onDstResolutionChange: (
    questionId: string,
    choice: DstResolutionChoice | "",
  ) => void;
  onRunPreview: () => void;
  onDiscardPreview: () => void;
  onConfirmImport: () => void;
}

function pnlToneClass(value: string): string {
  const sign = decimalSign(value);
  if (sign === "positive") {
    return "value-positive";
  }
  if (sign === "negative") {
    return "value-negative";
  }
  return "value-neutral";
}

function duplicatePillClass(exec: PreviewExecution): string {
  if (exec.duplicateStatus.state === "new") {
    return "pill pill-long";
  }
  if (exec.duplicateStatus.state === "existingInDatabase") {
    return "pill pill-muted";
  }
  return "pill pill-warning-badge";
}

export function CsvImportSection({
  accounts,
  instruments,
  importMappings,
  selectedMappingId,
  useInlineMappingJson,
  mappingJsonDraft,
  csvLabel,
  csvContent,
  csvRawBytesBase64,
  csvByteLength,
  csvHasInvalidUtf8,
  csvInspectResult,
  csvInspectLoading,
  previewDefaultAccountId,
  previewDefaultContract,
  timezoneOverride,
  abbreviationResolutions,
  dstResolutions,
  csvPreview,
  loading,
  workspaceSwitching = false,
  previewLoading,
  confirmLoading,
  csvFileLoading,
  undoingBatchId,
  onLoadImportMappings,
  onSelectMapping,
  onToggleInlineMapping,
  onMappingJsonChange,
  onSaveCustomMapping,
  onDeleteCustomMapping,
  onSelectDefaultAccount,
  onSelectDefaultContract,
  onCsvFileChange,
  onCsvFileDropped,
  onClearCsv,
  onCsvContentChange,
  onInspectCsv,
  onUnmapAccountToUseTarget,
  onTimezoneOverrideChange,
  onAbbreviationResolutionChange,
  onDstResolutionChange,
  onRunPreview,
  onDiscardPreview,
  onConfirmImport,
}: CsvImportSectionProps) {
  const [dragActive, setDragActive] = useState(false);
  const [previewFilterTab, setPreviewFilterTab] =
    useState<PreviewFilterTab>("all");
  const fileInputRef = useRef<HTMLInputElement | null>(null);
  const dragDepthRef = useRef(0);

  useEffect(() => {
    setPreviewFilterTab("all");
  }, [csvPreview]);

  // Prevent accidental WebView2 navigation when a user drags or drops a file
  // outside the CSV import dropzone (HTML5 drop is enabled via dragDropEnabled: false).
  useEffect(() => {
    const preventWindowDragOver = (event: globalThis.DragEvent) => {
      event.preventDefault();
      if (event.dataTransfer) {
        event.dataTransfer.dropEffect = "none";
      }
    };
    const preventWindowDrop = (event: globalThis.DragEvent) => {
      event.preventDefault();
    };
    window.addEventListener("dragover", preventWindowDragOver);
    window.addEventListener("drop", preventWindowDrop);
    return () => {
      window.removeEventListener("dragover", preventWindowDragOver);
      window.removeEventListener("drop", preventWindowDrop);
    };
  }, []);

  const mutating =
    confirmLoading || undoingBatchId !== null || workspaceSwitching;
  const busy = loading || previewLoading || mutating;
  const hasCsvSource = Boolean(csvContent || csvRawBytesBase64);
  const selectedMappingRecord = importMappings.find(
    (m) => m.mappingId === selectedMappingId,
  );
  const activeProfile = useMemo(
    () =>
      parseMappingProfileJson(
        useInlineMappingJson
          ? mappingJsonDraft
          : (selectedMappingRecord?.mappingJson ??
            stringifyMappingProfile(
              createBuiltinStarterProfile(selectedMappingId),
            )),
      ).profile,
    [
      useInlineMappingJson,
      mappingJsonDraft,
      selectedMappingRecord?.mappingJson,
      selectedMappingId,
    ],
  );

  const canConfirm = Boolean(
    csvPreview &&
      !busy &&
      !csvFileLoading &&
      csvPreview.readyToImport &&
      csvPreview.databaseStateFingerprint &&
      csvPreview.sourceSha256 &&
      csvPreview.decisionFingerprint,
  );

  function handleDragEnter(event: DragEvent<HTMLDivElement>) {
    event.preventDefault();
    event.stopPropagation();
    if (mutating) {
      return;
    }
    dragDepthRef.current += 1;
    setDragActive(true);
  }

  function handleDragOver(event: DragEvent<HTMLDivElement>) {
    event.preventDefault();
    event.stopPropagation();
    if (event.dataTransfer) {
      event.dataTransfer.dropEffect = mutating ? "none" : "copy";
    }
    if (!mutating && !dragActive) {
      setDragActive(true);
    }
  }

  function handleDragLeave(event: DragEvent<HTMLDivElement>) {
    event.preventDefault();
    event.stopPropagation();
    dragDepthRef.current = Math.max(0, dragDepthRef.current - 1);
    if (dragDepthRef.current === 0) {
      setDragActive(false);
    }
  }

  function handleDrop(event: DragEvent<HTMLDivElement>) {
    event.preventDefault();
    event.stopPropagation();
    dragDepthRef.current = 0;
    setDragActive(false);
    if (mutating) {
      return;
    }
    const file = event.dataTransfer?.files?.[0];
    if (file) {
      onCsvFileDropped(file);
    }
  }

  const allPreviewIssues = csvPreview
    ? csvPreview.rows.flatMap((row) => row.issues)
    : [];
  const allPreviewExecutions = csvPreview
    ? csvPreview.rows.flatMap((row) => row.executions)
    : [];
  const filteredExecutions = allPreviewExecutions.filter((exec) => {
    if (previewFilterTab === "new") {
      return exec.duplicateStatus.state === "new";
    }
    if (previewFilterTab === "duplicates") {
      return exec.duplicateStatus.state !== "new";
    }
    if (previewFilterTab === "errors") {
      return false;
    }
    return true;
  });

  const showErrorsTable =
    allPreviewIssues.length > 0 &&
    (previewFilterTab === "all" || previewFilterTab === "errors");
  const showExecutionsTable =
    allPreviewExecutions.length > 0 && previewFilterTab !== "errors";

  const step1Done = hasCsvSource;
  const step2Done = Boolean(
    useInlineMappingJson ? mappingJsonDraft.trim() : selectedMappingId,
  );
  const step3Done = Boolean(csvPreview);
  const step4Ready = Boolean(csvPreview?.readyToImport);

  const blockingReasons: string[] = [];
  if (csvPreview && !csvPreview.readyToImport) {
    if (csvPreview.summary.pendingQuestionCount > 0) {
      blockingReasons.push(
        `${csvPreview.summary.pendingQuestionCount} timezone/DST question(s) need answers`,
      );
    }
    if (csvPreview.summary.invalidRows > 0) {
      blockingReasons.push(
        `${csvPreview.summary.invalidRows} invalid row(s) must be fixed`,
      );
    }
    if (csvPreview.summary.missingAccounts.length > 0) {
      blockingReasons.push(
        `missing account(s): ${csvPreview.summary.missingAccounts.join(", ")}`,
      );
    }
    if (csvPreview.summary.missingInstruments.length > 0) {
      blockingReasons.push(
        `missing instrument(s): ${csvPreview.summary.missingInstruments.join(", ")}`,
      );
    }
    if (csvPreview.simulation.state === "failed") {
      blockingReasons.push("calculation simulation failed");
    }
    if (
      csvPreview.summary.newExecutions === 0 &&
      blockingReasons.length === 0
    ) {
      blockingReasons.push(
        "no new executions to import (all rows are already imported or duplicates)",
      );
    }
  }

  return (
    <section
      id="csv-import"
      aria-label="CSV import preview"
      className="panel panel-section"
    >
      <div className="section-header">
        <div>
          <h2>CSV Import</h2>
          <p className="muted-line">
            Select a synthetic CSV, choose target account and column mapping,
            review the strictly read-only preview, then confirm to commit
            atomically in Rust.
          </p>
        </div>
        <div className="item-actions">
          <button
            type="button"
            className="small-button"
            onClick={onLoadImportMappings}
            disabled={busy}
          >
            Load Mappings
          </button>
        </div>
      </div>

      <ol className="import-stepper" aria-label="CSV import steps">
        <li className={`import-step${step1Done ? " is-complete" : " is-active"}`}>
          <span className="step-num">1</span>
          <span>File &amp; Target Account</span>
        </li>
        <li
          className={`import-step${
            step1Done && step2Done
              ? " is-complete"
              : step1Done
                ? " is-active"
                : ""
          }`}
        >
          <span className="step-num">2</span>
          <span>Column Mapping</span>
        </li>
        <li
          className={`import-step${
            step3Done
              ? step4Ready
                ? " is-complete"
                : " is-warning"
              : step1Done && step2Done
                ? " is-active"
                : ""
          }`}
        >
          <span className="step-num">3</span>
          <span>Read-Only Preview</span>
        </li>
        <li className={`import-step${step4Ready ? " is-active" : ""}`}>
          <span className="step-num">4</span>
          <span>Confirm Import</span>
        </li>
      </ol>

      <div
        className={`csv-dropzone${dragActive ? " is-drag-active" : ""}`}
        onDragEnter={handleDragEnter}
        onDragOver={handleDragOver}
        onDragLeave={handleDragLeave}
        onDrop={handleDrop}
      >
        <div className="csv-dropzone-copy">
          <strong>Select or drop a synthetic CSV file</strong>
          <span className="muted-line">
            File bytes are read in memory and validated by Rust (max{" "}
            {formatByteSize(DEFAULT_MAX_CSV_BYTES)}). Arbitrary filesystem paths
            are never sent over IPC.
          </span>
          {hasCsvSource && (
            <div className="csv-source-badges">
              <span className="pill">{csvLabel}</span>
              {csvByteLength !== null && (
                <span className="pill pill-muted">
                  {formatByteSize(csvByteLength)}
                </span>
              )}
              {csvHasInvalidUtf8 ? (
                <span className="pill pill-warning-badge">
                  Raw bytes preserved (invalid UTF-8)
                </span>
              ) : (
                <span className="pill pill-muted">UTF-8</span>
              )}
            </div>
          )}
        </div>
        <div className="csv-dropzone-actions">
          <label className="field-group csv-file-label">
            <span>Load Synthetic CSV File</span>
            <input
              ref={fileInputRef}
              aria-label="CSV File"
              type="file"
              accept=".csv,text/csv"
              onChange={onCsvFileChange}
              disabled={mutating}
            />
          </label>
          <div className="item-actions">
            <button
              type="button"
              className="small-button"
              onClick={() => onInspectCsv(activeProfile?.csv)}
              disabled={
                busy || csvFileLoading || csvInspectLoading || !hasCsvSource
              }
            >
              {csvInspectLoading ? "Inspecting..." : "Inspect CSV Columns"}
            </button>
            {hasCsvSource && (
              <button
                type="button"
                className="small-button"
                onClick={() => {
                  if (fileInputRef.current) {
                    fileInputRef.current.value = "";
                  }
                  onClearCsv();
                }}
                disabled={busy || csvFileLoading}
              >
                Clear CSV
              </button>
            )}
          </div>
        </div>
      </div>

      <div className="preview-controls">
        <label className="field-group">
          <span>Target Account (Optional Fallback)</span>
          <select
            aria-label="Preview Default Account"
            value={previewDefaultAccountId}
            onChange={(event) => onSelectDefaultAccount(event.target.value)}
            disabled={mutating}
          >
            <option value="">Use CSV account column</option>
            {accounts.map((account) => (
              <option key={account.accountId} value={account.accountId}>
                {account.accountId} ({account.accountKind},{" "}
                {account.baseCurrency}
                {account.isArchived ? ", archived" : ""})
              </option>
            ))}
          </select>
          <span className="field-hint">
            Applied when the CSV omits an account column or leaves cells blank.
          </span>
        </label>

        <label className="field-group">
          <span>Default Contract (Optional Fallback)</span>
          <select
            aria-label="Preview Default Contract"
            value={previewDefaultContract}
            onChange={(event) => onSelectDefaultContract(event.target.value)}
            disabled={mutating}
          >
            <option value="">Use CSV contract column</option>
            {instruments.map((inst) => (
              <option key={inst.symbol} value={inst.symbol}>
                {inst.symbol} ({inst.currency})
              </option>
            ))}
          </select>
          <span className="field-hint">
            Applied when the CSV omits a contract/symbol column.
          </span>
        </label>

        <label className="field-group">
          <span>Declarative JSON Mapping</span>
          <select
            aria-label="Import Mapping"
            value={selectedMappingId}
            onChange={(event) => onSelectMapping(event.target.value)}
            disabled={useInlineMappingJson || mutating}
          >
            {importMappings.length === 0 ? (
              <>
                <option value="generic-executions-iso">
                  generic-executions-iso
                </option>
                <option value="generic-executions-eu">
                  generic-executions-eu
                </option>
                <option value="generic-completed-trades">
                  generic-completed-trades
                </option>
              </>
            ) : (
              importMappings.map((mapping) => (
                <option key={mapping.mappingId} value={mapping.mappingId}>
                  {mapping.name} ({mapping.isBuiltIn ? "built-in" : "saved"})
                </option>
              ))
            )}
          </select>
          {activeProfile && !useInlineMappingJson && (
            <span className="field-hint">
              {activeProfile.rowMode === "execution"
                ? "Execution rows"
                : "Completed trades"}{" "}
              · {formatDelimiterDisplay(activeProfile.csv.delimiter)} · Decimal{" "}
              <code>{activeProfile.numberFormat.decimalSeparator}</code>
            </span>
          )}
        </label>
      </div>

      <div className="mapping-toggle-row">
        <div className="item-actions">
          <label className="checkbox-label">
            <input
              type="checkbox"
              checked={useInlineMappingJson}
              onChange={(event) => onToggleInlineMapping(event.target.checked)}
              disabled={mutating}
            />
            Edit / preview inline JSON mapping
          </label>
          <button
            type="button"
            className="small-button"
            onClick={() => onToggleInlineMapping(!useInlineMappingJson)}
            disabled={mutating}
          >
            {useInlineMappingJson
              ? "Close Column Mapper"
              : "Customize Column Mapping"}
          </button>
        </div>
        {selectedMappingRecord && !selectedMappingRecord.isBuiltIn && (
          <button
            type="button"
            className="small-button small-button-danger"
            onClick={() =>
              onDeleteCustomMapping(selectedMappingRecord.mappingId)
            }
            disabled={busy}
          >
            Delete Saved Mapping
          </button>
        )}
      </div>

      {useInlineMappingJson && (
        <CsvColumnMappingEditor
          mappingJsonDraft={mappingJsonDraft}
          selectedMappingId={selectedMappingId}
          savedMappingIds={importMappings.map((m) => m.mappingId)}
          inspectResult={csvInspectResult}
          inspectLoading={csvInspectLoading}
          hasCsvSource={hasCsvSource}
          disabled={busy}
          defaultAccountId={previewDefaultAccountId}
          onMappingJsonChange={onMappingJsonChange}
          onSaveMapping={onSaveCustomMapping}
          onInspectWithFormat={(csvFormat) => onInspectCsv(csvFormat)}
        />
      )}

      {!useInlineMappingJson && csvInspectResult && (
        <div className="inspect-card" aria-label="Detected CSV columns">
          <div className="inspect-card-header">
            <strong>
              Detected Columns ({csvInspectResult.columnCount}):{" "}
              {csvInspectResult.hasHeader
                ? csvInspectResult.headers.join(", ")
                : `${csvInspectResult.columnCount} positional column(s)`}
            </strong>
            <button
              type="button"
              className="small-button"
              onClick={() => onToggleInlineMapping(true)}
              disabled={busy}
            >
              Map These Columns
            </button>
          </div>
          {csvInspectResult.detectedDelimiterHint && (
            <p className="warning-banner" role="status">
              Only 1 column was detected with{" "}
              {formatDelimiterDisplay(csvInspectResult.delimiter)}. Open
              Customize Column Mapping to switch to{" "}
              {formatDelimiterDisplay(csvInspectResult.detectedDelimiterHint)}.
            </p>
          )}
        </div>
      )}

      <label className="field-group">
        <span>CSV Content ({csvLabel})</span>
        {csvHasInvalidUtf8 && (
          <p className="warning-banner" role="status">
            Selected file contains invalid UTF-8 bytes. Raw bytes are preserved
            for Rust line-level encoding validation without replacing
            characters.
          </p>
        )}
        <textarea
          aria-label="CSV Content"
          rows={5}
          placeholder="Paste synthetic CSV rows or select a local CSV file above..."
          value={csvContent}
          onChange={(event) => onCsvContentChange(event.target.value)}
        />
      </label>

      <div className="actions">
        <button
          type="button"
          className="primary-button"
          onClick={onRunPreview}
          disabled={busy || csvFileLoading || !hasCsvSource}
        >
          {csvFileLoading
            ? "Loading CSV..."
            : previewLoading
              ? "Previewing..."
              : "Preview CSV Import"}
        </button>
        {csvPreview && (
          <>
            <button
              type="button"
              className="secondary-button"
              onClick={onConfirmImport}
              disabled={!canConfirm}
            >
              {confirmLoading ? "Importing..." : "Confirm Import"}
            </button>
            <button
              type="button"
              className="small-button"
              onClick={onDiscardPreview}
              disabled={busy || csvFileLoading}
            >
              Discard Preview
            </button>
          </>
        )}
      </div>

      {csvPreview && (
        <div
          className="preview-results"
          role="region"
          aria-label="CSV import preview results"
        >
          <div className="preview-readonly-banner">
            <div>
              <span
                className={`pill ${
                  csvPreview.readyToImport
                    ? "pill-long"
                    : csvPreview.summary.newExecutions === 0 &&
                        csvPreview.summary.invalidRows === 0 &&
                        csvPreview.summary.pendingQuestionCount === 0
                      ? "pill-muted"
                      : "pill-warning-badge"
                }`}
              >
                {csvPreview.readyToImport
                  ? "Ready to confirm (read-only preview)"
                  : csvPreview.summary.newExecutions === 0 &&
                      csvPreview.summary.invalidRows === 0 &&
                      csvPreview.summary.pendingQuestionCount === 0
                    ? "No new executions (already imported)"
                    : "Action required"}
              </span>{" "}
              <span className="muted-line">
                Read-only SQLite snapshot — no rows have been written yet.
              </span>
            </div>
            <span className="muted-line mono-cell">
              Mapping: {csvPreview.mappingName} ({csvPreview.rowMode})
            </span>
          </div>

          <div className="summary-grid">
            <div className="summary-card">
              <strong>Preview Status</strong>
              <div>
                {csvPreview.readyToImport
                  ? "Ready to confirm"
                  : blockingReasons[0] ?? "Action required"}
              </div>
              <div className="muted-line mono-cell">
                Size: {csvPreview.fileSizeBytes} / {csvPreview.maxFileBytes}{" "}
                bytes
              </div>
            </div>
            <div className="summary-card">
              <strong>Rows</strong>
              <div className="mono-cell">
                Total: {csvPreview.summary.totalDataRows}
              </div>
              <div className="mono-cell">
                New: {csvPreview.summary.newRows} | Duplicate:{" "}
                {csvPreview.summary.duplicateRows}
                {csvPreview.summary.partialDuplicateRows > 0
                  ? ` | Partial dup: ${csvPreview.summary.partialDuplicateRows}`
                  : ""}{" "}
                | Invalid: {csvPreview.summary.invalidRows}
              </div>
              <div className="mono-cell">
                Needs input: {csvPreview.summary.needsUserInputRows}
              </div>
            </div>
            <div className="summary-card">
              <strong>Executions</strong>
              <div className="mono-cell">
                New: {csvPreview.summary.newExecutions}
              </div>
              <div className="mono-cell">
                DB duplicates:{" "}
                {csvPreview.summary.duplicateInDatabaseExecutions}
              </div>
              <div className="mono-cell">
                In-file duplicates:{" "}
                {csvPreview.summary.duplicateInFileExecutions}
              </div>
            </div>
          </div>

          {csvPreview.warnings.length > 0 && (
            <div
              role="status"
              aria-label="Preview warnings"
              className="panel panel-warning detail-callout"
            >
              <h3>Preview Warnings</h3>
              <ul className="compact-list">
                {csvPreview.warnings.map((warning, idx) => (
                  <li key={`${idx}-${warning}`}>{warning}</li>
                ))}
              </ul>
            </div>
          )}

          {csvPreview.questions.length > 0 && (
            <div
              role="region"
              aria-label="Timezone and DST questions"
              className="panel panel-warning"
            >
              <h3>User Confirmation Required (Timezone / DST)</h3>
              {csvPreview.questions.map((question) => {
                if (question.kind === "missingTimezone") {
                  const matchesPreset = question.suggestedTimezones.some(
                    (cand) => cand.value === timezoneOverride,
                  );
                  return (
                    <div key={question.questionId} className="question-item">
                      <p>{question.prompt}</p>
                      <p className="muted-line">
                        Lines: {question.affectedLineNumbers.join(", ")}
                        {question.sampleValues.length > 0 &&
                          ` · Samples: ${question.sampleValues.join(", ")}`}
                      </p>
                      <div className="timezone-answer-controls">
                        <select
                          aria-label="Missing timezone selection"
                          value={matchesPreset ? timezoneOverride : ""}
                          onChange={(event) =>
                            onTimezoneOverrideChange(event.target.value)
                          }
                        >
                          <option value="">
                            {timezoneOverride && !matchesPreset
                              ? `Custom (${timezoneOverride})`
                              : "Select common IANA timezone..."}
                          </option>
                          {question.suggestedTimezones.map((cand) => (
                            <option key={cand.value} value={cand.value}>
                              {cand.label}
                            </option>
                          ))}
                        </select>
                        <input
                          type="text"
                          aria-label="Custom timezone or UTC offset"
                          placeholder="Or enter any IANA timezone / UTC offset (e.g. Asia/Kolkata or +05:30)"
                          value={timezoneOverride}
                          onChange={(event) =>
                            onTimezoneOverrideChange(event.target.value)
                          }
                        />
                      </div>
                    </div>
                  );
                }
                if (question.kind === "ambiguousTimezoneAbbreviation") {
                  const currentAbbrevVal =
                    abbreviationResolutions[question.abbreviation] ?? "";
                  const matchesCandidate = question.candidates.some(
                    (cand) => cand.value === currentAbbrevVal,
                  );
                  return (
                    <div key={question.questionId} className="question-item">
                      <p>{question.prompt}</p>
                      <p className="muted-line">
                        Lines: {question.affectedLineNumbers.join(", ")}
                        {question.sampleValues.length > 0 &&
                          ` · Samples: ${question.sampleValues.join(", ")}`}
                      </p>
                      <div className="timezone-answer-controls">
                        <select
                          aria-label={`Resolve timezone ${question.abbreviation}`}
                          value={matchesCandidate ? currentAbbrevVal : ""}
                          onChange={(event) =>
                            onAbbreviationResolutionChange(
                              question.abbreviation,
                              event.target.value,
                            )
                          }
                        >
                          <option value="">
                            {currentAbbrevVal && !matchesCandidate
                              ? `Custom (${currentAbbrevVal})`
                              : `Select timezone for ${question.abbreviation}...`}
                          </option>
                          {question.candidates.map((cand) => (
                            <option key={cand.value} value={cand.value}>
                              {cand.label}
                            </option>
                          ))}
                        </select>
                        <input
                          type="text"
                          aria-label={`Custom timezone for ${question.abbreviation}`}
                          placeholder="Or enter IANA timezone / UTC offset (e.g. Asia/Kolkata or +05:30)"
                          value={currentAbbrevVal}
                          onChange={(event) =>
                            onAbbreviationResolutionChange(
                              question.abbreviation,
                              event.target.value,
                            )
                          }
                        />
                      </div>
                    </div>
                  );
                }
                return (
                  <div key={question.questionId} className="question-item">
                    <p>{question.prompt}</p>
                    <p className="muted-line mono-cell">
                      Line {question.lineNumber} ({question.field}):{" "}
                      {question.rawValue} · {question.timezone}
                    </p>
                    <select
                      aria-label={`Resolve DST line ${question.lineNumber}`}
                      value={dstResolutions[question.questionId] ?? ""}
                      onChange={(event) =>
                        onDstResolutionChange(
                          question.questionId,
                          event.target.value as DstResolutionChoice | "",
                        )
                      }
                    >
                      <option value="">Select DST resolution...</option>
                      {question.options.map((opt) => (
                        <option key={opt.choice} value={opt.choice}>
                          {opt.label}
                        </option>
                      ))}
                    </select>
                  </div>
                );
              })}
              <div className="actions">
                <button
                  type="button"
                  className="secondary-button"
                  onClick={onRunPreview}
                  disabled={loading || previewLoading}
                >
                  Apply Answers &amp; Re-Preview
                </button>
              </div>
            </div>
          )}

          {csvPreview.accountSummaries.length > 0 && (
            <div className="summary-grid" aria-label="Per-account import preview">
              {csvPreview.accountSummaries.map((acc) => (
                <div key={acc.accountId} className="summary-card">
                  <div>
                    <span className="pill pill-account">{acc.accountId}</span>{" "}
                    {!acc.existsInDatabase && (
                      <span className="pill pill-warning-badge">
                        (new account needed)
                      </span>
                    )}
                  </div>
                  <div className="mono-cell">
                    New executions: {acc.newExecutions}
                  </div>
                  <div className="mono-cell">
                    DB duplicates: {acc.duplicateInDatabaseExecutions}
                  </div>
                  <div className="mono-cell">
                    File duplicates: {acc.duplicateInFileExecutions}
                  </div>
                  {acc.contracts.length > 0 && (
                    <div className="muted-line mono-cell">
                      Contracts: {acc.contracts.join(", ")}
                    </div>
                  )}
                </div>
              ))}
            </div>
          )}

          {(csvPreview.summary.missingAccounts.length > 0 ||
            csvPreview.summary.missingInstruments.length > 0) && (
            <div role="status" className="panel panel-warning detail-callout">
              <h3>Missing Prerequisites</h3>
              {csvPreview.summary.missingAccounts.length > 0 && (
                <p>
                  Missing accounts:{" "}
                  <strong>
                    {csvPreview.summary.missingAccounts.join(", ")}
                  </strong>{" "}
                  — create them under <a href="#accounts">Accounts</a>
                  {previewDefaultAccountId && (
                    <>
                      {" "}
                      or{" "}
                      <button
                        type="button"
                        className="small-button"
                        onClick={onUnmapAccountToUseTarget}
                        disabled={busy}
                      >
                        Route All Rows to {previewDefaultAccountId}
                      </button>
                    </>
                  )}
                  .
                </p>
              )}
              {csvPreview.summary.missingInstruments.length > 0 && (
                <p>
                  Missing instruments:{" "}
                  <strong>
                    {csvPreview.summary.missingInstruments.join(", ")}
                  </strong>{" "}
                  — register them under <a href="#instruments">Instruments</a>{" "}
                  before confirming.
                </p>
              )}
            </div>
          )}

          {(allPreviewIssues.length > 0 || allPreviewExecutions.length > 0) && (
            <div
              className="preview-filter-bar"
              role="tablist"
              aria-label="Filter preview items"
            >
              <button
                type="button"
                role="tab"
                aria-selected={previewFilterTab === "all"}
                className={`account-filter-pill${
                  previewFilterTab === "all" ? " is-active" : ""
                }`}
                onClick={() => setPreviewFilterTab("all")}
              >
                All ({csvPreview.summary.totalDataRows} rows)
              </button>
              <button
                type="button"
                role="tab"
                aria-selected={previewFilterTab === "new"}
                className={`account-filter-pill${
                  previewFilterTab === "new" ? " is-active" : ""
                }`}
                onClick={() => setPreviewFilterTab("new")}
              >
                New ({csvPreview.summary.newExecutions})
              </button>
              <button
                type="button"
                role="tab"
                aria-selected={previewFilterTab === "duplicates"}
                className={`account-filter-pill${
                  previewFilterTab === "duplicates" ? " is-active" : ""
                }`}
                onClick={() => setPreviewFilterTab("duplicates")}
              >
                Duplicates (DB: {csvPreview.summary.duplicateInDatabaseExecutions}
                , File: {csvPreview.summary.duplicateInFileExecutions})
              </button>
              <button
                type="button"
                role="tab"
                aria-selected={previewFilterTab === "errors"}
                className={`account-filter-pill${
                  previewFilterTab === "errors" ? " is-active" : ""
                }`}
                onClick={() => setPreviewFilterTab("errors")}
              >
                Errors ({csvPreview.summary.invalidRows})
              </button>
            </div>
          )}

          {showErrorsTable && (
            <div className="preview-table-block">
              <h3>Invalid Rows</h3>
              <div className="table-scroll">
                <table
                  className="trades-table"
                  aria-label="Preview invalid rows"
                >
                  <thead>
                    <tr>
                      <th>Line</th>
                      <th>Field</th>
                      <th>Raw Value</th>
                      <th>Error</th>
                    </tr>
                  </thead>
                  <tbody>
                    {allPreviewIssues.map((issue, idx) => (
                      <tr key={`${issue.lineNumber}-${issue.field}-${idx}`}>
                        <td className="mono-cell">Line {issue.lineNumber}</td>
                        <td className="mono-cell">{issue.field}</td>
                        <td className="mono-cell">{issue.rawValue ?? "—"}</td>
                        <td className="value-negative">{issue.message}</td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            </div>
          )}

          {previewFilterTab === "errors" && allPreviewIssues.length === 0 && (
            <p className="empty-state">No invalid rows in this CSV preview.</p>
          )}

          {showExecutionsTable && (
            <div className="preview-table-block">
              <h3>Preview Executions</h3>
              {filteredExecutions.length === 0 ? (
                <p className="empty-state">
                  No preview executions match this filter.
                </p>
              ) : (
                <div className="table-scroll">
                  <table
                    className="trades-table"
                    aria-label="Preview executions"
                  >
                    <thead>
                      <tr>
                        <th>Line</th>
                        <th>Origin</th>
                        <th>Account</th>
                        <th>Contract</th>
                        <th>Fill ID</th>
                        <th>UTC Timestamp</th>
                        <th>Side</th>
                        <th className="num-col">Qty</th>
                        <th className="num-col">Price</th>
                        <th className="num-col">Commission</th>
                        <th className="num-col">Fee</th>
                        <th>Status</th>
                      </tr>
                    </thead>
                    <tbody>
                      {filteredExecutions.map((exec) => (
                        <tr
                          key={`${exec.sourceLineNumber}-${exec.accountId}-${exec.contract}-${exec.fillId}-${exec.origin}`}
                        >
                          <td className="mono-cell">
                            Line {exec.sourceLineNumber}
                          </td>
                          <td>{formatExecutionOrigin(exec.origin)}</td>
                          <td>
                            <span className="pill pill-account">
                              {exec.accountId}
                            </span>
                          </td>
                          <td className="mono-cell">
                            <strong>{exec.contract}</strong>
                          </td>
                          <td className="mono-cell">{exec.fillId}</td>
                          <td className="mono-cell">{exec.timestampUtc}</td>
                          <td>
                            <span
                              className={`pill ${
                                exec.side === "buy" ? "pill-long" : "pill-short"
                              }`}
                            >
                              {exec.side}
                            </span>
                          </td>
                          <td className="num-col mono-cell">{exec.quantity}</td>
                          <td className="num-col mono-cell">{exec.price}</td>
                          <td
                            className={`num-col mono-cell ${
                              exec.commission === null ? "value-unknown" : ""
                            }`}
                          >
                            {exec.commission ?? "Unknown"}
                          </td>
                          <td
                            className={`num-col mono-cell ${
                              exec.fee === null ? "value-unknown" : ""
                            }`}
                          >
                            {exec.fee ?? "Unknown"}
                          </td>
                          <td>
                            <span className={duplicatePillClass(exec)}>
                              {formatDuplicateStatus(exec.duplicateStatus)}
                            </span>
                          </td>
                        </tr>
                      ))}
                    </tbody>
                  </table>
                </div>
              )}
            </div>
          )}

          {csvPreview.simulation.state === "failed" && (
            <div role="status" className="panel panel-warning detail-callout">
              <h3>Simulation Blocked</h3>
              <p>{csvPreview.simulation.error}</p>
            </div>
          )}

          {csvPreview.simulation.state === "skipped" &&
            csvPreview.summary.newExecutions > 0 && (
              <div role="status" className="panel panel-warning detail-callout">
                <h3>Simulation Skipped</h3>
                <p>{csvPreview.simulation.reason}</p>
              </div>
            )}

          {csvPreview.simulation.state === "calculated" && (
            <div className="preview-table-block">
              <h3>
                Simulated Post-Import Impact (filljournal-calc ·{" "}
                {csvPreview.simulation.existingFillCount} existing +{" "}
                {csvPreview.simulation.newFillCount} new fill(s))
              </h3>
              <div className="summary-grid">
                {csvPreview.simulation.output.accountCurrencySummaries.map(
                  (simSummary) => (
                    <div
                      key={`${simSummary.accountId}:${simSummary.currency}`}
                      className="summary-card"
                    >
                      <strong>
                        {simSummary.accountId} ({simSummary.currency})
                      </strong>
                      <div className="metric-row">
                        <span>Gross</span>
                        <span
                          className={`mono-cell ${pnlToneClass(simSummary.realizedGrossPnl)}`}
                        >
                          {simSummary.realizedGrossPnl} {simSummary.currency}
                        </span>
                      </div>
                      <div className="metric-row">
                        <span>Realized Cost</span>
                        <span
                          className={`mono-cell ${
                            simSummary.realizedCost.state === "unknown"
                              ? "value-unknown"
                              : ""
                          }`}
                        >
                          {formatMonetaryAmount(
                            simSummary.realizedCost,
                            simSummary.currency,
                          )}
                        </span>
                      </div>
                      <div className="metric-row">
                        <span>Net</span>
                        <span
                          className={`mono-cell ${
                            simSummary.realizedNetPnl.state === "known"
                              ? pnlToneClass(simSummary.realizedNetPnl.value)
                              : "value-unknown"
                          }`}
                        >
                          {formatMonetaryAmount(
                            simSummary.realizedNetPnl,
                            simSummary.currency,
                          )}
                        </span>
                      </div>
                      <div className="metric-row">
                        <span>Total R</span>
                        <span className="mono-cell">
                          {formatRMultiple(simSummary.totalR)}
                        </span>
                      </div>
                      <div className="muted-line mono-cell">
                        Trades: {simSummary.closedTradeCount} closed,{" "}
                        {simSummary.openTradeCount} open
                      </div>
                    </div>
                  ),
                )}
              </div>
            </div>
          )}

          <div className="confirm-bar" aria-label="Import confirmation bar">
            <div>
              {csvPreview.readyToImport ? (
                <span>
                  Ready to atomically import{" "}
                  <strong>{csvPreview.summary.newExecutions}</strong> new
                  execution(s) and recalculate affected accounts in Rust.
                </span>
              ) : (
                <span className="muted-line">
                  Confirmation disabled: {blockingReasons.join("; ")}.
                </span>
              )}
            </div>
            <div className="item-actions">
              <button
                type="button"
                className="small-button"
                onClick={onDiscardPreview}
                disabled={busy || csvFileLoading}
              >
                Cancel Unconfirmed Import
              </button>
              <button
                type="button"
                className="primary-button"
                onClick={onConfirmImport}
                disabled={!canConfirm}
              >
                {confirmLoading ? "Importing..." : "Confirm & Commit Import"}
              </button>
            </div>
          </div>
        </div>
      )}
    </section>
  );
}
