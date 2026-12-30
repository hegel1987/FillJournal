import { FormEvent, useState } from "react";
import {
  AccountKind,
  AccountRecord,
  AppStatus,
  CalculationOutput,
  JournalInfo,
  createAccount,
  deleteAccount,
  fetchAppStatus,
  formatCents,
  formatIpcError,
  formatMonetaryAmount,
  formatRMultiple,
  getJournalInfo,
  listAccounts,
  recalculateTrades,
  setAccountArchived,
} from "./ipc";

const ACCOUNT_KINDS: AccountKind[] = ["demo", "paper", "sim", "live", "other"];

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
  }

  async function refreshJournal(showArchived = includeArchived) {
    const [infoRes, accountsRes] = await Promise.all([
      getJournalInfo(),
      listAccounts(showArchived),
    ]);
    setJournalInfo(infoRes.data);
    applyAccountsList(accountsRes.data);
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

        <section aria-label="Recalculated trades" className="panel panel-section">
          <div className="section-header">
            <h2>Recalculated Trades</h2>
            <select
              aria-label="Recalculate scope"
              value={effectiveSelectedAccountId}
              onChange={(event) => setSelectedAccountId(event.target.value)}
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
