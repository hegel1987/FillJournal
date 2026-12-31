import { ChangeEvent, FormEvent, useRef, useState } from "react";
import {
  AccountKind,
  AccountRecord,
  AppStatus,
  CalculationOutput,
  CsvImportPreviewRequest,
  DEFAULT_MAX_CSV_BYTES,
  DstResolutionChoice,
  ImportBatchRecord,
  ImportPreviewResult,
  JournalInfo,
  StoredImportMapping,
  confirmCsvImport,
  createAccount,
  deleteAccount,
  deleteImportMapping,
  fetchAppStatus,
  formatCents,
  formatDuplicateStatus,
  formatExecutionOrigin,
  formatIpcError,
  formatMonetaryAmount,
  formatRMultiple,
  getJournalInfo,
  listAccounts,
  listImportBatches,
  listImportMappings,
  previewCsvImport,
  recalculateTrades,
  saveImportMapping,
  setAccountArchived,
  undoImportBatch,
} from "./ipc";

const ACCOUNT_KINDS: AccountKind[] = ["demo", "paper", "sim", "live", "other"];

function bytesToBase64(bytes: Uint8Array): string {
  const chunkSize = 0x8000;
  let binary = "";
  for (let offset = 0; offset < bytes.length; offset += chunkSize) {
    const chunk = bytes.subarray(offset, offset + chunkSize);
    binary += String.fromCharCode(...chunk);
  }
  return btoa(binary);
}

async function readFileBytes(file: File): Promise<Uint8Array> {
  if (typeof file.arrayBuffer === "function") {
    return new Uint8Array(await file.arrayBuffer());
  }
  return new Promise<Uint8Array>((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => {
      if (reader.result instanceof ArrayBuffer) {
        resolve(new Uint8Array(reader.result));
      } else {
        reject(new Error("failed to read CSV file bytes"));
      }
    };
    reader.onerror = () => {
      reject(reader.error ?? new Error("failed to read CSV file bytes"));
    };
    reader.readAsArrayBuffer(file);
  });
}

