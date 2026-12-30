import { useState } from "react";
import { AppStatus, fetchAppStatus, formatCents } from "./ipc";

export default function App() {
  const [status, setStatus] = useState<AppStatus | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [loading, setLoading] = useState(false);

  async function handleCheckBackend() {
    setLoading(true);
    setError(null);

    try {
      const response = await fetchAppStatus();
      setStatus(response);
    } catch (err) {
      const message =
        err instanceof Error
          ? err.message
          : "Unable to invoke the Rust backend. Launch via Tauri desktop mode.";
      setStatus(null);
      setError(message);
    } finally {
      setLoading(false);
    }
  }

  return (
    <main className="app-shell">
      <section className="card">
        <header className="card-header">
          <span className="badge">Early Scaffold</span>
          <h1>FillJournal</h1>
          <p className="subtitle">
            Local-first desktop trading journal scaffold built with Rust, Tauri 2, and React.
          </p>
        </header>

        <div className="actions">
          <button
            type="button"
            className="primary-button"
            onClick={handleCheckBackend}
            disabled={loading}
          >
            {loading ? "Checking Rust backend..." : "Check Rust Backend"}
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
                <dd>{status.ipcTransport}</dd>
              </div>
              <div>
                <dt>Calculation Crate</dt>
                <dd>{status.calcStatus}</dd>
              </div>
              <div>
                <dt>Synthetic Self-Check Net P&amp;L</dt>
                <dd>{formatCents(status.sampleSummary.netPnlCents)}</dd>
              </div>
            </dl>
          </section>
        )}
      </section>
    </main>
  );
}
