import { FormEvent, useEffect, useState } from "react";
import {
  Trade,
  TradeIdentity,
  TradeRiskInput,
  decimalSign,
  formatLegRole,
  formatMonetaryAmount,
  formatOptionalDecimal,
  formatOptionalMonetaryAmount,
  formatRMultiple,
  tradeIdentityFromTrade,
  tradeIdentityKey,
} from "../ipc";

export interface TradeDetailViewProps {
  trade: Trade | null;
  expectedIdentity: TradeIdentity | null;
  loading: boolean;
  savingRisk: boolean;
  onClose: () => void;
  onSetTradeRisk: (input: TradeRiskInput) => Promise<void>;
  onDeleteTradeRisk: (expectedIdentity: TradeIdentity) => Promise<void>;
}

function toneForDecimal(value: string): string {
  const sign = decimalSign(value);
  if (sign === "positive") {
    return "value-positive";
  }
  if (sign === "negative") {
    return "value-negative";
  }
  return "value-neutral";
}

export function TradeDetailView({
  trade,
  expectedIdentity,
  loading,
  savingRisk,
  onClose,
  onSetTradeRisk,
  onDeleteTradeRisk,
}: TradeDetailViewProps) {
  const tradeIdentity = trade ? tradeIdentityFromTrade(trade) : null;
  const activeIdentityKey = tradeIdentity
    ? tradeIdentityKey(tradeIdentity)
    : null;
  const expectedIdentityKey = expectedIdentity
    ? tradeIdentityKey(expectedIdentity)
    : null;
  const identityMatches =
    activeIdentityKey !== null &&
    expectedIdentityKey !== null &&
    activeIdentityKey === expectedIdentityKey;

  const [riskDraftState, setRiskDraftState] = useState<{
    identityKey: string | null;
    value: string;
  }>({
    identityKey: activeIdentityKey,
    value: trade?.initialRisk ?? "",
  });

  useEffect(() => {
    setRiskDraftState({
      identityKey: activeIdentityKey,
      value: trade?.initialRisk ?? "",
    });
  }, [activeIdentityKey, trade?.initialRisk]);

  if (!trade && !loading) {
    return null;
  }

  const openingLeg = trade && trade.legs.length > 0 ? trade.legs[0] : null;
  const riskDraft =
    riskDraftState.identityKey === activeIdentityKey
      ? riskDraftState.value
      : (trade?.initialRisk ?? "");

  async function handleSaveRisk(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (
      !trade ||
      !tradeIdentity ||
      !identityMatches ||
      riskDraftState.identityKey !== activeIdentityKey
    ) {
      return;
    }
    const trimmed = riskDraft.trim();
    await onSetTradeRisk({
      expectedIdentity: tradeIdentity,
      initialRisk: trimmed ? trimmed : null,
    });
  }

  async function handleClearRisk() {
    if (!trade || !tradeIdentity || !identityMatches) {
      return;
    }
    await onDeleteTradeRisk(tradeIdentity);
  }

  return (
    <section
      id="trade-detail"
      aria-label="Trade detail"
      className="panel panel-detail"
    >
      <div className="section-header">
        <div>
          <h2>
            Trade Detail
            {trade ? ` — ${trade.accountId} · ${trade.contract}` : ""}
          </h2>
          {trade && (
            <div className="detail-badges">
              <span className="pill pill-account">{trade.accountId}</span>
              <span
                className={`pill ${
                  trade.side === "long" ? "pill-long" : "pill-short"
                }`}
              >
                {trade.side}
              </span>
              <span
                className={`pill ${
                  trade.status === "open" ? "pill-open" : "pill-muted"
                }`}
              >
                {trade.status}
              </span>
              <span className="pill">{trade.currency}</span>
              <span className="pill pill-muted">
                Multiplier {trade.contractMultiplier}
              </span>
              <span className="muted-line mono-cell">{trade.tradeId}</span>
            </div>
          )}
        </div>
        <button
          type="button"
          className="secondary-button"
          onClick={onClose}
          disabled={savingRisk}
        >
          Close Detail
        </button>
      </div>

      {loading && !trade ? (
        <p className="empty-state">Loading trade detail from Rust...</p>
      ) : trade ? (
        <div className="detail-body">
          {(trade.hasMissingCost || trade.hasMissingFee) && (
            <div role="status" className="panel panel-warning detail-callout">
              <strong>Missing Execution Cost Preserved:</strong> One or more
              executions omitted a commission or fee. The Rust core
              (filljournal-calc) keeps affected costs, realized net P&amp;L, and
              R-multiple explicitly <strong>Unknown</strong> rather than
              coercing missing values to zero.
            </div>
          )}

          <div className="detail-metrics-grid">
            <div className="summary-card">
              <strong>Realized P&amp;L (Rust Core)</strong>
              <div className="metric-row">
                <span>Gross P&amp;L</span>
                <span
                  className={`mono-cell ${toneForDecimal(trade.realizedGrossPnl)}`}
                >
                  {trade.realizedGrossPnl} {trade.currency}
                </span>
              </div>
              <div className="metric-row">
                <span>Net P&amp;L</span>
                <span
                  className={`mono-cell ${
                    trade.realizedNetPnl.state === "known"
                      ? toneForDecimal(trade.realizedNetPnl.value)
                      : "value-unknown"
                  }`}
                >
                  {formatMonetaryAmount(trade.realizedNetPnl, trade.currency)}
                </span>
              </div>
            </div>

            <div className="summary-card">
              <strong>Allocated Realized Costs</strong>
              <div className="metric-row">
                <span>Commission</span>
                <span
                  className={`mono-cell ${
                    trade.realizedCommission.state === "unknown"
                      ? "value-unknown"
                      : ""
                  }`}
                >
                  {formatMonetaryAmount(
                    trade.realizedCommission,
                    trade.currency,
                  )}
                </span>
              </div>
              <div className="metric-row">
                <span>Fee</span>
                <span
                  className={`mono-cell ${
                    trade.realizedFee.state === "unknown" ? "value-unknown" : ""
                  }`}
                >
                  {formatMonetaryAmount(trade.realizedFee, trade.currency)}
                </span>
              </div>
              <div className="metric-row">
                <span>Total Realized Cost</span>
                <span
                  className={`mono-cell ${
                    trade.realizedCost.state === "unknown"
                      ? "value-unknown"
                      : ""
                  }`}
                >
                  {formatMonetaryAmount(trade.realizedCost, trade.currency)}
                </span>
              </div>
            </div>

            <div className="summary-card">
              <strong>Risk &amp; R-Multiple</strong>
              <div className="metric-row">
                <span>Initial Risk</span>
                <span className="mono-cell">
                  {trade.initialRisk !== null
                    ? `${trade.initialRisk} ${trade.currency}`
                    : "Not set"}
                </span>
              </div>
              <div className="metric-row">
                <span>R-Multiple</span>
                <span
                  className={`mono-cell ${
                    trade.rMultiple.state === "calculated"
                      ? toneForDecimal(trade.rMultiple.value)
                      : trade.rMultiple.state === "unknown"
                        ? "value-unknown"
                        : "value-muted"
                  }`}
                >
                  {formatRMultiple(trade.rMultiple)}
                </span>
              </div>
            </div>

            <div className="summary-card">
              <strong>Execution Summary</strong>
              <div className="metric-row">
                <span>Instrument</span>
                <span className="mono-cell">{trade.instrument}</span>
              </div>
              <div className="metric-row">
                <span>Opened (UTC)</span>
                <span className="mono-cell">{trade.openedAt}</span>
              </div>
              <div className="metric-row">
                <span>Closed (UTC)</span>
                <span className="mono-cell">
                  {trade.closedAt ?? "Still open"}
                </span>
              </div>
            </div>

            <div className="summary-card">
              <strong>Quantities &amp; Prices</strong>
              <div className="metric-row">
                <span>Entry / Exit / Open / Max Qty</span>
                <span className="mono-cell">
                  {trade.entryQuantity} / {trade.exitQuantity} /{" "}
                  {trade.openQuantity} / {trade.maxQuantity}
                </span>
              </div>
              <div className="metric-row">
                <span>Avg Entry / Avg Exit</span>
                <span className="mono-cell">
                  {trade.averageEntryPrice} /{" "}
                  {trade.averageExitPrice ?? "—"}
                </span>
              </div>
              <div className="metric-row">
                <span>Entry / Exit Notional</span>
                <span className="mono-cell">
                  {trade.entryNotional} {trade.currency} / {trade.exitNotional}{" "}
                  {trade.currency}
                </span>
              </div>
            </div>

            {trade.status === "open" && (
              <div className="summary-card">
                <strong>Open Carrying Position</strong>
                <div className="metric-row">
                  <span>Open Avg Entry</span>
                  <span className="mono-cell">
                    {trade.openAverageEntryPrice ?? "—"}
                  </span>
                </div>
                <div className="metric-row">
                  <span>Open Commission / Fee</span>
                  <span className="mono-cell">
                    {formatMonetaryAmount(trade.openCommission, trade.currency)}{" "}
                    / {formatMonetaryAmount(trade.openFee, trade.currency)}
                  </span>
                </div>
                <div className="metric-row">
                  <span>Open Total Cost</span>
                  <span className="mono-cell">
                    {formatMonetaryAmount(trade.openCost, trade.currency)}
                  </span>
                </div>
              </div>
            )}
          </div>

          {openingLeg && (
            <form
              className="risk-editor-form"
              aria-label="Trade initial risk"
              onSubmit={handleSaveRisk}
            >
              <div className="risk-editor-copy">
                <strong>Initial Monetary Risk ({trade.currency})</strong>
                <span className="muted-line">
                  Anchored to opening fill {openingLeg.fillId}. Saving triggers
                  recalculation in Rust (filljournal-calc).
                </span>
              </div>
              <div className="risk-editor-controls">
                <input
                  aria-label="Initial Risk"
                  type="text"
                  inputMode="decimal"
                  placeholder={`e.g. 25.00 (${trade.currency})`}
                  value={riskDraft}
                  onChange={(event) =>
                    setRiskDraftState({
                      identityKey: activeIdentityKey,
                      value: event.target.value,
                    })
                  }
                  disabled={savingRisk || !identityMatches}
                />
                <button
                  type="submit"
                  className="secondary-button"
                  disabled={savingRisk || !identityMatches || !riskDraft.trim()}
                >
                  {savingRisk ? "Saving..." : "Save Risk"}
                </button>
                {trade.initialRisk !== null && (
                  <button
                    type="button"
                    className="small-button small-button-danger"
                    onClick={handleClearRisk}
                    disabled={savingRisk || !identityMatches}
                  >
                    Clear Risk
                  </button>
                )}
              </div>
            </form>
          )}

          <div className="preview-table-block">
            <h3>Executions ({trade.legs.length})</h3>
            {trade.legs.length === 0 ? (
              <p className="empty-state">No executions recorded for this trade.</p>
            ) : (
              <div className="table-scroll">
                <table
                  className="trades-table"
                  aria-label="Trade executions"
                >
                  <thead>
                    <tr>
                      <th>#</th>
                      <th>Timestamp (UTC)</th>
                      <th>Fill ID</th>
                      <th>Side</th>
                      <th>Role</th>
                      <th className="num-col">Qty</th>
                      <th className="num-col">Price</th>
                      <th className="num-col">Notional</th>
                      <th className="num-col">Pos After</th>
                      <th className="num-col">Fill Comm / Fee</th>
                      <th className="num-col">Alloc Cost</th>
                      <th className="num-col">Realized Gross</th>
                      <th className="num-col">Realized Cost</th>
                      <th className="num-col">Realized Net</th>
                    </tr>
                  </thead>
                  <tbody>
                    {trade.legs.map((leg, index) => (
                      <tr key={`${leg.fillId}-${leg.role}-${index}`}>
                        <td className="mono-cell">{index + 1}</td>
                        <td className="mono-cell">{leg.timestampUtc}</td>
                        <td className="mono-cell">
                          <strong>{leg.fillId}</strong>
                          {(leg.orderId || leg.sequence !== null) && (
                            <div className="cell-subline">
                              {leg.orderId ? `ord ${leg.orderId}` : ""}
                              {leg.orderId && leg.sequence !== null ? " · " : ""}
                              {leg.sequence !== null ? `seq ${leg.sequence}` : ""}
                            </div>
                          )}
                        </td>
                        <td>
                          <span
                            className={`pill ${
                              leg.side === "buy" ? "pill-long" : "pill-short"
                            }`}
                          >
                            {leg.side}
                          </span>
                        </td>
                        <td>{formatLegRole(leg.role)}</td>
                        <td className="num-col mono-cell">
                          {leg.quantity}
                          {leg.quantity !== leg.fillQuantity && (
                            <div className="cell-subline">
                              of {leg.fillQuantity}
                            </div>
                          )}
                        </td>
                        <td className="num-col mono-cell decimal-wrap-cell">
                          {leg.price}
                          {leg.matchedEntryPrice !== null && (
                            <div className="cell-subline">
                              entry {leg.matchedEntryPrice}
                            </div>
                          )}
                        </td>
                        <td className="num-col mono-cell">
                          {leg.notionalValue} {trade.currency}
                        </td>
                        <td className="num-col mono-cell decimal-wrap-cell">
                          {leg.positionQuantityAfter}
                          {leg.positionAverageEntryPriceAfter !== null && (
                            <div className="cell-subline">
                              @ {leg.positionAverageEntryPriceAfter}
                            </div>
                          )}
                        </td>
                        <td className="num-col mono-cell">
                          <div
                            className={
                              leg.commission === null ? "value-unknown" : ""
                            }
                          >
                            {leg.commission !== null
                              ? `${leg.commission} ${trade.currency}`
                              : "Unknown"}
                          </div>
                          <div
                            className={`cell-subline ${
                              leg.fee === null ? "value-unknown" : ""
                            }`}
                          >
                            fee:{" "}
                            {leg.fee !== null
                              ? `${leg.fee} ${trade.currency}`
                              : "Unknown"}
                          </div>
                        </td>
                        <td
                          className={`num-col mono-cell ${
                            leg.allocatedCost.state === "unknown"
                              ? "value-unknown"
                              : ""
                          }`}
                        >
                          {formatMonetaryAmount(
                            leg.allocatedCost,
                            trade.currency,
                          )}
                        </td>
                        <td
                          className={`num-col mono-cell ${
                            leg.realizedGrossPnl !== null
                              ? toneForDecimal(leg.realizedGrossPnl)
                              : ""
                          }`}
                        >
                          {formatOptionalDecimal(
                            leg.realizedGrossPnl,
                            trade.currency,
                          )}
                        </td>
                        <td
                          className={`num-col mono-cell ${
                            leg.realizedCost?.state === "unknown"
                              ? "value-unknown"
                              : ""
                          }`}
                        >
                          {formatOptionalMonetaryAmount(
                            leg.realizedCost,
                            trade.currency,
                          )}
                        </td>
                        <td
                          className={`num-col mono-cell ${
                            leg.realizedNetPnl?.state === "known"
                              ? toneForDecimal(leg.realizedNetPnl.value)
                              : leg.realizedNetPnl?.state === "unknown"
                                ? "value-unknown"
                                : ""
                          }`}
                        >
                          {formatOptionalMonetaryAmount(
                            leg.realizedNetPnl,
                            trade.currency,
                          )}
                        </td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            )}
          </div>
        </div>
      ) : null}
    </section>
  );
}
