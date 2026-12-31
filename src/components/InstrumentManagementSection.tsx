import { FormEvent, useState } from "react";
import {
  AssetClass,
  CreateInstrumentInput,
  InstrumentRecord,
  StoredTradeRisk,
  TradeIdentity,
  UpdateInstrumentInput,
  formatLegRole,
  tradeIdentityKey,
} from "../ipc";

const ASSET_CLASSES: AssetClass[] = [
  "future",
  "equity",
  "commodity",
  "fx",
  "option",
  "crypto",
  "other",
];

export interface InstrumentManagementSectionProps {
  instruments: InstrumentRecord[];
  invalidatedRisks: StoredTradeRisk[];
  invalidatedRisksLoaded: boolean;
  removingInvalidatedRiskKey: string | null;
  loading: boolean;
  onLoadInstruments: () => void;
  onLoadInvalidatedRisks: () => void;
  onCreateInstrument: (input: CreateInstrumentInput) => Promise<boolean>;
  onUpdateInstrument: (input: UpdateInstrumentInput) => Promise<boolean>;
  onDeleteInstrument: (symbol: string) => void;
  onRemoveInvalidatedRisk: (expectedIdentity: TradeIdentity) => void;
}

export function InstrumentManagementSection({
  instruments,
  invalidatedRisks,
  invalidatedRisksLoaded,
  removingInvalidatedRiskKey,
  loading,
  onLoadInstruments,
  onLoadInvalidatedRisks,
  onCreateInstrument,
  onUpdateInstrument,
  onDeleteInstrument,
  onRemoveInvalidatedRisk,
}: InstrumentManagementSectionProps) {
  const [symbol, setSymbol] = useState("");
  const [rootSymbol, setRootSymbol] = useState("");
  const [name, setName] = useState("");
  const [assetClass, setAssetClass] = useState<AssetClass>("future");
  const [currency, setCurrency] = useState("USD");
  const [multiplier, setMultiplier] = useState("1");
  const [tickSize, setTickSize] = useState("");

  const [editingSymbol, setEditingSymbol] = useState<string | null>(null);
  const [editRootSymbol, setEditRootSymbol] = useState("");
  const [editName, setEditName] = useState("");
  const [editAssetClass, setEditAssetClass] = useState<AssetClass>("future");
  const [editCurrency, setEditCurrency] = useState("USD");
  const [editMultiplier, setEditMultiplier] = useState("1");
  const [editTickSize, setEditTickSize] = useState("");

  async function handleSubmitCreate(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    const trimmedRoot = rootSymbol.trim();
    const trimmedTick = tickSize.trim();
    const ok = await onCreateInstrument({
      symbol: symbol.trim(),
      rootSymbol: trimmedRoot ? trimmedRoot : null,
      name: name.trim(),
      assetClass,
      currency: currency.trim().toUpperCase(),
      multiplier: multiplier.trim(),
      tickSize: trimmedTick ? trimmedTick : null,
    });
    if (ok) {
      setSymbol("");
      setRootSymbol("");
      setName("");
      setMultiplier("1");
      setTickSize("");
    }
  }

  function startEditing(instrument: InstrumentRecord) {
    setEditingSymbol(instrument.symbol);
    setEditRootSymbol(instrument.rootSymbol);
    setEditName(instrument.name);
    setEditAssetClass(instrument.assetClass);
    setEditCurrency(instrument.currency);
    setEditMultiplier(instrument.multiplier);
    setEditTickSize(instrument.tickSize ?? "");
  }

  function cancelEditing() {
    setEditingSymbol(null);
  }

  async function handleSubmitUpdate(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (!editingSymbol) {
      return;
    }
    const trimmedTick = editTickSize.trim();
    const ok = await onUpdateInstrument({
      symbol: editingSymbol,
      rootSymbol: editRootSymbol.trim(),
      name: editName.trim(),
      assetClass: editAssetClass,
      currency: editCurrency.trim().toUpperCase(),
      multiplier: editMultiplier.trim(),
      tickSize: trimmedTick ? trimmedTick : null,
    });
    if (ok) {
      setEditingSymbol(null);
    }
  }

  return (
    <section
      id="instruments"
      aria-label="Instrument management"
      className="panel panel-section"
    >
      <div className="section-header">
        <div>
          <h2>Instruments</h2>
          <p className="muted-line">
            Multipliers and tick sizes are stored as exact base-10 TEXT decimals
            in SQLite.
          </p>
        </div>
        <div className="item-actions">
          <button
            type="button"
            className="small-button"
            onClick={onLoadInstruments}
            disabled={loading || removingInvalidatedRiskKey !== null}
          >
            Load Instruments
          </button>
          <button
            type="button"
            className="small-button"
            onClick={onLoadInvalidatedRisks}
            disabled={loading || removingInvalidatedRiskKey !== null}
          >
            {invalidatedRisksLoaded
              ? "Refresh Invalidated Risks"
              : "Load Invalidated Risks"}
          </button>
        </div>
      </div>

      <form className="instrument-form" onSubmit={handleSubmitCreate}>
        <input
          aria-label="Instrument Symbol"
          type="text"
          placeholder="Symbol (e.g. SYN-IDX)"
          value={symbol}
          onChange={(event) => setSymbol(event.target.value)}
          required
        />
        <input
          aria-label="Root Symbol"
          type="text"
          placeholder="Root Symbol (optional)"
          value={rootSymbol}
          onChange={(event) => setRootSymbol(event.target.value)}
        />
        <input
          aria-label="Instrument Name"
          type="text"
          placeholder="Name (e.g. Synthetic Index)"
          value={name}
          onChange={(event) => setName(event.target.value)}
          required
        />
        <select
          aria-label="Asset Class"
          value={assetClass}
          onChange={(event) => setAssetClass(event.target.value as AssetClass)}
        >
          {ASSET_CLASSES.map((cls) => (
            <option key={cls} value={cls}>
              {cls}
            </option>
          ))}
        </select>
        <input
          aria-label="Instrument Currency"
          type="text"
          placeholder="Currency (e.g. USD)"
          value={currency}
          onChange={(event) => setCurrency(event.target.value)}
          required
        />
        <input
          aria-label="Contract Multiplier"
          type="text"
          inputMode="decimal"
          placeholder="Multiplier (e.g. 5)"
          value={multiplier}
          onChange={(event) => setMultiplier(event.target.value)}
          required
        />
        <input
          aria-label="Tick Size"
          type="text"
          inputMode="decimal"
          placeholder="Tick Size (optional)"
          value={tickSize}
          onChange={(event) => setTickSize(event.target.value)}
        />
        <button type="submit" className="primary-button" disabled={loading}>
          Add Instrument
        </button>
      </form>

      {instruments.length === 0 ? (
        <p className="empty-state">
          No instruments loaded yet. Load existing instruments or add a contract
          specification.
        </p>
      ) : (
        <ul className="account-list">
          {instruments.map((inst) => {
            const isEditing = editingSymbol === inst.symbol;
            return (
              <li key={inst.symbol} className="account-item-block">
                <div className="account-item">
                  <div>
                    <strong>{inst.symbol}</strong> — {inst.name}{" "}
                    <span className="pill">{inst.assetClass}</span>{" "}
                    <span className="pill">{inst.currency}</span>
                    <div className="muted-line mono-cell">
                      Root: {inst.rootSymbol} | Multiplier: {inst.multiplier} |
                      Tick size: {inst.tickSize ?? "—"}
                    </div>
                  </div>
                  <div className="item-actions">
                    <button
                      type="button"
                      className="small-button"
                      aria-label={`Edit instrument ${inst.symbol}`}
                      onClick={() =>
                        isEditing ? cancelEditing() : startEditing(inst)
                      }
                      disabled={loading}
                    >
                      {isEditing ? "Cancel" : "Edit"}
                    </button>
                    <button
                      type="button"
                      className="small-button small-button-danger"
                      aria-label={`Delete instrument ${inst.symbol}`}
                      onClick={() => onDeleteInstrument(inst.symbol)}
                      disabled={loading}
                    >
                      Delete
                    </button>
                  </div>
                </div>

                {isEditing && (
                  <form
                    className="inline-edit-form"
                    aria-label={`Edit instrument form ${inst.symbol}`}
                    onSubmit={handleSubmitUpdate}
                  >
                    <input
                      aria-label="Edit Instrument Root Symbol"
                      type="text"
                      placeholder="Root Symbol"
                      value={editRootSymbol}
                      onChange={(event) =>
                        setEditRootSymbol(event.target.value)
                      }
                      required
                    />
                    <input
                      aria-label="Edit Instrument Name"
                      type="text"
                      placeholder="Name"
                      value={editName}
                      onChange={(event) => setEditName(event.target.value)}
                      required
                    />
                    <select
                      aria-label="Edit Instrument Asset Class"
                      value={editAssetClass}
                      onChange={(event) =>
                        setEditAssetClass(event.target.value as AssetClass)
                      }
                    >
                      {ASSET_CLASSES.map((cls) => (
                        <option key={cls} value={cls}>
                          {cls}
                        </option>
                      ))}
                    </select>
                    <input
                      aria-label="Edit Instrument Currency"
                      type="text"
                      placeholder="Currency"
                      value={editCurrency}
                      onChange={(event) => setEditCurrency(event.target.value)}
                      required
                    />
                    <input
                      aria-label="Edit Instrument Multiplier"
                      type="text"
                      inputMode="decimal"
                      placeholder="Multiplier"
                      value={editMultiplier}
                      onChange={(event) =>
                        setEditMultiplier(event.target.value)
                      }
                      required
                    />
                    <input
                      aria-label="Edit Instrument Tick Size"
                      type="text"
                      inputMode="decimal"
                      placeholder="Tick Size (optional)"
                      value={editTickSize}
                      onChange={(event) => setEditTickSize(event.target.value)}
                    />
                    <div className="item-actions">
                      <button
                        type="submit"
                        className="primary-button"
                        disabled={loading}
                      >
                        Save Instrument
                      </button>
                      <button
                        type="button"
                        className="small-button"
                        onClick={cancelEditing}
                        disabled={loading}
                      >
                        Cancel Edit
                      </button>
                    </div>
                  </form>
                )}
              </li>
            );
          })}
        </ul>
      )}

      {(invalidatedRisksLoaded || invalidatedRisks.length > 0) && (
        <div
          className="preview-table-block"
          aria-label="Invalidated trade risks"
        >
          <h3>Invalidated Trade Risks ({invalidatedRisks.length})</h3>
          <p className="muted-line">
            Stored trade risks whose original opening trade was removed or
            materially changed (for example after undoing an import batch).
            Remove invalidated risks before changing an instrument&apos;s
            currency.
          </p>
          {invalidatedRisks.length === 0 ? (
            <p className="empty-state">No invalidated trade risks stored.</p>
          ) : (
            <ul className="account-list">
              {invalidatedRisks.map((risk) => {
                const riskKey = tradeIdentityKey(risk.tradeIdentity);
                const isRemoving = removingInvalidatedRiskKey === riskKey;
                return (
                  <li key={riskKey} className="account-item-block">
                    <div className="account-item">
                      <div>
                        <strong>{risk.accountId}</strong> ·{" "}
                        <strong>{risk.contract}</strong>{" "}
                        <span className="pill pill-muted">invalidated</span>{" "}
                        <span className="pill">
                          {risk.initialRisk !== null
                            ? `${risk.initialRisk} ${risk.currency}`
                            : `Unset (${risk.currency})`}
                        </span>
                        <div className="muted-line mono-cell">
                          Opening fill {risk.openingFillId} (
                          {risk.tradeIdentity.openingSide}{" "}
                          {formatLegRole(risk.tradeIdentity.openingRole)} qty{" "}
                          {risk.tradeIdentity.openingQuantity})
                        </div>
                      </div>
                      <div className="item-actions">
                        <button
                          type="button"
                          className="small-button small-button-danger"
                          aria-label={`Remove invalidated risk for ${risk.accountId} ${risk.contract} ${risk.openingFillId}`}
                          onClick={() =>
                            onRemoveInvalidatedRisk(risk.tradeIdentity)
                          }
                          disabled={
                            loading || removingInvalidatedRiskKey !== null
                          }
                        >
                          {isRemoving
                            ? "Removing..."
                            : "Remove Invalidated Risk"}
                        </button>
                      </div>
                    </div>
                  </li>
                );
              })}
            </ul>
          )}
        </div>
      )}
    </section>
  );
}
