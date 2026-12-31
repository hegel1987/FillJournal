import { DemoModeStatus } from "../ipc";

export interface DemoModeBannerProps {
  demoStatus: DemoModeStatus | null;
  busy: boolean;
  notice: string | null;
  error: string | null;
  onEnterDemo: () => void;
  onExitDemo: () => void;
  onResetDemo: () => void;
  onRemoveDemo: () => void;
}

export function DemoModeBanner({
  demoStatus,
  busy,
  notice,
  error,
  onEnterDemo,
  onExitDemo,
  onResetDemo,
  onRemoveDemo,
}: DemoModeBannerProps) {
  const isDemoActive = demoStatus?.activeMode === "demo";
  const demoExists = demoStatus?.demoExists ?? false;

  return (
    <section
      id="demo-mode"
      aria-label="Demo mode"
      className={
        isDemoActive
          ? "panel demo-banner demo-banner-active"
          : "panel demo-banner"
      }
    >
      <div className="demo-banner-row">
        <div className="demo-banner-copy">
          <div className="demo-banner-badges">
            {isDemoActive ? (
              <span className="pill pill-demo-active">
                DEMO MODE · SYNTHETIC DATA ONLY
              </span>
            ) : (
              <span className="pill pill-muted">YOUR JOURNAL</span>
            )}
            {isDemoActive && demoStatus && (
              <>
                <span className="pill pill-muted">
                  Seed {demoStatus.demoSeed}
                </span>
                <span className="pill pill-muted">
                  {demoStatus.demoAccountCount} demo accounts
                </span>
                <span className="pill pill-muted">
                  {demoStatus.demoTradeCount} demo trades
                </span>
                <span className="pill pill-muted">
                  {demoStatus.demoTagCount} tags · {demoStatus.demoNoteCount}{" "}
                  notes
                </span>
              </>
            )}
            {!isDemoActive && demoExists && demoStatus && (
              <span className="pill pill-muted">
                Saved isolated demo ({demoStatus.demoTradeCount} trades)
              </span>
            )}
          </div>

          <p className="demo-banner-text">
            {isDemoActive
              ? "Active workspace: isolated synthetic demo database (accounts DEMO-A, DEMO-B, PAPER-A and fictional instruments only). Your personal journal database and backups are completely separate and untouched."
              : "Explore FillJournal with synthetic demo trades, tags, notes, reports, and backups inside a separate demo database. Removing demo data never deletes or modifies your own journal."}
          </p>
        </div>

        <div className="inline-actions demo-banner-actions">
          {isDemoActive ? (
            <>
              <button
                type="button"
                className="secondary-button"
                onClick={onExitDemo}
                disabled={busy}
              >
                {busy ? "Working..." : "Exit Demo Mode"}
              </button>
              <button
                type="button"
                className="secondary-button"
                onClick={onResetDemo}
                disabled={busy}
              >
                Reset Demo Data
              </button>
              <button
                type="button"
                className="small-button small-button-danger"
                onClick={onRemoveDemo}
                disabled={busy}
              >
                Remove Demo Data
              </button>
            </>
          ) : (
            <>
              <button
                type="button"
                className="secondary-button"
                onClick={onEnterDemo}
                disabled={busy}
              >
                {busy ? "Working..." : "Enter Demo Mode"}
              </button>
              {demoExists && (
                <button
                  type="button"
                  className="small-button small-button-danger"
                  onClick={onRemoveDemo}
                  disabled={busy}
                >
                  Remove Demo Data
                </button>
              )}
            </>
          )}
        </div>
      </div>

      {error && (
        <div role="alert" className="panel panel-error demo-banner-alert">
          <strong>Demo Mode Error:</strong> {error}
        </div>
      )}

      {notice && (
        <div role="status" className="panel panel-success demo-banner-alert">
          {notice}
        </div>
      )}
    </section>
  );
}
