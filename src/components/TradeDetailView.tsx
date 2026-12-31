import { FormEvent, useEffect, useMemo, useState } from "react";
import {
  SetTradeNoteInput,
  TagRecord,
  Trade,
  TradeAnnotations,
  TradeIdentity,
  TradeRiskInput,
  TradeTagMutationInput,
  decimalSign,
  formatLegRole,
  formatMonetaryAmount,
  formatOptionalDecimal,
  formatOptionalMonetaryAmount,
  formatRMultiple,
  tradeIdentitiesEqual,
  tradeIdentityFromTrade,
  tradeIdentityKey,
} from "../ipc";
import { SafeMarkdown } from "../safeMarkdown";

type NoteDisplayMode = "plain" | "markdown";

export interface TradeDetailViewProps {
  trade: Trade | null;
  expectedIdentity: TradeIdentity | null;
  annotations: TradeAnnotations | null;
  annotationsLoading: boolean;
  availableTags: TagRecord[];
  loading: boolean;
  savingRisk: boolean;
  mutatingAnnotations: boolean;
  onClose: () => void;
  onSetTradeRisk: (input: TradeRiskInput) => Promise<void>;
  onDeleteTradeRisk: (expectedIdentity: TradeIdentity) => Promise<void>;
  onAttachTag: (input: TradeTagMutationInput) => Promise<void>;
  onDetachTag: (input: TradeTagMutationInput) => Promise<void>;
  onSaveNote: (input: SetTradeNoteInput) => Promise<void>;
  onDeleteNote: (expectedIdentity: TradeIdentity) => Promise<void>;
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
  annotations,
  annotationsLoading,
  availableTags,
  loading,
  savingRisk,
  mutatingAnnotations,
  onClose,
  onSetTradeRisk,
  onDeleteTradeRisk,
  onAttachTag,
  onDetachTag,
  onSaveNote,
  onDeleteNote,
}: TradeDetailViewProps) {
  const rawTradeIdentity = trade ? tradeIdentityFromTrade(trade) : null;
  const rawAccountId = rawTradeIdentity?.accountId ?? null;
  const rawContract = rawTradeIdentity?.contract ?? null;
  const rawOpeningFillId = rawTradeIdentity?.openingFillId ?? null;
  const rawOpeningSide = rawTradeIdentity?.openingSide ?? null;
  const rawOpeningRole = rawTradeIdentity?.openingRole ?? null;
  const rawOpeningQuantity = rawTradeIdentity?.openingQuantity ?? null;
  const rawCurrency = rawTradeIdentity?.currency ?? null;

  const tradeIdentity = useMemo<TradeIdentity | null>(() => {
    if (
      rawAccountId === null ||
      rawContract === null ||
      rawOpeningFillId === null ||
      rawOpeningSide === null ||
      rawOpeningRole === null ||
      rawOpeningQuantity === null ||
      rawCurrency === null
    ) {
      return null;
    }
    return {
      accountId: rawAccountId,
      contract: rawContract,
      openingFillId: rawOpeningFillId,
      openingSide: rawOpeningSide,
      openingRole: rawOpeningRole,
      openingQuantity: rawOpeningQuantity,
      currency: rawCurrency,
    };
  }, [
    rawAccountId,
    rawContract,
    rawOpeningFillId,
    rawOpeningSide,
    rawOpeningRole,
    rawOpeningQuantity,
    rawCurrency,
  ]);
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

  const annotationsIdentityKey = annotations
    ? tradeIdentityKey(annotations.tradeIdentity)
    : null;
  const annotationsMatchActiveTrade =
    identityMatches &&
    annotationsIdentityKey !== null &&
    annotationsIdentityKey === activeIdentityKey;
  const matchedAnnotations = annotationsMatchActiveTrade ? annotations : null;
  const matchedNote =
    matchedAnnotations?.note &&
    tradeIdentity &&
    matchedAnnotations.note.accountId === tradeIdentity.accountId &&
    matchedAnnotations.note.contract === tradeIdentity.contract &&
    matchedAnnotations.note.openingFillId === tradeIdentity.openingFillId
      ? matchedAnnotations.note
      : null;

  const [riskDraftState, setRiskDraftState] = useState<{
    identityKey: string | null;
    value: string;
  }>({
    identityKey: activeIdentityKey,
    value: trade?.initialRisk ?? "",
  });

  const savedNoteBody = matchedNote?.body ?? "";
  const savedNoteUpdatedAt = matchedNote?.updatedAtUtc ?? null;
  const [noteDraftState, setNoteDraftState] = useState<{
    identityKey: string | null;
    identity: TradeIdentity | null;
    value: string;
  }>({
    identityKey: annotationsMatchActiveTrade ? activeIdentityKey : null,
    identity: annotationsMatchActiveTrade ? tradeIdentity : null,
    value: savedNoteBody,
  });
  const [noteDisplayMode, setNoteDisplayMode] =
    useState<NoteDisplayMode>("plain");
  const [selectedTagIdToAttach, setSelectedTagIdToAttach] =
    useState<string>("");

  useEffect(() => {
    setRiskDraftState({
      identityKey: activeIdentityKey,
      value: trade?.initialRisk ?? "",
    });
  }, [activeIdentityKey, trade?.initialRisk]);

  useEffect(() => {
    if (!annotationsMatchActiveTrade || !tradeIdentity) {
      setNoteDraftState({
        identityKey: null,
        identity: null,
        value: "",
      });
      return;
    }
    setNoteDraftState({
      identityKey: activeIdentityKey,
      identity: tradeIdentity,
      value: savedNoteBody,
    });
  }, [
    activeIdentityKey,
    annotationsMatchActiveTrade,
    savedNoteBody,
    savedNoteUpdatedAt,
    tradeIdentity,
  ]);

  if (!trade && !loading) {
    return null;
  }

  const openingLeg = trade && trade.legs.length > 0 ? trade.legs[0] : null;
  const riskDraft =
    riskDraftState.identityKey === activeIdentityKey
      ? riskDraftState.value
      : (trade?.initialRisk ?? "");
  const noteDraft =
    annotationsMatchActiveTrade &&
    noteDraftState.identityKey === activeIdentityKey
      ? noteDraftState.value
      : savedNoteBody;

  const attachedTags = matchedAnnotations?.tags ?? [];
  const attachedTagIds = new Set(attachedTags.map((tag) => tag.tagId));
  const attachableTags = availableTags.filter(
    (tag) => !attachedTagIds.has(tag.tagId),
  );
  const effectiveTagIdToAttach = attachableTags.some(
    (tag) => String(tag.tagId) === selectedTagIdToAttach,
  )
    ? selectedTagIdToAttach
    : attachableTags.length > 0
      ? String(attachableTags[0].tagId)
      : "";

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

  async function handleAttachTag(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (
      !trade ||
      !tradeIdentity ||
      !identityMatches ||
      !annotationsMatchActiveTrade ||
      !effectiveTagIdToAttach
    ) {
      return;
    }
    const tagId = Number(effectiveTagIdToAttach);
    if (!Number.isSafeInteger(tagId) || tagId <= 0) {
      return;
    }
    await onAttachTag({
      expectedIdentity: tradeIdentity,
      tagId,
    });
  }

  async function handleDetachTag(tagId: number) {
    if (
      !trade ||
      !tradeIdentity ||
      !identityMatches ||
      !annotationsMatchActiveTrade
    ) {
      return;
    }
    await onDetachTag({
      expectedIdentity: tradeIdentity,
      tagId,
    });
  }

  async function handleSaveNote(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (
      !trade ||
      !tradeIdentity ||
      !identityMatches ||
      !annotationsMatchActiveTrade ||
      noteDraftState.identityKey !== activeIdentityKey ||
      !noteDraftState.identity ||
      !tradeIdentitiesEqual(noteDraftState.identity, tradeIdentity) ||
      !noteDraftState.value.trim()
    ) {
      return;
    }
    await onSaveNote({
      expectedIdentity: noteDraftState.identity,
      body: noteDraftState.value,
    });
  }

  async function handleClearNote() {
    if (
      !trade ||
      !tradeIdentity ||
      !identityMatches ||
      !annotationsMatchActiveTrade
    ) {
      return;
    }
    await onDeleteNote(tradeIdentity);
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
          disabled={savingRisk || mutatingAnnotations}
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

          {openingLeg && (
            <div className="trade-annotations-grid">
              <div
                className="summary-card trade-tags-card"
                role="region"
                aria-label="Trade tags"
              >
                <div className="annotation-card-header">
                  <div>
                    <strong>Trade Tags</strong>
                    <div className="muted-line">
                      Bound to stable opening fill {openingLeg.fillId}. Survives
                      recalculation, batch undo, and instrument updates.
                    </div>
                  </div>
                </div>

                {annotationsLoading && !matchedAnnotations ? (
                  <p className="muted-line">Loading tags...</p>
                ) : attachedTags.length === 0 ? (
                  <p className="muted-line">No tags attached to this trade.</p>
                ) : (
                  <div className="attached-tags-list">
                    {attachedTags.map((tag) => (
                      <span key={tag.tagId} className="tag-chip">
                        <span className="pill pill-tag">{tag.name}</span>
                        <button
                          type="button"
                          className="tag-chip-remove"
                          aria-label={`Remove tag ${tag.name}`}
                          onClick={() => void handleDetachTag(tag.tagId)}
                          disabled={
                            mutatingAnnotations ||
                            !identityMatches ||
                            !annotationsMatchActiveTrade
                          }
                        >
                          Remove
                        </button>
                      </span>
                    ))}
                  </div>
                )}

                {attachableTags.length > 0 ? (
                  <form
                    className="tag-attach-form"
                    aria-label="Attach tag to trade"
                    onSubmit={handleAttachTag}
                  >
                    <select
                      aria-label="Add tag to trade"
                      value={effectiveTagIdToAttach}
                      onChange={(event) =>
                        setSelectedTagIdToAttach(event.target.value)
                      }
                      disabled={
                        mutatingAnnotations ||
                        !identityMatches ||
                        !annotationsMatchActiveTrade
                      }
                    >
                      {attachableTags.map((tag) => (
                        <option key={tag.tagId} value={String(tag.tagId)}>
                          {tag.name}
                        </option>
                      ))}
                    </select>
                    <button
                      type="submit"
                      className="secondary-button"
                      disabled={
                        mutatingAnnotations ||
                        !identityMatches ||
                        !annotationsMatchActiveTrade ||
                        !effectiveTagIdToAttach
                      }
                    >
                      Attach Tag
                    </button>
                  </form>
                ) : availableTags.length === 0 ? (
                  <p className="muted-line">
                    Create reusable tags in <a href="#tags">Tags</a> to attach
                    them here.
                  </p>
                ) : (
                  <p className="muted-line">
                    All available tags are already attached to this trade.
                  </p>
                )}
              </div>

              <div
                className="summary-card trade-note-card"
                role="region"
                aria-label="Trade note"
              >
                <div className="annotation-card-header">
                  <div>
                    <strong>Trade Note</strong>
                    <div className="muted-line">
                      Rendered as React-escaped text by default, or as safe
                      Markdown with no raw HTML execution.
                    </div>
                  </div>
                  <div
                    className="note-format-toggle"
                    role="group"
                    aria-label="Note display format"
                  >
                    <button
                      type="button"
                      className={`small-button${noteDisplayMode === "plain" ? " is-active-filter" : ""}`}
                      aria-pressed={noteDisplayMode === "plain"}
                      onClick={() => setNoteDisplayMode("plain")}
                    >
                      Plain text
                    </button>
                    <button
                      type="button"
                      className={`small-button${noteDisplayMode === "markdown" ? " is-active-filter" : ""}`}
                      aria-pressed={noteDisplayMode === "markdown"}
                      onClick={() => setNoteDisplayMode("markdown")}
                    >
                      Safe Markdown
                    </button>
                  </div>
                </div>

                <div
                  className="trade-note-display"
                  data-testid="trade-note-display"
                >
                  {annotationsLoading && !matchedAnnotations ? (
                    <p className="muted-line">Loading note...</p>
                  ) : matchedNote ? (
                    <>
                      {noteDisplayMode === "plain" ? (
                        <div className="trade-note-plain">
                          {matchedNote.body}
                        </div>
                      ) : (
                        <SafeMarkdown content={matchedNote.body} />
                      )}
                      <div className="muted-line note-timestamp">
                        Updated {matchedNote.updatedAtUtc}
                      </div>
                    </>
                  ) : (
                    <p className="muted-line">
                      No note saved for this trade yet.
                    </p>
                  )}
                </div>

                <form
                  className="trade-note-form"
                  aria-label="Trade note editor"
                  onSubmit={handleSaveNote}
                >
                  <textarea
                    aria-label="Trade note"
                    rows={4}
                    placeholder="Write trade observations, setup review, or safe Markdown..."
                    value={noteDraft}
                    onChange={(event) => {
                      if (
                        !tradeIdentity ||
                        !identityMatches ||
                        !annotationsMatchActiveTrade
                      ) {
                        return;
                      }
                      setNoteDraftState({
                        identityKey: activeIdentityKey,
                        identity: tradeIdentity,
                        value: event.target.value,
                      });
                    }}
                    disabled={
                      mutatingAnnotations ||
                      !identityMatches ||
                      !annotationsMatchActiveTrade
                    }
                  />
                  <div className="item-actions">
                    <button
                      type="submit"
                      className="secondary-button"
                      disabled={
                        mutatingAnnotations ||
                        !identityMatches ||
                        !annotationsMatchActiveTrade ||
                        !noteDraft.trim()
                      }
                    >
                      {mutatingAnnotations ? "Saving..." : "Save Note"}
                    </button>
                    {matchedNote && (
                      <button
                        type="button"
                        className="small-button small-button-danger"
                        onClick={() => void handleClearNote()}
                        disabled={
                          mutatingAnnotations ||
                          !identityMatches ||
                          !annotationsMatchActiveTrade
                        }
                      >
                        Clear Note
                      </button>
                    )}
                  </div>
                </form>
              </div>
            </div>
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