export default function App() {
  const [status, setStatus] = useState<AppStatus | null>(null);
  const [journalInfo, setJournalInfo] = useState<JournalInfo | null>(null);
  const [accounts, setAccounts] = useState<AccountRecord[]>([]);
  const [includeArchived, setIncludeArchived] = useState(false);
  const [selectedAccountId, setSelectedAccountId] = useState<string>("");
  const [calculation, setCalculation] = useState<CalculationOutput | null>(
    null,
  );
  const [error, setError] = useState<string | null>(null);
  const [loading, setLoading] = useState(false);

  // Create-account form fields
  const [newAccountId, setNewAccountId] = useState("");
  const [newDisplayName, setNewDisplayName] = useState("");
  const [newAccountKind, setNewAccountKind] = useState<AccountKind>("demo");
  const [newBaseCurrency, setNewBaseCurrency] = useState("USD");
  const [newBroker, setNewBroker] = useState("");

  // CSV import preview state (strictly read-only; all parsing, counts,
  // duplicate detection, timezone/DST checks, and simulations happen in Rust)
  const [importMappings, setImportMappings] = useState<StoredImportMapping[]>(
    [],
  );
  const [selectedMappingId, setSelectedMappingId] = useState<string>(
    "generic-executions-iso",
  );
  const [useInlineMappingJson, setUseInlineMappingJson] = useState(false);
  const [mappingJsonDraft, setMappingJsonDraft] = useState("");
  const [csvLabel, setCsvLabel] = useState("synthetic.csv");
  const [csvContent, setCsvContent] = useState("");
  const [csvRawBytesBase64, setCsvRawBytesBase64] = useState<string | null>(
    null,
  );
  const [csvHasInvalidUtf8, setCsvHasInvalidUtf8] = useState(false);
  const [previewDefaultAccountId, setPreviewDefaultAccountId] = useState("");
  const [timezoneOverride, setTimezoneOverride] = useState("");
  const [abbreviationResolutions, setAbbreviationResolutions] = useState<
    Record<string, string>
  >({});
  const [dstResolutions, setDstResolutions] = useState<
    Record<string, DstResolutionChoice>
  >({});
  const [csvPreview, setCsvPreview] = useState<ImportPreviewResult | null>(
    null,
  );
  const [csvPreviewRequest, setCsvPreviewRequest] =
    useState<CsvImportPreviewRequest | null>(null);
  const [previewLoading, setPreviewLoading] = useState(false);
  const [confirmLoading, setConfirmLoading] = useState(false);
  const [csvFileLoading, setCsvFileLoading] = useState(false);
  const [importNotice, setImportNotice] = useState<string | null>(null);
  const [importBatches, setImportBatches] = useState<ImportBatchRecord[]>([]);
  const [includeUndoneBatches, setIncludeUndoneBatches] = useState(false);
  const [undoingBatchId, setUndoingBatchId] = useState<string | null>(null);
  const previewRequestGenRef = useRef(0);
  const csvLoadGenRef = useRef(0);

  const effectiveSelectedAccountId = accounts.some(
    (account) => account.accountId === selectedAccountId,
  )
    ? selectedAccountId
    : "";

  function applyAccountsList(nextAccounts: AccountRecord[]) {
    setAccounts(nextAccounts);
    setSelectedAccountId((current) =>
      nextAccounts.some((account) => account.accountId === current)
        ? current
        : "",
    );
    if (
      previewDefaultAccountId &&
      !nextAccounts.some(
        (account) => account.accountId === previewDefaultAccountId,
      )
    ) {
      setPreviewDefaultAccountId("");
      invalidateInFlightPreview(true);
    }
  }

  async function refreshJournal(
    showArchived = includeArchived,
  ): Promise<AccountRecord[]> {
    const [infoRes, accountsRes] = await Promise.all([
      getJournalInfo(),
      listAccounts(showArchived),
    ]);
    setJournalInfo(infoRes.data);
    applyAccountsList(accountsRes.data);
    return accountsRes.data;
  }

  async function handleCheckBackend() {
    setLoading(true);
    setError(null);

    try {
      const response = await fetchAppStatus();
      setStatus(response);
      await refreshJournal(includeArchived);
    } catch (err) {
      setStatus(null);
      setError(formatIpcError(err));
    } finally {
      setLoading(false);
    }
  }

  async function handleToggleShowArchived(checked: boolean) {
    setIncludeArchived(checked);
    setError(null);
    try {
      const res = await listAccounts(checked);
      applyAccountsList(res.data);
    } catch (err) {
      setError(formatIpcError(err));
    }
  }

  async function handleCreateAccount(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    setLoading(true);
    setError(null);

    try {
      await createAccount({
        accountId: newAccountId.trim(),
        displayName: newDisplayName.trim(),
        accountKind: newAccountKind,
        baseCurrency: newBaseCurrency.trim().toUpperCase(),
        broker: newBroker.trim() ? newBroker.trim() : null,
      });
      setNewAccountId("");
      setNewDisplayName("");
      setNewBroker("");
      await refreshJournal(includeArchived);
    } catch (err) {
      setError(formatIpcError(err));
    } finally {
      setLoading(false);
    }
  }

  async function handleToggleArchive(account: AccountRecord) {
    setLoading(true);
    setError(null);

    try {
      await setAccountArchived(account.accountId, !account.isArchived);
      await refreshJournal(includeArchived);
    } catch (err) {
      setError(formatIpcError(err));
    } finally {
      setLoading(false);
    }
  }

  async function handleDeleteAccount(accountId: string) {
    setLoading(true);
    setError(null);

    try {
      await deleteAccount(accountId);
      if (selectedAccountId === accountId) {
        setSelectedAccountId("");
      }
      await refreshJournal(includeArchived);
    } catch (err) {
      setError(formatIpcError(err));
    } finally {
      setLoading(false);
    }
  }

  async function handleRecalculate() {
    setLoading(true);
    setError(null);

    try {
      const filterAccount = effectiveSelectedAccountId || null;
      const result = await recalculateTrades(filterAccount);
      setCalculation(result.data);
      const infoRes = await getJournalInfo();
      setJournalInfo(infoRes.data);
    } catch (err) {
      setError(formatIpcError(err));
    } finally {
      setLoading(false);
    }
  }

  function invalidateInFlightPreview(clearPreviewResult: boolean) {
    previewRequestGenRef.current += 1;
    setPreviewLoading(false);
    if (clearPreviewResult) {
      setCsvPreview(null);
      setCsvPreviewRequest(null);
    }
  }

  function resetPreviewAndAnswers() {
    invalidateInFlightPreview(true);
    setTimezoneOverride("");
    setAbbreviationResolutions({});
    setDstResolutions({});
  }

  async function refreshImportMappings() {
    const res = await listImportMappings();
    setImportMappings(res.data);
    if (res.data.length > 0) {
      const current = res.data.find((m) => m.mappingId === selectedMappingId);
      const chosen = current ?? res.data[0];
      if (!current && chosen.mappingId !== selectedMappingId) {
        resetPreviewAndAnswers();
      }
      setSelectedMappingId(chosen.mappingId);
      setMappingJsonDraft((prev) => (prev ? prev : chosen.mappingJson));
    }
  }

  async function handleLoadImportMappings() {
    setLoading(true);
    setError(null);

    try {
      await refreshImportMappings();
    } catch (err) {
      setError(formatIpcError(err));
    } finally {
      setLoading(false);
    }
  }

  function handleSelectMapping(mappingId: string) {
    setSelectedMappingId(mappingId);
    const found = importMappings.find((m) => m.mappingId === mappingId);
    if (found) {
      setMappingJsonDraft(found.mappingJson);
    }
    resetPreviewAndAnswers();
  }

  async function handleSaveCustomMapping() {
    invalidateInFlightPreview(true);
    setLoading(true);
    setError(null);

    try {
      const saved = await saveImportMapping({ mappingJson: mappingJsonDraft });
      await refreshImportMappings();
      setSelectedMappingId(saved.data.mappingId);
      setMappingJsonDraft(saved.data.mappingJson);
      setUseInlineMappingJson(false);
      resetPreviewAndAnswers();
    } catch (err) {
      setError(formatIpcError(err));
    } finally {
      setLoading(false);
    }
  }

  async function handleDeleteCustomMapping(mappingId: string) {
    invalidateInFlightPreview(true);
    setLoading(true);
    setError(null);

    try {
      await deleteImportMapping(mappingId);
      await refreshImportMappings();
      resetPreviewAndAnswers();
    } catch (err) {
      setError(formatIpcError(err));
    } finally {
      setLoading(false);
    }
  }

  async function handleCsvFileSelected(event: ChangeEvent<HTMLInputElement>) {
    const file = event.target.files?.[0];
    if (!file) {
      return;
    }
    const loadGen = ++csvLoadGenRef.current;
    setError(null);
    resetPreviewAndAnswers();
    setCsvLabel(file.name);
    setCsvContent("");
    setCsvRawBytesBase64(null);
    setCsvHasInvalidUtf8(false);
    if (file.size > DEFAULT_MAX_CSV_BYTES) {
      setCsvFileLoading(false);
      setError(
        `[FILE_TOO_LARGE] Selected CSV (${file.size} bytes) exceeds the ${DEFAULT_MAX_CSV_BYTES}-byte limit.`,
      );
      return;
    }
    setCsvFileLoading(true);
    try {
      const bytes = await readFileBytes(file);
      if (csvLoadGenRef.current !== loadGen) {
        return;
      }
      const rawBase64 = bytesToBase64(bytes);
      setCsvLabel(file.name);
      setCsvRawBytesBase64(rawBase64);
      try {
        const decoded = new TextDecoder("utf-8", { fatal: true }).decode(bytes);
        setCsvContent(decoded);
        setCsvHasInvalidUtf8(false);
      } catch {
        // Preserve the exact raw bytes for Rust line-level UTF-8 validation instead of
        // replacing invalid bytes with U+FFFD replacement characters.
        setCsvContent("");
        setCsvHasInvalidUtf8(true);
      }
      resetPreviewAndAnswers();
    } catch (err) {
      if (csvLoadGenRef.current !== loadGen) {
        return;
      }
      setError(formatIpcError(err));
    } finally {
      if (csvLoadGenRef.current === loadGen) {
        setCsvFileLoading(false);
      }
    }
  }

  async function handleRunCsvPreview(
    overrides?: {
      timezoneOverride?: string;
      abbreviationResolutions?: Record<string, string>;
      dstResolutions?: Record<string, DstResolutionChoice>;
    },
  ) {
    const requestGen = ++previewRequestGenRef.current;
    setPreviewLoading(true);
    setError(null);

    const activeTz = overrides?.timezoneOverride ?? timezoneOverride;
    const activeAbbrevs =
      overrides?.abbreviationResolutions ?? abbreviationResolutions;
    const activeDst = overrides?.dstResolutions ?? dstResolutions;
    const sanitizedAbbrevs: Record<string, string> = {};
    for (const [abbr, value] of Object.entries(activeAbbrevs)) {
      const trimmed = value.trim();
      if (trimmed) {
        sanitizedAbbrevs[abbr] = trimmed;
      }
    }
    const sanitizedDst: Record<string, DstResolutionChoice> = {};
    for (const [questionId, choice] of Object.entries(activeDst)) {
      if (choice) {
        sanitizedDst[questionId] = choice;
      }
    }
    const label = csvLabel.trim() || "synthetic.csv";
    const requestPayload: CsvImportPreviewRequest = {
      source:
        csvRawBytesBase64 !== null
          ? {
              kind: "inlineBytes",
              label,
              bytesBase64: csvRawBytesBase64,
            }
          : {
              kind: "inlineText",
              label,
              content: csvContent,
            },
      mapping: useInlineMappingJson
        ? { kind: "inlineJson", mappingJson: mappingJsonDraft }
        : { kind: "byId", mappingId: selectedMappingId },
      options: {
        defaultAccountId: previewDefaultAccountId || null,
        timezoneOverride: activeTz.trim() ? activeTz.trim() : null,
        abbreviationResolutions: sanitizedAbbrevs,
        dstResolutions: sanitizedDst,
        includeCalcSimulation: true,
      },
    };

    try {
      setImportNotice(null);
      const response = await previewCsvImport(requestPayload);
      if (previewRequestGenRef.current !== requestGen) {
        return;
      }
      setCsvPreview(response.data);
      setCsvPreviewRequest(requestPayload);
    } catch (err) {
      if (previewRequestGenRef.current !== requestGen) {
        return;
      }
      setError(formatIpcError(err));
    } finally {
      if (previewRequestGenRef.current === requestGen) {
        setPreviewLoading(false);
      }
    }
  }

  async function refreshImportBatches(showUndone = includeUndoneBatches) {
    const res = await listImportBatches(showUndone);
    setImportBatches(res.data);
  }

  async function handleLoadImportBatches() {
    setLoading(true);
    setError(null);
    try {
      await refreshImportBatches(includeUndoneBatches);
    } catch (err) {
      setError(formatIpcError(err));
    } finally {
      setLoading(false);
    }
  }

  async function handleToggleShowUndoneBatches(checked: boolean) {
    setIncludeUndoneBatches(checked);
    setError(null);
    try {
      await refreshImportBatches(checked);
    } catch (err) {
      setError(formatIpcError(err));
    }
  }

  async function handleConfirmCsvImport() {
    if (
      !csvPreview ||
      !csvPreviewRequest ||
      !csvPreview.databaseStateFingerprint ||
      !csvPreview.sourceSha256 ||
      !csvPreview.decisionFingerprint
    ) {
      return;
    }
    setConfirmLoading(true);
    setError(null);
    setImportNotice(null);

    try {
      const response = await confirmCsvImport({
        source: csvPreviewRequest.source,
        mapping: csvPreviewRequest.mapping,
        options: csvPreviewRequest.options,
        expectation: {
          expectedDatabaseStateFingerprint: csvPreview.databaseStateFingerprint,
          expectedSourceSha256: csvPreview.sourceSha256,
          expectedDecisionFingerprint: csvPreview.decisionFingerprint,
        },
      });
      const result = response.data;
      if (result.status === "committed" && result.batch) {
        setImportNotice(
          `Import confirmed: batch ${result.batch.batchId} committed (${result.importedExecutions} execution(s) imported, ${result.duplicateInDatabaseExecutions} database duplicate(s) skipped).`,
        );
      } else {
        setImportNotice(
          `No new executions imported (${result.duplicateInDatabaseExecutions} database duplicate(s) skipped).`,
        );
      }
      invalidateInFlightPreview(true);
      const accountsRes = await listAccounts(includeArchived);
      applyAccountsList(accountsRes.data);
      const scopeAccountId = accountsRes.data.some(
        (account) => account.accountId === selectedAccountId,
      )
        ? selectedAccountId
        : null;
      const scopedCalc = await recalculateTrades(scopeAccountId);
      setCalculation(scopedCalc.data);
      const [infoRes] = await Promise.all([
        getJournalInfo(),
        refreshImportBatches(includeUndoneBatches),
      ]);
      setJournalInfo(infoRes.data);
    } catch (err) {
      setError(formatIpcError(err));
    } finally {
      setConfirmLoading(false);
    }
  }

  async function handleUndoImportBatch(batchId: string) {
    setUndoingBatchId(batchId);
    setError(null);
    setImportNotice(null);

    try {
      const response = await undoImportBatch(batchId);
      const result = response.data;
      setImportNotice(
        `Undid batch ${result.batch.batchId}: removed ${result.removedExecutions} execution(s) and restored previous calculation state.`,
      );
      invalidateInFlightPreview(true);
      const accountsRes = await listAccounts(includeArchived);
      applyAccountsList(accountsRes.data);
      const scopeAccountId = accountsRes.data.some(
        (account) => account.accountId === selectedAccountId,
      )
        ? selectedAccountId
        : null;
      const scopedCalc = await recalculateTrades(scopeAccountId);
      setCalculation(scopedCalc.data);
      const [infoRes] = await Promise.all([
        getJournalInfo(),
        refreshImportBatches(includeUndoneBatches),
      ]);
      setJournalInfo(infoRes.data);
    } catch (err) {
      setError(formatIpcError(err));
    } finally {
      setUndoingBatchId(null);
    }
  }

  const selectedMappingRecord = importMappings.find(
    (m) => m.mappingId === selectedMappingId,
  );

  return (
    <main className="app-shell">
      <section className="card">
        <header className="card-header">
          <span className="badge">Local SQLite Storage</span>
          <h1>FillJournal</h1>
          <p className="subtitle">
            Local-first desktop trading journal powered by Rust, SQLite WAL, and
            exact trade recalculation via filljournal-calc.
          </p>
        </header>

        <div className="actions">
          <button
            type="button"
            className="primary-button"
            onClick={handleCheckBackend}
            disabled={loading}
          >
            {loading ? "Working..." : "Check Rust Backend"}
          </button>
          <button
            type="button"
            className="secondary-button"
            onClick={handleRecalculate}
            disabled={loading}
          >
            Recalculate Trades
          </button>
        </div>

        {error && (
          <div role="alert" className="panel panel-error">
            <strong>IPC Error:</strong> {error}
          </div>
        )}

        {importNotice && (
          <div role="status" className="panel panel-success">
            {importNotice}
          </div>
        )}

        {status && (
          <section aria-label="Backend status" className="panel panel-success">
            <h2>Backend Status</h2>
            <dl className="status-list">
              <div>
                <dt>Application</dt>
                <dd>
                  {status.appName} v{status.appVersion}
                </dd>
              </div>
              <div>
                <dt>Transport</dt>
                <dd>
                  {status.ipcTransport} (API v{status.ipcApiVersion})
                </dd>
              </div>
              <div>
                <dt>Calculation Crate</dt>
                <dd>{status.calcStatus}</dd>
              </div>
              <div>
                <dt>Synthetic Self-Check Net P&amp;L</dt>
                <dd>{formatCents(status.sampleSummary.netPnlCents)}</dd>
              </div>
              {journalInfo && (
                <>
                  <div>
                    <dt>SQLite Schema</dt>
                    <dd>
                      v{journalInfo.schemaVersion} (
                      {journalInfo.journalMode.toUpperCase()}, FK{" "}
                      {journalInfo.foreignKeysEnabled ? "ON" : "OFF"})
                    </dd>
                  </div>
                  <div>
                    <dt>Stored Records</dt>
                    <dd>
                      {journalInfo.accountCount} accounts,{" "}
                      {journalInfo.instrumentCount} instruments,{" "}
                      {journalInfo.fillCount} fills, {journalInfo.tradeCount}{" "}
                      trades
                    </dd>
                  </div>
                </>
              )}
            </dl>
          </section>
        )}

        <section aria-label="Account management" className="panel panel-section">
          <div className="section-header">
            <h2>Accounts</h2>
            <label className="checkbox-label">
              <input
                type="checkbox"
                checked={includeArchived}
                onChange={(event) =>
                  handleToggleShowArchived(event.target.checked)
                }
              />
              Show archived
            </label>
          </div>

          <form className="account-form" onSubmit={handleCreateAccount}>
            <input
              aria-label="Account ID"
              type="text"
              placeholder="Account ID (e.g. DEMO-A)"
              value={newAccountId}
              onChange={(event) => setNewAccountId(event.target.value)}
              required
            />
            <input
              aria-label="Display Name"
              type="text"
              placeholder="Display Name"
              value={newDisplayName}
              onChange={(event) => setNewDisplayName(event.target.value)}
              required
            />
            <select
              aria-label="Account Kind"
              value={newAccountKind}
              onChange={(event) =>
                setNewAccountKind(event.target.value as AccountKind)
              }
            >
              {ACCOUNT_KINDS.map((kind) => (
                <option key={kind} value={kind}>
                  {kind}
                </option>
              ))}
            </select>
            <input
              aria-label="Base Currency"
              type="text"
              placeholder="Currency (e.g. USD)"
              value={newBaseCurrency}
              onChange={(event) => setNewBaseCurrency(event.target.value)}
              required
            />
            <input
              aria-label="Broker"
              type="text"
              placeholder="Broker (optional)"
              value={newBroker}
              onChange={(event) => setNewBroker(event.target.value)}
            />
            <button type="submit" className="primary-button" disabled={loading}>
              Add Account
            </button>
          </form>

          {accounts.length === 0 ? (
            <p className="empty-state">
              No accounts stored yet. Add an account to keep fills separated per
              account.
            </p>
          ) : (
            <ul className="account-list">
              {accounts.map((account) => (
                <li key={account.accountId} className="account-item">
                  <div>
                    <strong>{account.accountId}</strong> — {account.displayName}{" "}
                    <span className="pill">{account.accountKind}</span>{" "}
                    <span className="pill">{account.baseCurrency}</span>
                    {account.isArchived && (
                      <span className="pill pill-muted">archived</span>
                    )}
                  </div>
                  <div className="item-actions">
                    <button
                      type="button"
                      className="small-button"
                      onClick={() => handleToggleArchive(account)}
                      disabled={loading}
                    >
                      {account.isArchived ? "Unarchive" : "Archive"}
                    </button>
                    <button
                      type="button"
                      className="small-button small-button-danger"
                      onClick={() => handleDeleteAccount(account.accountId)}
                      disabled={loading}
                    >
                      Delete
                    </button>
                  </div>
                </li>
              ))}
            </ul>
          )}
        </section>

        <section aria-label="CSV import preview" className="panel panel-section">
          <div className="section-header">
            <h2>CSV Import Preview (Read-Only)</h2>
            <button
              type="button"
              className="small-button"
              onClick={handleLoadImportMappings}
              disabled={loading}
            >
              Load Mappings
            </button>
          </div>

          <div className="preview-controls">
            <label className="field-group">
              <span>Declarative JSON Mapping</span>
              <select
                aria-label="Import Mapping"
                value={selectedMappingId}
                onChange={(event) => handleSelectMapping(event.target.value)}
                disabled={useInlineMappingJson}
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
            </label>

            <label className="field-group">
              <span>Default Account (Optional)</span>
              <select
                aria-label="Preview Default Account"
                value={previewDefaultAccountId}
                onChange={(event) => {
                  setPreviewDefaultAccountId(event.target.value);
                  invalidateInFlightPreview(true);
                }}
              >
                <option value="">Use CSV column</option>
                {accounts.map((account) => (
                  <option key={account.accountId} value={account.accountId}>
                    {account.accountId}
                  </option>
                ))}
              </select>
            </label>

            <label className="field-group">
              <span>Load Synthetic CSV File</span>
              <input
                aria-label="CSV File"
                type="file"
                accept=".csv,text/csv"
                onChange={handleCsvFileSelected}
              />
            </label>
          </div>

          <div className="mapping-toggle-row">
            <label className="checkbox-label">
              <input
                type="checkbox"
                checked={useInlineMappingJson}
                onChange={(event) => {
                  setUseInlineMappingJson(event.target.checked);
                  resetPreviewAndAnswers();
                }}
              />
              Edit / preview inline JSON mapping
            </label>
            {selectedMappingRecord && !selectedMappingRecord.isBuiltIn && (
              <button
                type="button"
                className="small-button small-button-danger"
                onClick={() =>
                  handleDeleteCustomMapping(selectedMappingRecord.mappingId)
                }
                disabled={loading}
              >
                Delete Saved Mapping
              </button>
            )}
          </div>

          {useInlineMappingJson && (
            <div className="editor-block">
              <label className="field-group">
                <span>Declarative JSON Column Mapping</span>
                <textarea
                  aria-label="Mapping JSON"
                  rows={8}
                  value={mappingJsonDraft}
                  onChange={(event) => {
                    setMappingJsonDraft(event.target.value);
                    resetPreviewAndAnswers();
                  }}
                />
              </label>
              <div className="actions">
                <button
                  type="button"
                  className="secondary-button"
                  onClick={handleSaveCustomMapping}
                  disabled={loading || !mappingJsonDraft.trim()}
                >
                  Save Mapping JSON
                </button>
              </div>
            </div>
          )}

          <label className="field-group">
            <span>CSV Content ({csvLabel})</span>
            {csvHasInvalidUtf8 && (
              <p className="warning-banner" role="status">
                Selected file contains invalid UTF-8 bytes. Raw bytes are
                preserved for Rust line-level encoding validation without
                replacing characters.
              </p>
            )}
            <textarea
              aria-label="CSV Content"
              rows={5}
              placeholder="Paste synthetic CSV rows or select a local CSV file above..."
              value={csvContent}
              onChange={(event) => {
                csvLoadGenRef.current += 1;
                setCsvFileLoading(false);
                setCsvRawBytesBase64(null);
                setCsvHasInvalidUtf8(false);
                setCsvContent(event.target.value);
                resetPreviewAndAnswers();
              }}
            />
          </label>

          <div className="actions">
            <button
              type="button"
              className="primary-button"
              onClick={() => handleRunCsvPreview()}
              disabled={
                loading ||
                previewLoading ||
                confirmLoading ||
                undoingBatchId !== null ||
                csvFileLoading ||
                (!csvContent && !csvRawBytesBase64)
              }
            >
              {csvFileLoading
                ? "Loading CSV..."
                : previewLoading
                  ? "Previewing..."
                  : "Preview CSV Import"}
            </button>
            {csvPreview && (
              <button
                type="button"
                className="secondary-button"
                onClick={handleConfirmCsvImport}
                disabled={
                  loading ||
                  previewLoading ||
                  confirmLoading ||
                  undoingBatchId !== null ||
                  csvFileLoading ||
                  !csvPreview.readyToImport ||
                  !csvPreview.databaseStateFingerprint ||
                  !csvPreview.sourceSha256 ||
                  !csvPreview.decisionFingerprint
                }
              >
                {confirmLoading ? "Importing..." : "Confirm Import"}
              </button>
            )}
          </div>

          {csvPreview && (
            <div className="preview-results">
              <div className="summary-grid">
                <div className="summary-card">
                  <strong>Preview Status</strong>
                  <div>
                    {csvPreview.readyToImport
                      ? "Ready to confirm (read-only preview)"
                      : csvPreview.summary.newExecutions === 0 &&
                          csvPreview.summary.invalidRows === 0 &&
                          csvPreview.summary.pendingQuestionCount === 0
                        ? "No new executions (already imported)"
                        : "Action required"}
                  </div>
                  <div>
                    Size: {csvPreview.fileSizeBytes} / {csvPreview.maxFileBytes}{" "}
                    bytes
                  </div>
                </div>
                <div className="summary-card">
                  <strong>Rows</strong>
                  <div>Total: {csvPreview.summary.totalDataRows}</div>
                  <div>
                    New: {csvPreview.summary.newRows} | Duplicate:{" "}
                    {csvPreview.summary.duplicateRows} | Invalid:{" "}
                    {csvPreview.summary.invalidRows}
                  </div>
                  <div>
                    Needs input: {csvPreview.summary.needsUserInputRows}
                  </div>
                </div>
                <div className="summary-card">
                  <strong>Executions</strong>
                  <div>New: {csvPreview.summary.newExecutions}</div>
                  <div>
                    DB duplicates:{" "}
                    {csvPreview.summary.duplicateInDatabaseExecutions}
                  </div>
                  <div>
                    In-file duplicates:{" "}
                    {csvPreview.summary.duplicateInFileExecutions}
                  </div>
                </div>
              </div>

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
                          </p>
                          <div className="timezone-answer-controls">
                            <select
                              aria-label="Missing timezone selection"
                              value={matchesPreset ? timezoneOverride : ""}
                              onChange={(event) => {
                                invalidateInFlightPreview(false);
                                setTimezoneOverride(event.target.value);
                              }}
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
                              onChange={(event) => {
                                invalidateInFlightPreview(false);
                                setTimezoneOverride(event.target.value);
                              }}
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
                          </p>
                          <div className="timezone-answer-controls">
                            <select
                              aria-label={`Resolve timezone ${question.abbreviation}`}
                              value={matchesCandidate ? currentAbbrevVal : ""}
                              onChange={(event) => {
                                invalidateInFlightPreview(false);
                                const raw = event.target.value;
                                setAbbreviationResolutions((prev) => {
                                  if (!raw) {
                                    const next = { ...prev };
                                    delete next[question.abbreviation];
                                    return next;
                                  }
                                  return {
                                    ...prev,
                                    [question.abbreviation]: raw,
                                  };
                                });
                              }}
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
                              onChange={(event) => {
                                const raw = event.target.value;
                                invalidateInFlightPreview(false);
                                setAbbreviationResolutions((prev) => {
                                  if (!raw) {
                                    const next = { ...prev };
                                    delete next[question.abbreviation];
                                    return next;
                                  }
                                  return {
                                    ...prev,
                                    [question.abbreviation]: raw,
                                  };
                                });
                              }}
                            />
                          </div>
                        </div>
                      );
                    }
                    return (
                      <div key={question.questionId} className="question-item">
                        <p>{question.prompt}</p>
                        <select
                          aria-label={`Resolve DST line ${question.lineNumber}`}
                          value={dstResolutions[question.questionId] ?? ""}
                          onChange={(event) => {
                            const raw = event.target.value;
                            invalidateInFlightPreview(false);
                            setDstResolutions((prev) => {
                              if (!raw) {
                                const next = { ...prev };
                                delete next[question.questionId];
                                return next;
                              }
                              return {
                                ...prev,
                                [question.questionId]:
                                  raw as DstResolutionChoice,
                              };
                            });
                          }}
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
                      onClick={() => handleRunCsvPreview()}
                      disabled={loading || previewLoading}
                    >
                      Apply Answers &amp; Re-Preview
                    </button>
                  </div>
                </div>
              )}

              {csvPreview.accountSummaries.length > 0 && (
                <div className="summary-grid">
                  {csvPreview.accountSummaries.map((acc) => (
                    <div key={acc.accountId} className="summary-card">
                      <strong>
                        {acc.accountId}{" "}
                        {!acc.existsInDatabase && "(new account needed)"}
                      </strong>
                      <div>New executions: {acc.newExecutions}</div>
                      <div>
                        DB duplicates: {acc.duplicateInDatabaseExecutions}
                      </div>
                      <div>
                        File duplicates: {acc.duplicateInFileExecutions}
                      </div>
                    </div>
                  ))}
                </div>
              )}

              {csvPreview.rows.some((row) => row.issues.length > 0) && (
                <div className="preview-table-block">
                  <h3>Invalid Rows</h3>
                  <table className="trades-table">
                    <thead>
                      <tr>
                        <th>Line</th>
                        <th>Field</th>
                        <th>Raw Value</th>
                        <th>Error</th>
                      </tr>
                    </thead>
                    <tbody>
                      {csvPreview.rows.flatMap((row) =>
                        row.issues.map((issue, idx) => (
                          <tr key={`${row.lineNumber}-${issue.field}-${idx}`}>
                            <td>Line {issue.lineNumber}</td>
                            <td>{issue.field}</td>
                            <td>{issue.rawValue ?? "—"}</td>
                            <td>{issue.message}</td>
                          </tr>
                        )),
                      )}
                    </tbody>
                  </table>
                </div>
              )}

              {csvPreview.rows.some((row) => row.executions.length > 0) && (
                <div className="preview-table-block">
                  <h3>Preview Executions</h3>
                  <table className="trades-table">
                    <thead>
                      <tr>
                        <th>Line</th>
                        <th>Origin</th>
                        <th>Account</th>
                        <th>Contract</th>
                        <th>Fill ID</th>
                        <th>UTC Timestamp</th>
                        <th>Side</th>
                        <th>Qty</th>
                        <th>Price</th>
                        <th>Fee</th>
                        <th>Status</th>
                      </tr>
                    </thead>
                    <tbody>
                      {csvPreview.rows.flatMap((row) =>
                        row.executions.map((exec) => (
                          <tr
                            key={`${exec.sourceLineNumber}-${exec.accountId}-${exec.contract}-${exec.fillId}-${exec.origin}`}
                          >
                            <td>Line {exec.sourceLineNumber}</td>
                            <td>{formatExecutionOrigin(exec.origin)}</td>
                            <td>{exec.accountId}</td>
                            <td>{exec.contract}</td>
                            <td>{exec.fillId}</td>
                            <td>{exec.timestampUtc}</td>
                            <td>{exec.side}</td>
                            <td>{exec.quantity}</td>
                            <td>{exec.price}</td>
                            <td>{exec.fee ?? "Unknown"}</td>
                            <td>
                              {formatDuplicateStatus(exec.duplicateStatus)}
                            </td>
                          </tr>
                        )),
                      )}
                    </tbody>
                  </table>
                </div>
              )}

              {(csvPreview.summary.missingAccounts.length > 0 ||
                csvPreview.summary.missingInstruments.length > 0) && (
                <div role="status" className="panel panel-warning">
                  <h3>Missing Prerequisites</h3>
                  {csvPreview.summary.missingAccounts.length > 0 && (
                    <p>
                      Missing accounts:{" "}
                      {csvPreview.summary.missingAccounts.join(", ")}
                    </p>
                  )}
                  {csvPreview.summary.missingInstruments.length > 0 && (
                    <p>
                      Missing instruments:{" "}
                      {csvPreview.summary.missingInstruments.join(", ")}
                    </p>
                  )}
                </div>
              )}

              {csvPreview.simulation.state === "failed" && (
                <div role="status" className="panel panel-warning">
                  <h3>Simulation Blocked</h3>
                  <p>{csvPreview.simulation.error}</p>
                </div>
              )}

              {csvPreview.simulation.state === "calculated" && (
                <div className="preview-table-block">
                  <h3>Simulated Post-Import Impact (filljournal-calc)</h3>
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
                          <div>
                            Gross: {simSummary.realizedGrossPnl}{" "}
                            {simSummary.currency}
                          </div>
                          <div>
                            Net:{" "}
                            {formatMonetaryAmount(
                              simSummary.realizedNetPnl,
                              simSummary.currency,
                            )}
                          </div>
                        </div>
                      ),
                    )}
                  </div>
                </div>
              )}
            </div>
          )}
        </section>

        <section aria-label="Import batches" className="panel panel-section">
          <div className="section-header">
            <h2>Import Batches</h2>
            <div className="item-actions">
              <label className="checkbox-label">
                <input
                  type="checkbox"
                  checked={includeUndoneBatches}
                  onChange={(event) =>
                    handleToggleShowUndoneBatches(event.target.checked)
                  }
                />
                Show undone
              </label>
              <button
                type="button"
                className="small-button"
                onClick={handleLoadImportBatches}
                disabled={loading || confirmLoading || undoingBatchId !== null}
              >
                Load Batches
              </button>
            </div>
          </div>

          {importBatches.length === 0 ? (
            <p className="empty-state">
              No import batches loaded yet. Confirm a CSV preview or load
              existing batches to inspect and undo imports.
            </p>
          ) : (
            <ul className="account-list">
              {importBatches.map((batch) => (
                <li key={batch.batchId} className="account-item">
                  <div>
                    <strong>{batch.batchId}</strong> — {batch.sourceLabel}{" "}
                    <span className="pill">{batch.mappingName}</span>{" "}
                    <span
                      className={
                        batch.status === "undone"
                          ? "pill pill-muted"
                          : "pill"
                      }
                    >
                      {batch.status}
                    </span>
                    <div className="muted-line">
                      Imported: {batch.importedExecutions} execution(s) | DB
                      duplicates: {batch.duplicateInDatabaseExecutions} | At:{" "}
                      {batch.importedAtUtc}
                      {batch.accounts.length > 0 && (
                        <>
                          {" "}
                          | Accounts:{" "}
                          {batch.accounts
                            .map(
                              (acc) =>
                                `${acc.accountId} (${acc.importedExecutions})`,
                            )
                            .join(", ")}
                        </>
                      )}
                    </div>
                  </div>
                  <div className="item-actions">
                    {batch.status === "committed" && (
                      <button
                        type="button"
                        className="small-button small-button-danger"
                        onClick={() => handleUndoImportBatch(batch.batchId)}
                        disabled={
                          loading ||
                          confirmLoading ||
                          undoingBatchId !== null
                        }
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

        <section aria-label="Recalculated trades" className="panel panel-section">
          <div className="section-header">
            <h2>Recalculated Trades</h2>
            <select
              aria-label="Recalculate scope"
              value={effectiveSelectedAccountId}
              onChange={(event) => setSelectedAccountId(event.target.value)}
              disabled={loading || confirmLoading || undoingBatchId !== null}
            >
              <option value="">All accounts</option>
              {accounts.map((account) => (
                <option key={account.accountId} value={account.accountId}>
                  {account.accountId}
                </option>
              ))}
            </select>
          </div>

          {!calculation ? (
            <p className="empty-state">
              Run recalculation to compute trades, positions, and summaries from
              stored fills in Rust.
            </p>
          ) : (
            <div className="calc-results">
              {calculation.accountCurrencySummaries.length > 0 && (
                <div className="summary-grid">
                  {calculation.accountCurrencySummaries.map((summary) => (
                    <div
                      key={`${summary.accountId}:${summary.currency}`}
                      className="summary-card"
                    >
                      <strong>
                        {summary.accountId} ({summary.currency})
                      </strong>
                      <div>
                        Gross: {summary.realizedGrossPnl} {summary.currency}
                      </div>
                      <div>
                        Net:{" "}
                        {formatMonetaryAmount(
                          summary.realizedNetPnl,
                          summary.currency,
                        )}
                      </div>
                      <div>Total R: {formatRMultiple(summary.totalR)}</div>
                    </div>
                  ))}
                </div>
              )}

              {calculation.trades.length === 0 ? (
                <p className="empty-state">No recalculated trades yet.</p>
              ) : (
                <table className="trades-table">
                  <thead>
                    <tr>
                      <th>Account</th>
                      <th>Contract</th>
                      <th>Side</th>
                      <th>Status</th>
                      <th>Gross P&amp;L</th>
                      <th>Net P&amp;L</th>
                      <th>R</th>
                    </tr>
                  </thead>
                  <tbody>
                    {calculation.trades.map((trade) => (
                      <tr key={trade.tradeId}>
                        <td>{trade.accountId}</td>
                        <td>{trade.contract}</td>
                        <td>{trade.side}</td>
                        <td>{trade.status}</td>
                        <td>
                          {trade.realizedGrossPnl} {trade.currency}
                        </td>
                        <td>
                          {formatMonetaryAmount(
                            trade.realizedNetPnl,
                            trade.currency,
                          )}
                        </td>
                        <td>{formatRMultiple(trade.rMultiple)}</td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              )}
            </div>
          )}
        </section>
      </section>
    </main>
  );
}
