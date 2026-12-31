import {
  AccountRecord,
  InstrumentRecord,
  SortDirection,
  TagFilterMode,
  TagRecord,
  TradeIdentity,
  TradeLogEntry,
  TradeLogPage,
  TradeLogQuery,
  TradeSortField,
  TradeStatus,
  decimalSign,
  formatMonetaryAmount,
  formatRMultiple,
  tradeIdentityKey,
} from "../ipc";

const SORT_FIELD_OPTIONS: Array<{ value: TradeSortField; label: string }> = [
  { value: "openedAt", label: "Opened (UTC)" },
  { value: "closedAt", label: "Closed (UTC)" },
  { value: "accountId", label: "Account" },
  { value: "contract", label: "Contract" },
  { value: "side", label: "Side" },
  { value: "status", label: "Status" },
  { value: "entryQuantity", label: "Entry Qty" },
  { value: "realizedGrossPnl", label: "Gross P&L" },
  { value: "realizedCost", label: "Costs" },
  { value: "realizedNetPnl", label: "Net P&L" },
  { value: "rMultiple", label: "R-Multiple" },
];

const PAGE_SIZE_OPTIONS = [5, 10, 25, 50, 100];

export interface TradeLogViewProps {
  accounts: AccountRecord[];
  instruments: InstrumentRecord[];
  tags: TagRecord[];
  query: Required<
    Pick<TradeLogQuery, "sortBy" | "sortDirection" | "page" | "pageSize">
  > & {
    accountId: string;
    instrument: string;
    status: TradeStatus | "";
    dateFrom: string;
    dateTo: string;
    tagIds: number[];
    tagMatchMode: TagFilterMode;
  };
  pageData: TradeLogPage | null;
  queryError: string | null;
  loading: boolean;
  selectedTradeIdentity: TradeIdentity | null;
  onQueryChange: (
    patch: Partial<TradeLogViewProps["query"]>,
    resetPage?: boolean,
  ) => void;
  onRefresh: () => void;
  onResetFilters: () => void;
  onSelectTrade: (identity: TradeIdentity) => void;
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

function monetaryToneClass(
  amount: TradeLogEntry["realizedNetPnl"],
  colorBySign: boolean,
): string {
  if (amount.state === "unknown") {
    return "value-unknown";
  }
  if (!colorBySign) {
    return "";
  }
  return pnlToneClass(amount.value);
}

function rToneClass(r: TradeLogEntry["rMultiple"]): string {
  if (r.state === "unknown") {
    return "value-unknown";
  }
  if (r.state === "notCalculable") {
    return "value-muted";
  }
  return pnlToneClass(r.value);
}

export function TradeLogView({
  accounts,
  instruments,
  tags,
  query,
  pageData,
  queryError,
  loading,
  selectedTradeIdentity,
  onQueryChange,
  onRefresh,
  onResetFilters,
  onSelectTrade,
}: TradeLogViewProps) {
  const selectedIdentityKey = selectedTradeIdentity
    ? tradeIdentityKey(selectedTradeIdentity)
    : null;
  const accountOptionsSet = new Set<string>();
  for (const account of accounts) {
    accountOptionsSet.add(account.accountId);
  }
  if (pageData) {
    for (const accountId of pageData.accountIds) {
      accountOptionsSet.add(accountId);
    }
  }
  if (query.accountId) {
    accountOptionsSet.add(query.accountId);
  }
  const accountOptions = Array.from(accountOptionsSet).sort((a, b) =>
    a.localeCompare(b),
  );

  const instrumentOptionsSet = new Set<string>();
  for (const inst of instruments) {
    instrumentOptionsSet.add(inst.symbol);
    if (inst.rootSymbol !== inst.symbol) {
      instrumentOptionsSet.add(inst.rootSymbol);
    }
  }
  if (pageData) {
    for (const contract of pageData.instruments) {
      instrumentOptionsSet.add(contract);
    }
  }
  if (query.instrument) {
    instrumentOptionsSet.add(query.instrument);
  }
  const instrumentOptions = Array.from(instrumentOptionsSet).sort((a, b) =>
    a.localeCompare(b),
  );

  const tagOptionMap = new Map<number, string>();
  for (const tag of tags) {
    tagOptionMap.set(tag.tagId, tag.name);
  }
  if (pageData) {
    for (const item of pageData.items) {
      for (const tag of item.tags ?? []) {
        if (!tagOptionMap.has(tag.tagId)) {
          tagOptionMap.set(tag.tagId, tag.name);
        }
      }
    }
  }
  const tagOptions = Array.from(tagOptionMap.entries())
    .map(([tagId, name]) => ({ tagId, name }))
    .sort(
      (a, b) =>
        a.name.toLowerCase().localeCompare(b.name.toLowerCase()) ||
        a.tagId - b.tagId,
    );

  const hasActiveFilters = Boolean(
    query.accountId ||
      query.instrument ||
      query.status ||
      query.dateFrom ||
      query.dateTo ||
      query.tagIds.length > 0,
  );

  function handleToggleTagFilter(tagId: number) {
    const exists = query.tagIds.includes(tagId);
    const nextTagIds = exists
      ? query.tagIds.filter((id) => id !== tagId)
      : [...query.tagIds, tagId];
    onQueryChange({ tagIds: nextTagIds }, true);
  }

  function handleHeaderSort(field: TradeSortField) {
    if (query.sortBy === field) {
      const nextDir: SortDirection =
        query.sortDirection === "desc" ? "asc" : "desc";
      onQueryChange({ sortDirection: nextDir }, true);
    } else {
      const defaultDir: SortDirection =
        field === "accountId" || field === "contract" || field === "side" || field === "status"
          ? "asc"
          : "desc";
      onQueryChange({ sortBy: field, sortDirection: defaultDir }, true);
    }
  }

  function renderSortButton(field: TradeSortField, label: string) {
    const isActive = query.sortBy === field;
    const indicator = isActive
      ? query.sortDirection === "asc"
        ? " ↑"
        : " ↓"
      : "";
    return (
      <button
        type="button"
        className={`table-sort-button${isActive ? " is-active" : ""}`}
        onClick={() => handleHeaderSort(field)}
        disabled={loading}
      >
        {label}
        {indicator}
      </button>
    );
  }

  const rangeStart =
    pageData && pageData.items.length > 0
      ? (pageData.page - 1) * pageData.pageSize + 1
      : 0;
  const rangeEnd =
    pageData && pageData.items.length > 0
      ? rangeStart + pageData.items.length - 1
      : 0;

  return (
    <section
      id="trade-log"
      aria-label="Trade log"
      className="panel panel-section"
    >
      <div className="section-header">
        <div>
          <h2>Trade Log</h2>
          <p className="muted-line">
            Stored trades from SQLite, calculated by filljournal-calc. Different
            accounts are always listed separately.
          </p>
        </div>
        <div className="item-actions">
          {hasActiveFilters && (
            <button
              type="button"
              className="small-button"
              onClick={onResetFilters}
              disabled={loading}
            >
              Clear Filters
            </button>
          )}
          <button
            type="button"
            className="primary-button"
            onClick={onRefresh}
            disabled={loading}
          >
            {loading
              ? "Loading..."
              : pageData || queryError
                ? "Refresh Trade Log"
                : "Load Trade Log"}
          </button>
        </div>
      </div>

      <div className="filter-grid" role="region" aria-label="Trade log filters">
        <label className="field-group">
          <span>Account</span>
          <select
            aria-label="Filter by account"
            value={query.accountId}
            onChange={(event) =>
              onQueryChange({ accountId: event.target.value }, true)
            }
            disabled={loading}
          >
            <option value="">All accounts</option>
            {accountOptions.map((id) => (
              <option key={id} value={id}>
                {id}
              </option>
            ))}
          </select>
        </label>

        <label className="field-group">
          <span>Instrument</span>
          <select
            aria-label="Filter by instrument"
            value={query.instrument}
            onChange={(event) =>
              onQueryChange({ instrument: event.target.value }, true)
            }
            disabled={loading}
          >
            <option value="">All instruments</option>
            {instrumentOptions.map((symbol) => (
              <option key={symbol} value={symbol}>
                {symbol}
              </option>
            ))}
          </select>
        </label>

        <label className="field-group">
          <span>Status</span>
          <select
            aria-label="Filter by status"
            value={query.status}
            onChange={(event) =>
              onQueryChange(
                { status: event.target.value as TradeStatus | "" },
                true,
              )
            }
            disabled={loading}
          >
            <option value="">All statuses</option>
            <option value="closed">Closed</option>
            <option value="open">Open</option>
          </select>
        </label>

        <label className="field-group">
          <span>From Date (UTC)</span>
          <input
            aria-label="Filter from date (UTC)"
            type="date"
            value={query.dateFrom}
            onChange={(event) =>
              onQueryChange({ dateFrom: event.target.value }, true)
            }
            disabled={loading}
          />
        </label>

        <label className="field-group">
          <span>To Date (UTC)</span>
          <input
            aria-label="Filter to date (UTC)"
            type="date"
            value={query.dateTo}
            onChange={(event) =>
              onQueryChange({ dateTo: event.target.value }, true)
            }
            disabled={loading}
          />
        </label>

        <label className="field-group">
          <span>Sort By</span>
          <select
            aria-label="Sort trades by"
            value={query.sortBy}
            onChange={(event) =>
              onQueryChange(
                { sortBy: event.target.value as TradeSortField },
                true,
              )
            }
            disabled={loading}
          >
            {SORT_FIELD_OPTIONS.map((opt) => (
              <option key={opt.value} value={opt.value}>
                {opt.label}
              </option>
            ))}
          </select>
        </label>

        <label className="field-group">
          <span>Direction</span>
          <select
            aria-label="Sort direction"
            value={query.sortDirection}
            onChange={(event) =>
              onQueryChange(
                { sortDirection: event.target.value as SortDirection },
                true,
              )
            }
            disabled={loading}
          >
            <option value="desc">Descending</option>
            <option value="asc">Ascending</option>
          </select>
        </label>

        <label className="field-group">
          <span>Page Size</span>
          <select
            aria-label="Trades per page"
            value={String(query.pageSize)}
            onChange={(event) =>
              onQueryChange({ pageSize: Number(event.target.value) }, true)
            }
            disabled={loading}
          >
            {PAGE_SIZE_OPTIONS.map((size) => (
              <option key={size} value={String(size)}>
                {size} per page
              </option>
            ))}
          </select>
        </label>
      </div>

      {(tagOptions.length > 0 || query.tagIds.length > 0) && (
        <div
          className="tag-filter-bar"
          role="region"
          aria-label="Filter by tags"
        >
          <span className="muted-line">Tags:</span>
          <div className="tag-filter-pills">
            {tagOptions.map((tag) => {
              const isSelected = query.tagIds.includes(tag.tagId);
              return (
                <button
                  key={tag.tagId}
                  type="button"
                  aria-pressed={isSelected}
                  className={`tag-filter-pill${isSelected ? " is-active" : ""}`}
                  onClick={() => handleToggleTagFilter(tag.tagId)}
                  disabled={loading}
                >
                  {tag.name}
                </button>
              );
            })}
          </div>
          {query.tagIds.length >= 2 && (
            <label className="tag-match-select">
              <span className="muted-line">Match</span>
              <select
                aria-label="Tag match mode"
                value={query.tagMatchMode}
                onChange={(event) =>
                  onQueryChange(
                    { tagMatchMode: event.target.value as TagFilterMode },
                    true,
                  )
                }
                disabled={loading}
              >
                <option value="all">All selected tags</option>
                <option value="any">Any selected tag</option>
              </select>
            </label>
          )}
        </div>
      )}

      {queryError && !pageData ? (
        <div role="status" className="panel panel-error">
          <strong>Trade log query failed:</strong> {queryError}. Adjust or clear
          the filters to load matching trades.
        </div>
      ) : !pageData ? (
        <p className="empty-state">
          Load the trade log to browse stored trades with server-side
          pagination, exact decimal sorting, and account/instrument/date
          filtering.
        </p>
      ) : (
        <>
          <div className="trade-log-meta">
            <span className="muted-line">
              {pageData.totalItems === 0
                ? "0 matching trades"
                : `Showing ${rangeStart}–${rangeEnd} of ${pageData.totalItems} trade(s)`}
            </span>
            {pageData.accountIds.length > 0 && (
              <div className="account-pills-bar" aria-label="Accounts in view">
                <span className="muted-line">Accounts in result:</span>
                {pageData.accountIds.map((accId) => {
                  const isFiltered = query.accountId === accId;
                  return (
                    <button
                      key={accId}
                      type="button"
                      className={`account-filter-pill${isFiltered ? " is-active" : ""}`}
                      onClick={() =>
                        onQueryChange(
                          { accountId: isFiltered ? "" : accId },
                          true,
                        )
                      }
                      disabled={loading}
                    >
                      {accId}
                    </button>
                  );
                })}
              </div>
            )}
          </div>

          {pageData.items.length === 0 ? (
            <p className="empty-state">
              No stored trades match the active filters.
            </p>
          ) : (
            <div className="table-scroll">
              <table className="trades-table trade-log-table" aria-label="Stored trades">
                <thead>
                  <tr>
                    <th>{renderSortButton("accountId", "Account")}</th>
                    <th>{renderSortButton("contract", "Contract")}</th>
                    <th>{renderSortButton("side", "Side")}</th>
                    <th>{renderSortButton("status", "Status")}</th>
                    <th>{renderSortButton("openedAt", "Opened (UTC)")}</th>
                    <th>{renderSortButton("closedAt", "Closed (UTC)")}</th>
                    <th className="num-col">
                      {renderSortButton("entryQuantity", "Qty")}
                    </th>
                    <th className="num-col">Avg Entry</th>
                    <th className="num-col">Avg Exit</th>
                    <th className="num-col">Execs</th>
                    <th className="num-col">
                      {renderSortButton("realizedGrossPnl", "Gross P&L")}
                    </th>
                    <th className="num-col">
                      {renderSortButton("realizedCost", "Costs")}
                    </th>
                    <th className="num-col">
                      {renderSortButton("realizedNetPnl", "Net P&L")}
                    </th>
                    <th className="num-col">
                      {renderSortButton("rMultiple", "R")}
                    </th>
                    <th>Tags &amp; Notes</th>
                    <th>Detail</th>
                  </tr>
                </thead>
                <tbody>
                  {pageData.items.map((trade) => {
                    const entryIdentity = trade.tradeIdentity;
                    const entryIdentityKey = tradeIdentityKey(entryIdentity);
                    const isSelected = selectedIdentityKey === entryIdentityKey;
                    return (
                      <tr
                        key={entryIdentityKey}
                        className={`trade-row${isSelected ? " is-selected" : ""}`}
                        aria-selected={isSelected}
                        onClick={() => {
                          if (!loading) {
                            onSelectTrade(entryIdentity);
                          }
                        }}
                      >
                        <td>
                          <span className="pill pill-account">
                            {trade.accountId}
                          </span>
                        </td>
                        <td>
                          <strong>{trade.contract}</strong>
                          {trade.instrument !== trade.contract && (
                            <div className="cell-subline">{trade.instrument}</div>
                          )}
                        </td>
                        <td>
                          <span
                            className={`pill ${
                              trade.side === "long" ? "pill-long" : "pill-short"
                            }`}
                          >
                            {trade.side}
                          </span>
                        </td>
                        <td>
                          <span
                            className={`pill ${
                              trade.status === "open"
                                ? "pill-open"
                                : "pill-muted"
                            }`}
                          >
                            {trade.status}
                          </span>
                        </td>
                        <td className="mono-cell">{trade.openedAt}</td>
                        <td className="mono-cell">
                          {trade.closedAt ?? "Open"}
                        </td>
                        <td className="num-col mono-cell">
                          {trade.entryQuantity}
                          {trade.status === "open" && (
                            <div className="cell-subline">
                              open {trade.openQuantity}
                            </div>
                          )}
                        </td>
                        <td className="num-col mono-cell decimal-wrap-cell">
                          {trade.averageEntryPrice}
                        </td>
                        <td className="num-col mono-cell decimal-wrap-cell">
                          {trade.averageExitPrice ?? "—"}
                        </td>
                        <td className="num-col mono-cell">
                          {trade.executionCount}
                        </td>
                        <td
                          className={`num-col mono-cell ${pnlToneClass(trade.realizedGrossPnl)}`}
                        >
                          {trade.realizedGrossPnl} {trade.currency}
                        </td>
                        <td
                          className={`num-col mono-cell ${monetaryToneClass(trade.realizedCost, false)}`}
                        >
                          {formatMonetaryAmount(
                            trade.realizedCost,
                            trade.currency,
                          )}
                        </td>
                        <td
                          className={`num-col mono-cell ${monetaryToneClass(trade.realizedNetPnl, true)}`}
                        >
                          {formatMonetaryAmount(
                            trade.realizedNetPnl,
                            trade.currency,
                          )}
                        </td>
                        <td
                          className={`num-col mono-cell decimal-wrap-cell ${rToneClass(trade.rMultiple)}`}
                        >
                          {formatRMultiple(trade.rMultiple)}
                        </td>
                        <td>
                          {(trade.tags && trade.tags.length > 0) ||
                          trade.hasNote ? (
                            <div className="trade-annotations-cell">
                              {(trade.tags ?? []).map((tag) => (
                                <span
                                  key={tag.tagId}
                                  className="pill pill-tag"
                                >
                                  {tag.name}
                                </span>
                              ))}
                              {trade.hasNote && (
                                <span className="pill pill-note">Note</span>
                              )}
                            </div>
                          ) : (
                            <span className="muted-line">—</span>
                          )}
                        </td>
                        <td>
                          <button
                            type="button"
                            className="small-button"
                            aria-label={`Inspect trade ${trade.tradeId}`}
                            disabled={loading}
                            onClick={(event) => {
                              event.stopPropagation();
                              onSelectTrade(entryIdentity);
                            }}
                          >
                            {isSelected ? "Viewing" : "Inspect"}
                          </button>
                        </td>
                      </tr>
                    );
                  })}
                </tbody>
              </table>
            </div>
          )}

          <nav
            className="pagination-bar"
            aria-label="Trade log pagination"
          >
            <span className="muted-line">
              Page {pageData.totalPages === 0 ? 0 : pageData.page} of{" "}
              {pageData.totalPages} ({pageData.totalItems} total)
            </span>
            <div className="item-actions">
              <button
                type="button"
                className="small-button"
                onClick={() => onQueryChange({ page: 1 }, false)}
                disabled={loading || !pageData.hasPreviousPage}
              >
                First
              </button>
              <button
                type="button"
                className="small-button"
                onClick={() =>
                  onQueryChange({ page: Math.max(1, pageData.page - 1) }, false)
                }
                disabled={loading || !pageData.hasPreviousPage}
              >
                Previous
              </button>
              <button
                type="button"
                className="small-button"
                onClick={() => onQueryChange({ page: pageData.page + 1 }, false)}
                disabled={loading || !pageData.hasNextPage}
              >
                Next
              </button>
              <button
                type="button"
                className="small-button"
                onClick={() =>
                  onQueryChange({ page: pageData.totalPages }, false)
                }
                disabled={loading || !pageData.hasNextPage}
              >
                Last
              </button>
            </div>
          </nav>
        </>
      )}
    </section>
  );
}
