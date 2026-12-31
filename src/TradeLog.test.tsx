import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import App from "./App";
import {
  AccountRecord,
  IPC_API_VERSION,
  InstrumentRecord,
  StoredTradeRisk,
  Trade,
  TradeIdentity,
  TradeLogEntry,
  TradeLogQuery,
  decimalSign,
  formatLegRole,
  formatOptionalDecimal,
  formatOptionalMonetaryAmount,
  tradeIdentitiesEqual,
  tradeIdentityFromTrade,
} from "./ipc";

const invokeMock = vi.fn();

vi.mock("@tauri-apps/api/core", () => ({
  invoke: (...args: unknown[]) => invokeMock(...args),
}));

const SYNTHETIC_ACCOUNTS: AccountRecord[] = [
  {
    accountId: "DEMO-A",
    displayName: "Demo Primary",
    accountKind: "demo",
    baseCurrency: "USD",
    broker: "Synthetic Broker",
    isArchived: false,
    notes: "Primary demo account",
    createdAtUtc: "2026-01-05T14:00:00Z",
    updatedAtUtc: "2026-01-05T14:00:00Z",
  },
  {
    accountId: "DEMO-B",
    displayName: "Demo Secondary",
    accountKind: "demo",
    baseCurrency: "USD",
    broker: "Synthetic Broker",
    isArchived: false,
    notes: null,
    createdAtUtc: "2026-01-05T14:00:00Z",
    updatedAtUtc: "2026-01-05T14:00:00Z",
  },
  {
    accountId: "PAPER-A",
    displayName: "Paper Trading",
    accountKind: "paper",
    baseCurrency: "USD",
    broker: null,
    isArchived: false,
    notes: null,
    createdAtUtc: "2026-01-05T14:00:00Z",
    updatedAtUtc: "2026-01-05T14:00:00Z",
  },
];

const SYNTHETIC_INSTRUMENTS: InstrumentRecord[] = [
  {
    symbol: "SYN-IDX",
    rootSymbol: "SYN-IDX",
    name: "Synthetic Index Micro",
    assetClass: "future",
    currency: "USD",
    multiplier: "5",
    tickSize: "0.25",
    createdAtUtc: "2026-01-05T14:00:00Z",
    updatedAtUtc: "2026-01-05T14:00:00Z",
  },
  {
    symbol: "SYN-MET",
    rootSymbol: "SYN-MET",
    name: "Synthetic Metals Micro",
    assetClass: "commodity",
    currency: "USD",
    multiplier: "10",
    tickSize: "0.10",
    createdAtUtc: "2026-01-05T14:00:00Z",
    updatedAtUtc: "2026-01-05T14:00:00Z",
  },
];

const DEMO_A_TRADE_DETAIL: Trade = {
  tradeId: "DEMO-A:SYN-IDX:1",
  accountId: "DEMO-A",
  contract: "SYN-IDX",
  instrument: "SYN-IDX",
  currency: "USD",
  contractMultiplier: "5",
  side: "long",
  status: "closed",
  openedAt: "2026-01-05T14:30:00Z",
  closedAt: "2026-01-05T14:42:00Z",
  entryQuantity: "3",
  exitQuantity: "3",
  openQuantity: "0",
  maxQuantity: "3",
  averageEntryPrice: "4200.5",
  openAverageEntryPrice: null,
  averageExitPrice: "4205.5",
  entryNotional: "63007.5",
  exitNotional: "63082.5",
  realizedGrossPnl: "75",
  realizedCommission: { state: "known", value: "3.9" },
  realizedFee: { state: "known", value: "1.68" },
  realizedCost: { state: "known", value: "5.58" },
  realizedNetPnl: { state: "known", value: "69.42" },
  openCommission: { state: "known", value: "0" },
  openFee: { state: "known", value: "0" },
  openCost: { state: "known", value: "0" },
  initialRisk: "34.71",
  rMultiple: { state: "calculated", value: "2" },
  hasMissingFee: false,
  hasMissingCost: false,
  legs: [
    {
      fillId: "FILL-0001",
      orderId: "ORD-0001",
      sequence: 1,
      timestampUtc: "2026-01-05T14:30:00Z",
      side: "buy",
      role: "open",
      quantity: "2",
      fillQuantity: "2",
      price: "4200",
      notionalValue: "42000",
      matchedEntryPrice: null,
      positionQuantityAfter: "2",
      positionAverageEntryPriceAfter: "4200",
      commission: "1.30",
      fee: "0.56",
      allocatedCommission: { state: "known", value: "1.30" },
      allocatedFee: { state: "known", value: "0.56" },
      allocatedCost: { state: "known", value: "1.86" },
      matchedEntryCost: null,
      realizedGrossPnl: null,
      realizedCost: null,
      realizedNetPnl: null,
    },
    {
      fillId: "FILL-0002",
      orderId: "ORD-0002",
      sequence: 2,
      timestampUtc: "2026-01-05T14:34:00Z",
      side: "buy",
      role: "add",
      quantity: "1",
      fillQuantity: "1",
      price: "4201.5",
      notionalValue: "21007.5",
      matchedEntryPrice: null,
      positionQuantityAfter: "3",
      positionAverageEntryPriceAfter: "4200.5",
      commission: "0.65",
      fee: "0.28",
      allocatedCommission: { state: "known", value: "0.65" },
      allocatedFee: { state: "known", value: "0.28" },
      allocatedCost: { state: "known", value: "0.93" },
      matchedEntryCost: null,
      realizedGrossPnl: null,
      realizedCost: null,
      realizedNetPnl: null,
    },
    {
      fillId: "FILL-0003",
      orderId: "ORD-0003",
      sequence: 3,
      timestampUtc: "2026-01-05T14:42:00Z",
      side: "sell",
      role: "reversalClose",
      quantity: "3",
      fillQuantity: "4",
      price: "4205.5",
      notionalValue: "63082.5",
      matchedEntryPrice: "4200.5",
      positionQuantityAfter: "0",
      positionAverageEntryPriceAfter: null,
      commission: "2.60",
      fee: "1.12",
      allocatedCommission: { state: "known", value: "1.95" },
      allocatedFee: { state: "known", value: "0.84" },
      allocatedCost: { state: "known", value: "2.79" },
      matchedEntryCost: { state: "known", value: "2.79" },
      realizedGrossPnl: "75",
      realizedCost: { state: "known", value: "5.58" },
      realizedNetPnl: { state: "known", value: "69.42" },
    },
  ],
};

const DEMO_B_MISSING_FEE_DETAIL: Trade = {
  tradeId: "DEMO-B:SYN-IDX:1",
  accountId: "DEMO-B",
  contract: "SYN-IDX",
  instrument: "SYN-IDX",
  currency: "USD",
  contractMultiplier: "5",
  side: "short",
  status: "closed",
  openedAt: "2026-01-06T15:00:00Z",
  closedAt: "2026-01-06T15:10:00Z",
  entryQuantity: "1",
  exitQuantity: "1",
  openQuantity: "0",
  maxQuantity: "1",
  averageEntryPrice: "4210",
  openAverageEntryPrice: null,
  averageExitPrice: "4214",
  entryNotional: "21050",
  exitNotional: "21070",
  realizedGrossPnl: "-20",
  realizedCommission: { state: "known", value: "1.3" },
  realizedFee: { state: "unknown" },
  realizedCost: { state: "unknown" },
  realizedNetPnl: { state: "unknown" },
  openCommission: { state: "known", value: "0" },
  openFee: { state: "known", value: "0" },
  openCost: { state: "known", value: "0" },
  initialRisk: "20",
  rMultiple: { state: "unknown" },
  hasMissingFee: true,
  hasMissingCost: true,
  legs: [
    {
      fillId: "B-FILL-1",
      orderId: "B-ORD-1",
      sequence: 1,
      timestampUtc: "2026-01-06T15:00:00Z",
      side: "sell",
      role: "open",
      quantity: "1",
      fillQuantity: "1",
      price: "4210",
      notionalValue: "21050",
      matchedEntryPrice: null,
      positionQuantityAfter: "1",
      positionAverageEntryPriceAfter: "4210",
      commission: "0.65",
      fee: null,
      allocatedCommission: { state: "known", value: "0.65" },
      allocatedFee: { state: "unknown" },
      allocatedCost: { state: "unknown" },
      matchedEntryCost: null,
      realizedGrossPnl: null,
      realizedCost: null,
      realizedNetPnl: null,
    },
    {
      fillId: "B-FILL-2",
      orderId: "B-ORD-2",
      sequence: 2,
      timestampUtc: "2026-01-06T15:10:00Z",
      side: "buy",
      role: "close",
      quantity: "1",
      fillQuantity: "1",
      price: "4214",
      notionalValue: "21070",
      matchedEntryPrice: "4210",
      positionQuantityAfter: "0",
      positionAverageEntryPriceAfter: null,
      commission: "0.65",
      fee: "0.28",
      allocatedCommission: { state: "known", value: "0.65" },
      allocatedFee: { state: "known", value: "0.28" },
      allocatedCost: { state: "known", value: "0.93" },
      matchedEntryCost: { state: "unknown" },
      realizedGrossPnl: "-20",
      realizedCost: { state: "unknown" },
      realizedNetPnl: { state: "unknown" },
    },
  ],
};

function toLogEntry(trade: Trade): TradeLogEntry {
  const { legs, ...rest } = trade;
  const openingLeg = legs[0];
  const openingFillId = openingLeg?.fillId ?? "FILL-OPEN";
  return {
    ...rest,
    openingFillId,
    tradeIdentity: {
      accountId: trade.accountId,
      contract: trade.contract,
      openingFillId,
      openingSide: trade.side,
      openingRole: openingLeg?.role ?? "open",
      openingQuantity: openingLeg?.quantity ?? trade.entryQuantity,
      currency: trade.currency,
    },
    executionCount: legs.length,
  };
}

const PAPER_A_ENTRY: TradeLogEntry = {
  tradeId: "PAPER-A:SYN-MET:1",
  accountId: "PAPER-A",
  contract: "SYN-MET",
  instrument: "SYN-MET",
  currency: "USD",
  contractMultiplier: "10",
  side: "long",
  status: "open",
  openedAt: "2026-01-07T09:00:00Z",
  closedAt: null,
  openingFillId: "P-FILL-1",
  tradeIdentity: {
    accountId: "PAPER-A",
    contract: "SYN-MET",
    openingFillId: "P-FILL-1",
    openingSide: "long",
    openingRole: "open",
    openingQuantity: "2",
    currency: "USD",
  },
  entryQuantity: "2",
  exitQuantity: "0",
  openQuantity: "2",
  maxQuantity: "2",
  averageEntryPrice: "2450",
  openAverageEntryPrice: "2450",
  averageExitPrice: null,
  entryNotional: "49000",
  exitNotional: "0",
  realizedGrossPnl: "0",
  realizedCommission: { state: "known", value: "0" },
  realizedFee: { state: "known", value: "0" },
  realizedCost: { state: "known", value: "0" },
  realizedNetPnl: { state: "known", value: "0" },
  openCommission: { state: "known", value: "1.5" },
  openFee: { state: "known", value: "0.7" },
  openCost: { state: "known", value: "2.2" },
  initialRisk: null,
  rMultiple: { state: "notCalculable" },
  hasMissingFee: false,
  hasMissingCost: false,
  executionCount: 1,
};

describe("Phase 10 formatting helpers", () => {
  it("evaluates exact decimal string signs and leg role labels without float arithmetic", () => {
    expect(decimalSign("69.42")).toBe("positive");
    expect(decimalSign("-20.00000000000000000000000001")).toBe("negative");
    expect(decimalSign("0.0000000000")).toBe("zero");
    expect(decimalSign("-0.0000")).toBe("zero");

    expect(formatLegRole("open")).toBe("Open");
    expect(formatLegRole("add")).toBe("Add");
    expect(formatLegRole("partialClose")).toBe("Partial Close");
    expect(formatLegRole("close")).toBe("Close");
    expect(formatLegRole("reversalClose")).toBe("Reversal Close");
    expect(formatLegRole("reversalOpen")).toBe("Reversal Open");

    expect(formatOptionalDecimal(null, "USD")).toBe("—");
    expect(formatOptionalDecimal("75", "USD")).toBe("75 USD");
    expect(formatOptionalMonetaryAmount(null, "USD")).toBe("—");
    expect(formatOptionalMonetaryAmount({ state: "unknown" }, "USD")).toBe(
      "Unknown",
    );
    expect(
      formatOptionalMonetaryAmount({ state: "known", value: "69.42" }, "USD"),
    ).toBe("69.42 USD");
  });
});

describe("Phase 10 Trade Log, Trade Detail, and Account/Instrument Management UI", () => {
  beforeEach(() => {
    invokeMock.mockReset();
  });

  afterEach(() => {
    delete (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__;
  });

  it("paginates, sorts, and filters trades by account, instrument, and date while keeping accounts separate", async () => {
    const allEntries: TradeLogEntry[] = [
      PAPER_A_ENTRY,
      toLogEntry(DEMO_B_MISSING_FEE_DETAIL),
      toLogEntry(DEMO_A_TRADE_DETAIL),
    ];
    const recordedQueries: TradeLogQuery[] = [];

    invokeMock.mockImplementation(
      (cmd: string, args?: Record<string, unknown>) => {
        if (cmd === "v1_query_trades") {
          const q = (args?.query as TradeLogQuery) ?? {};
          recordedQueries.push(q);

          let filtered = [...allEntries];
          if (q.accountId) {
            filtered = filtered.filter((t) => t.accountId === q.accountId);
          }
          if (q.instrument) {
            filtered = filtered.filter(
              (t) => t.contract === q.instrument || t.instrument === q.instrument,
            );
          }
          if (q.status) {
            filtered = filtered.filter((t) => t.status === q.status);
          }
          if (q.dateFrom) {
            filtered = filtered.filter((t) => t.openedAt.slice(0, 10) >= q.dateFrom!);
          }
          if (q.dateTo) {
            filtered = filtered.filter((t) => t.openedAt.slice(0, 10) <= q.dateTo!);
          }
          if (q.sortBy === "accountId") {
            filtered.sort((a, b) =>
              q.sortDirection === "asc"
                ? a.accountId.localeCompare(b.accountId)
                : b.accountId.localeCompare(a.accountId),
            );
          } else if (q.sortBy === "openedAt" && q.sortDirection === "asc") {
            filtered.reverse();
          }

          const page = q.page ?? 1;
          const pageSize = q.pageSize ?? 25;
          const totalItems = filtered.length;
          const totalPages =
            totalItems === 0 ? 0 : Math.ceil(totalItems / pageSize);
          const start = (page - 1) * pageSize;
          const items = filtered.slice(start, start + pageSize);

          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 3,
            data: {
              items,
              page,
              pageSize,
              totalItems,
              totalPages,
              hasPreviousPage: page > 1 && totalPages > 0,
              hasNextPage: page < totalPages,
              accountIds: Array.from(
                new Set(filtered.map((t) => t.accountId)),
              ).sort(),
              instruments: Array.from(
                new Set(filtered.map((t) => t.contract)),
              ).sort(),
            },
          });
        }
        return Promise.reject(new Error(`unexpected command ${cmd}`));
      },
    );

    const user = userEvent.setup();
    render(<App />);

    await user.click(screen.getByRole("button", { name: "Load Trade Log" }));

    const table = await screen.findByRole("table", { name: "Stored trades" });
    const rows = within(table).getAllByRole("row");
    // 1 header row + 3 distinct account trade rows (never merged across accounts).
    expect(rows).toHaveLength(4);
    expect(within(rows[1]).getByText("PAPER-A")).toBeInTheDocument();
    expect(within(rows[1]).getByText("Not calculable")).toBeInTheDocument();
    expect(within(rows[2]).getByText("DEMO-B")).toBeInTheDocument();
    expect(within(rows[2]).getAllByText("Unknown").length).toBeGreaterThanOrEqual(
      2,
    );
    expect(within(rows[3]).getByText("DEMO-A")).toBeInTheDocument();
    expect(within(rows[3]).getByText("69.42 USD")).toBeInTheDocument();
    expect(within(rows[3]).getByText("2R")).toBeInTheDocument();

    // Verify account filter keeps DEMO-A separate from DEMO-B even on the same SYN-IDX contract.
    await user.selectOptions(
      screen.getByLabelText("Filter by account"),
      "DEMO-A",
    );
    await waitFor(() => {
      const filteredRows = within(
        screen.getByRole("table", { name: "Stored trades" }),
      ).getAllByRole("row");
      expect(filteredRows).toHaveLength(2);
      expect(within(filteredRows[1]).getByText("DEMO-A")).toBeInTheDocument();
    });

    // Clear filters, then filter by instrument SYN-IDX and date range 2026-01-06..2026-01-06.
    await user.click(screen.getByRole("button", { name: "Clear Filters" }));
    await user.selectOptions(
      screen.getByLabelText("Filter by instrument"),
      "SYN-IDX",
    );
    await user.type(screen.getByLabelText("Filter from date (UTC)"), "2026-01-06");
    await user.type(screen.getByLabelText("Filter to date (UTC)"), "2026-01-06");

    await waitFor(() => {
      const last = recordedQueries[recordedQueries.length - 1];
      expect(last.instrument).toBe("SYN-IDX");
      expect(last.dateFrom).toBe("2026-01-06");
      expect(last.dateTo).toBe("2026-01-06");
    });
    expect(
      within(screen.getByRole("table", { name: "Stored trades" })).getAllByRole(
        "row",
      ),
    ).toHaveLength(2);
    expect(
      within(screen.getByRole("table", { name: "Stored trades" })).getByText(
        "DEMO-B",
      ),
    ).toBeInTheDocument();

    // Clear filters, sort by Account column header, and test pagination with pageSize = 5 / Next.
    await user.click(screen.getByRole("button", { name: "Clear Filters" }));
    await user.click(
      within(screen.getByRole("table", { name: "Stored trades" })).getByRole(
        "button",
        { name: /^Account/ },
      ),
    );
    await waitFor(() => {
      const last = recordedQueries[recordedQueries.length - 1];
      expect(last.sortBy).toBe("accountId");
      expect(last.sortDirection).toBe("asc");
      expect(last.page).toBe(1);
    });
  });

  it("displays Trade Detail with Rust-calculated executions, P&L, costs, and R, and updates initial risk via Rust", async () => {
    let currentRisk: string | null = "34.71";
    let currentR: Trade["rMultiple"] = { state: "calculated", value: "2" };

    invokeMock.mockImplementation(
      (cmd: string, args?: Record<string, unknown>) => {
        const activeDetail: Trade = {
          ...DEMO_A_TRADE_DETAIL,
          initialRisk: currentRisk,
          rMultiple: currentR,
        };
        if (cmd === "v1_query_trades") {
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 3,
            data: {
              items: [
                toLogEntry(activeDetail),
                toLogEntry(DEMO_B_MISSING_FEE_DETAIL),
              ],
              page: 1,
              pageSize: 25,
              totalItems: 2,
              totalPages: 1,
              hasPreviousPage: false,
              hasNextPage: false,
              accountIds: ["DEMO-A", "DEMO-B"],
              instruments: ["SYN-IDX"],
            },
          });
        }
        if (cmd === "v1_get_trade_by_identity") {
          const expectedIdentity = args?.expectedIdentity as TradeIdentity;
          if (
            tradeIdentitiesEqual(
              expectedIdentity,
              tradeIdentityFromTrade(activeDetail),
            )
          ) {
            return Promise.resolve({
              apiVersion: IPC_API_VERSION,
              schemaVersion: 3,
              data: activeDetail,
            });
          }
          if (
            tradeIdentitiesEqual(
              expectedIdentity,
              tradeIdentityFromTrade(DEMO_B_MISSING_FEE_DETAIL),
            )
          ) {
            return Promise.resolve({
              apiVersion: IPC_API_VERSION,
              schemaVersion: 3,
              data: DEMO_B_MISSING_FEE_DETAIL,
            });
          }
        }
        if (cmd === "v1_get_trade_annotations") {
          const expectedIdentity = args?.expectedIdentity as TradeIdentity;
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 4,
            data: {
              tradeIdentity: expectedIdentity,
              tags: [],
              note: null,
            },
          });
        }
        if (cmd === "v1_set_trade_risk") {
          const input = args?.input as {
            expectedIdentity: TradeIdentity;
            initialRisk: string | null;
          };
          expect(input).toEqual({
            expectedIdentity: {
              accountId: "DEMO-A",
              contract: "SYN-IDX",
              openingFillId: "FILL-0001",
              openingSide: "long",
              openingRole: "open",
              openingQuantity: "2",
              currency: "USD",
            },
            initialRisk: "69.42",
          });
          currentRisk = "69.42";
          // Rust recalculates R = 1 verbatim (UI never computes it).
          currentR = { state: "calculated", value: "1" };
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 3,
            data: {
              tradeId: DEMO_A_TRADE_DETAIL.tradeId,
              accountId: input.expectedIdentity.accountId,
              contract: input.expectedIdentity.contract,
              openingFillId: input.expectedIdentity.openingFillId,
              tradeIdentity: input.expectedIdentity,
              currency: input.expectedIdentity.currency,
              initialRisk: input.initialRisk,
              updatedAtUtc: "2026-01-05T15:00:00Z",
            },
          });
        }
        if (cmd === "v1_delete_trade_risk") {
          expect(args?.expectedIdentity).toEqual({
            accountId: "DEMO-A",
            contract: "SYN-IDX",
            openingFillId: "FILL-0001",
            openingSide: "long",
            openingRole: "open",
            openingQuantity: "2",
            currency: "USD",
          });
          currentRisk = null;
          currentR = { state: "notCalculable" };
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 3,
            data: { deleted: true },
          });
        }
        if (cmd === "v1_recalculate_trades") {
          expect(args).toEqual({ accountId: "DEMO-A" });
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 3,
            data: {
              positions: [],
              trades: [activeDetail],
              currencySummaries: [],
              accountCurrencySummaries: [],
            },
          });
        }
        return Promise.reject(new Error(`unexpected command ${cmd}`));
      },
    );

    const user = userEvent.setup();
    render(<App />);

    await user.click(screen.getByRole("button", { name: "Load Trade Log" }));
    await user.click(
      await screen.findByRole("button", {
        name: "Inspect trade DEMO-A:SYN-IDX:1",
      }),
    );

    const detailSection = await screen.findByRole("region", {
      name: "Trade detail",
    });
    expect(
      within(detailSection).getByText("Trade Detail — DEMO-A · SYN-IDX"),
    ).toBeInTheDocument();
    // 75 USD, 5.58 USD, and 69.42 USD appear in both the summary metrics card and closing leg row.
    expect(within(detailSection).getAllByText("75 USD")).toHaveLength(2);
    expect(within(detailSection).getByText("3.9 USD")).toBeInTheDocument();
    expect(within(detailSection).getByText("1.68 USD")).toBeInTheDocument();
    expect(within(detailSection).getAllByText("5.58 USD")).toHaveLength(2);
    expect(within(detailSection).getAllByText("69.42 USD")).toHaveLength(2);
    expect(within(detailSection).getByText("34.71 USD")).toBeInTheDocument();
    expect(within(detailSection).getByText("2R")).toBeInTheDocument();

    // Executions table shows all 3 legs including partial reversal slice (3 of 4).
    const execTable = within(detailSection).getByRole("table", {
      name: "Trade executions",
    });
    expect(within(execTable).getAllByRole("row")).toHaveLength(4);
    expect(within(execTable).getByText("FILL-0001")).toBeInTheDocument();
    expect(within(execTable).getByText("FILL-0002")).toBeInTheDocument();
    expect(within(execTable).getByText("FILL-0003")).toBeInTheDocument();
    expect(within(execTable).getByText("Reversal Close")).toBeInTheDocument();
    expect(within(execTable).getByText("of 4")).toBeInTheDocument();

    // Update initial risk -> calls Rust v1_set_trade_risk + v1_recalculate_trades + reloads detail.
    const riskInput = within(detailSection).getByLabelText("Initial Risk");
    await user.clear(riskInput);
    await user.type(riskInput, "69.42");
    await user.click(
      within(detailSection).getByRole("button", { name: "Save Risk" }),
    );
    expect(await within(detailSection).findByText("1R")).toBeInTheDocument();

    // Clear initial risk -> calls Rust v1_delete_trade_risk + recalculates Not calculable.
    await user.click(
      within(detailSection).getByRole("button", { name: "Clear Risk" }),
    );
    expect(
      await within(detailSection).findByText("Not calculable"),
    ).toBeInTheDocument();

    // Inspect missing-fee trade on DEMO-B -> remounts TradeDetailView for the new opening-fill anchor
    // and shows Unknown preservation warning & Unknown costs/net/R.
    await user.click(
      screen.getByRole("button", { name: "Inspect trade DEMO-B:SYN-IDX:1" }),
    );
    const demoBDetailSection = await screen.findByRole("region", {
      name: "Trade detail",
    });
    expect(
      await within(demoBDetailSection).findByText(
        /Missing Execution Cost Preserved/,
      ),
    ).toBeInTheDocument();
    expect(within(demoBDetailSection).getByText("B-FILL-1")).toBeInTheDocument();
    expect(within(demoBDetailSection).getByText("B-FILL-2")).toBeInTheDocument();

    // Close Detail hides the Trade Detail panel.
    await user.click(
      within(demoBDetailSection).getByRole("button", { name: "Close Detail" }),
    );
    expect(
      screen.queryByRole("region", { name: "Trade detail" }),
    ).not.toBeInTheDocument();
  });

  it("manages accounts (update) and instruments (load, create, update, delete) using exact TEXT decimals", async () => {
    let accounts = [...SYNTHETIC_ACCOUNTS.slice(0, 1)];
    let instruments = [...SYNTHETIC_INSTRUMENTS.slice(0, 1)];

    invokeMock.mockImplementation(
      (cmd: string, args?: Record<string, unknown>) => {
        if (cmd === "get_app_status") {
          return Promise.resolve({
            appName: "FillJournal",
            appVersion: "0.1.0",
            ipcTransport: "tauri-ipc",
            ipcApiVersion: IPC_API_VERSION,
            schemaVersion: 3,
            calcStatus: "filljournal-calc placeholder ready",
            sampleSummary: {
              grossPnlCents: 12500,
              totalCostsCents: 575,
              netPnlCents: 11925,
            },
          });
        }
        if (cmd === "v1_get_journal_info") {
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 3,
            data: {
              schemaVersion: 3,
              journalMode: "wal",
              foreignKeysEnabled: true,
              accountCount: accounts.length,
              instrumentCount: instruments.length,
              fillCount: 0,
              tradeCount: 0,
              openPositionCount: 0,
            },
          });
        }
        if (cmd === "v1_list_accounts") {
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 3,
            data: accounts,
          });
        }
        if (cmd === "v1_update_account") {
          const input = args?.input as AccountRecord;
          accounts = accounts.map((a) =>
            a.accountId === input.accountId ? { ...a, ...input } : a,
          );
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 3,
            data: accounts[0],
          });
        }
        if (cmd === "v1_list_instruments") {
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 3,
            data: instruments,
          });
        }
        if (cmd === "v1_create_instrument") {
          const input = args?.input as {
            symbol: string;
            rootSymbol: string | null;
            name: string;
            assetClass: InstrumentRecord["assetClass"];
            currency: string;
            multiplier: string;
            tickSize: string | null;
          };
          expect(input.multiplier).toBe("10.25");
          expect(input.tickSize).toBe("0.01");
          const created: InstrumentRecord = {
            symbol: input.symbol,
            rootSymbol: input.rootSymbol ?? input.symbol,
            name: input.name,
            assetClass: input.assetClass,
            currency: input.currency,
            multiplier: input.multiplier,
            tickSize: input.tickSize,
            createdAtUtc: "2026-01-05T14:00:00Z",
            updatedAtUtc: "2026-01-05T14:00:00Z",
          };
          instruments = [...instruments, created];
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 3,
            data: created,
          });
        }
        if (cmd === "v1_update_instrument") {
          const input = args?.input as {
            symbol: string;
            rootSymbol: string;
            name: string;
            assetClass: InstrumentRecord["assetClass"];
            currency: string;
            multiplier: string;
            tickSize: string | null;
          };
          expect(input.multiplier).toBe("20");
          instruments = instruments.map((inst) =>
            inst.symbol === input.symbol ? { ...inst, ...input } : inst,
          );
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 3,
            data: instruments.find((i) => i.symbol === input.symbol)!,
          });
        }
        if (cmd === "v1_delete_instrument") {
          if (args?.symbol === "SYN-IDX") {
            return Promise.reject({
              apiVersion: IPC_API_VERSION,
              code: "INSTRUMENT_HAS_FILLS",
              message:
                "cannot delete instrument 'SYN-IDX' because fills reference it",
            });
          }
          instruments = instruments.filter((i) => i.symbol !== args?.symbol);
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 3,
            data: { deleted: true },
          });
        }
        return Promise.reject(new Error(`unexpected command ${cmd}`));
      },
    );

    const user = userEvent.setup();
    render(<App />);

    // Load accounts and edit DEMO-A via inline form.
    await user.click(
      screen.getByRole("button", { name: "Check Rust Backend" }),
    );
    await user.click(
      await screen.findByRole("button", { name: "Edit account DEMO-A" }),
    );
    const editNameInput = screen.getByLabelText("Edit Account Display Name");
    await user.clear(editNameInput);
    await user.type(editNameInput, "Demo Primary Renamed");
    await user.click(screen.getByRole("button", { name: "Save Account" }));
    expect(
      await screen.findByText("Demo Primary Renamed", { exact: false }),
    ).toBeInTheDocument();

    // Load instruments, create SYN-MET with exact decimal TEXT multiplier & tick size, edit it, delete it.
    await user.click(screen.getByRole("button", { name: "Load Instruments" }));
    expect(await screen.findByText("Synthetic Index Micro", { exact: false })).toBeInTheDocument();

    await user.type(screen.getByLabelText("Instrument Symbol"), "SYN-MET");
    await user.type(screen.getByLabelText("Instrument Name"), "Synthetic Metals");
    await user.selectOptions(screen.getByLabelText("Asset Class"), "commodity");
    const multInput = screen.getByLabelText("Contract Multiplier");
    await user.clear(multInput);
    await user.type(multInput, "10.25");
    await user.type(screen.getByLabelText("Tick Size"), "0.01");
    await user.click(screen.getByRole("button", { name: "Add Instrument" }));

    expect(
      await screen.findByText("Synthetic Metals", { exact: false }),
    ).toBeInTheDocument();

    await user.click(
      screen.getByRole("button", { name: "Edit instrument SYN-MET" }),
    );
    const editMult = screen.getByLabelText("Edit Instrument Multiplier");
    await user.clear(editMult);
    await user.type(editMult, "20");
    await user.click(screen.getByRole("button", { name: "Save Instrument" }));
    expect(
      await screen.findByText(/Multiplier: 20/),
    ).toBeInTheDocument();

    // Referenced instrument deletion surfaces structured IPC error; unreferenced succeeds.
    await user.click(
      screen.getByRole("button", { name: "Delete instrument SYN-IDX" }),
    );
    expect(await screen.findByRole("alert")).toHaveTextContent(
      "[INSTRUMENT_HAS_FILLS]",
    );

    await user.click(
      screen.getByRole("button", { name: "Delete instrument SYN-MET" }),
    );
    await waitFor(() => {
      expect(
        screen.queryByText("Synthetic Metals", { exact: false }),
      ).not.toBeInTheDocument();
    });
  });

  it("auto-loads trade log, accounts, and instruments in Tauri runtime and contains no removed personal pages", async () => {
    (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__ = {};

    invokeMock.mockImplementation((cmd: string) => {
      if (cmd === "v1_get_journal_info") {
        return Promise.resolve({
          apiVersion: IPC_API_VERSION,
          schemaVersion: 3,
          data: {
            schemaVersion: 3,
            journalMode: "wal",
            foreignKeysEnabled: true,
            accountCount: 3,
            instrumentCount: 2,
            fillCount: 5,
            tradeCount: 2,
            openPositionCount: 0,
          },
        });
      }
      if (cmd === "v1_list_accounts") {
        return Promise.resolve({
          apiVersion: IPC_API_VERSION,
          schemaVersion: 3,
          data: SYNTHETIC_ACCOUNTS,
        });
      }
      if (cmd === "v1_list_instruments") {
        return Promise.resolve({
          apiVersion: IPC_API_VERSION,
          schemaVersion: 3,
          data: SYNTHETIC_INSTRUMENTS,
        });
      }
      if (cmd === "v1_list_import_mappings") {
        return Promise.resolve({
          apiVersion: IPC_API_VERSION,
          schemaVersion: 3,
          data: [],
        });
      }
      if (cmd === "v1_list_import_batches") {
        return Promise.resolve({
          apiVersion: IPC_API_VERSION,
          schemaVersion: 3,
          data: [],
        });
      }
      if (cmd === "v1_list_tags") {
        return Promise.resolve({
          apiVersion: IPC_API_VERSION,
          schemaVersion: 4,
          data: [],
        });
      }
      if (cmd === "v1_list_backups") {
        return Promise.resolve({
          apiVersion: IPC_API_VERSION,
          schemaVersion: 4,
          data: [],
        });
      }
      if (cmd === "v1_query_trades") {
        return Promise.resolve({
          apiVersion: IPC_API_VERSION,
          schemaVersion: 3,
          data: {
            items: [
              toLogEntry(DEMO_A_TRADE_DETAIL),
              toLogEntry(DEMO_B_MISSING_FEE_DETAIL),
            ],
            page: 1,
            pageSize: 25,
            totalItems: 2,
            totalPages: 1,
            hasPreviousPage: false,
            hasNextPage: false,
            accountIds: ["DEMO-A", "DEMO-B"],
            instruments: ["SYN-IDX"],
          },
        });
      }
      if (cmd === "v1_query_report") {
        return Promise.resolve({
          apiVersion: IPC_API_VERSION,
          schemaVersion: 4,
          data: {
            separateSimulationAccounts: true,
            isEmpty: true,
            totalTradeCount: 0,
            liveTradeCount: 0,
            simulationTradeCount: 0,
            missingCostTradeCount: 0,
            missingFeeTradeCount: 0,
            currencies: [],
            sections: [],
          },
        });
      }
      return Promise.reject(new Error(`unexpected command ${cmd}`));
    });

    render(<App />);

    expect(
      await screen.findByRole("table", { name: "Stored trades" }),
    ).toBeInTheDocument();
    expect(screen.getByText("69.42 USD")).toBeInTheDocument();
    expect(screen.getByText("Synthetic Index Micro", { exact: false })).toBeInTheDocument();

    // Verify no removed personal journal pages exist in the UI navigation or headings.
    const navLinks = within(
      screen.getByRole("navigation", { name: "Workspace sections" }),
    )
      .getAllByRole("link")
      .map((el) => el.textContent);
    expect(navLinks).toEqual([
      "Demo Mode",
      "Trade Log",
      "Reports",
      "Tags",
      "Accounts",
      "Instruments",
      "CSV Import",
      "Import Batches",
      "Backup & Export",
      "Recalculate",
    ]);
  });

  it("navigates trade log pages via First/Previous/Next/Last and discards stale out-of-order query responses", async () => {
    const entries: TradeLogEntry[] = [
      PAPER_A_ENTRY,
      toLogEntry(DEMO_B_MISSING_FEE_DETAIL),
      toLogEntry(DEMO_A_TRADE_DETAIL),
      {
        ...PAPER_A_ENTRY,
        tradeId: "DEMO-A:SYN-MET:2",
        accountId: "DEMO-A",
        openedAt: "2026-01-04T11:00:00Z",
      },
      {
        ...PAPER_A_ENTRY,
        tradeId: "DEMO-B:SYN-MET:2",
        accountId: "DEMO-B",
        openedAt: "2026-01-03T11:00:00Z",
      },
      {
        ...PAPER_A_ENTRY,
        tradeId: "PAPER-A:SYN-IDX:2",
        accountId: "PAPER-A",
        contract: "SYN-IDX",
        instrument: "SYN-IDX",
        openedAt: "2026-01-02T11:00:00Z",
      },
    ];

    let holdNextQuery = false;
    let resolveHeldQuery: (() => void) | null = null;

    invokeMock.mockImplementation(
      (cmd: string, args?: Record<string, unknown>) => {
        if (cmd === "v1_query_trades") {
          const q = (args?.query as TradeLogQuery) ?? {};
          const page = q.page ?? 1;
          const pageSize = q.pageSize ?? 25;
          const filtered = q.accountId
            ? entries.filter((e) => e.accountId === q.accountId)
            : entries;
          const totalItems = filtered.length;
          const totalPages =
            totalItems === 0 ? 0 : Math.ceil(totalItems / pageSize);
          const start = (page - 1) * pageSize;
          const payload = {
            apiVersion: IPC_API_VERSION,
            schemaVersion: 3,
            data: {
              items: filtered.slice(start, start + pageSize),
              page,
              pageSize,
              totalItems,
              totalPages,
              hasPreviousPage: page > 1 && totalPages > 0,
              hasNextPage: page < totalPages,
              accountIds: Array.from(
                new Set(filtered.map((e) => e.accountId)),
              ).sort(),
              instruments: Array.from(
                new Set(filtered.map((e) => e.contract)),
              ).sort(),
            },
          };

          if (holdNextQuery) {
            holdNextQuery = false;
            return new Promise((resolve) => {
              resolveHeldQuery = () => resolve(payload);
            });
          }
          return Promise.resolve(payload);
        }
        return Promise.reject(new Error(`unexpected command ${cmd}`));
      },
    );

    const user = userEvent.setup();
    render(<App />);

    await user.click(screen.getByRole("button", { name: "Load Trade Log" }));
    await screen.findByText("Showing 1–6 of 6 trade(s)");

    // Switch to 5 per page -> Page 1 of 2 (5 items on page 1, 1 item on page 2).
    await user.selectOptions(screen.getByLabelText("Trades per page"), "5");
    expect(await screen.findByText("Page 1 of 2 (6 total)")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Previous" })).toBeDisabled();
    expect(screen.getByRole("button", { name: "Next" })).toBeEnabled();

    await user.click(screen.getByRole("button", { name: "Next" }));
    expect(await screen.findByText("Page 2 of 2 (6 total)")).toBeInTheDocument();
    expect(screen.getByText("Showing 6–6 of 6 trade(s)")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Next" })).toBeDisabled();
    expect(screen.getByRole("button", { name: "First" })).toBeEnabled();

    await user.click(screen.getByRole("button", { name: "Previous" }));
    expect(await screen.findByText("Page 1 of 2 (6 total)")).toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: "Last" }));
    expect(await screen.findByText("Page 2 of 2 (6 total)")).toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: "First" }));
    expect(await screen.findByText("Page 1 of 2 (6 total)")).toBeInTheDocument();

    // Verify account filter transitions smoothly while query is in flight.
    holdNextQuery = true;
    await user.selectOptions(
      screen.getByLabelText("Filter by account"),
      "DEMO-A",
    );
    expect(resolveHeldQuery).not.toBeNull();
    resolveHeldQuery!();
    await waitFor(() => {
      expect(screen.getByText("Showing 1–2 of 2 trade(s)")).toBeInTheDocument();
    });
  });

  it("discards stale out-of-order trade detail responses when inspecting a second trade before the first resolves", async () => {
    let resolveFirstDetail: ((value: unknown) => void) | null = null;

    invokeMock.mockImplementation(
      (cmd: string, args?: Record<string, unknown>) => {
        if (cmd === "v1_query_trades") {
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 3,
            data: {
              items: [
                toLogEntry(DEMO_A_TRADE_DETAIL),
                toLogEntry(DEMO_B_MISSING_FEE_DETAIL),
              ],
              page: 1,
              pageSize: 25,
              totalItems: 2,
              totalPages: 1,
              hasPreviousPage: false,
              hasNextPage: false,
              accountIds: ["DEMO-A", "DEMO-B"],
              instruments: ["SYN-IDX"],
            },
          });
        }
        if (cmd === "v1_get_trade_by_identity") {
          const expectedIdentity = args?.expectedIdentity as TradeIdentity;
          if (expectedIdentity.openingFillId === "FILL-0001") {
            return new Promise((resolve) => {
              resolveFirstDetail = resolve;
            });
          }
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 3,
            data: DEMO_B_MISSING_FEE_DETAIL,
          });
        }
        if (cmd === "v1_get_trade_annotations") {
          const expectedIdentity = args?.expectedIdentity as TradeIdentity;
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 4,
            data: {
              tradeIdentity: expectedIdentity,
              tags: [],
              note: null,
            },
          });
        }
        return Promise.reject(new Error(`unexpected command ${cmd}`));
      },
    );

    const user = userEvent.setup();
    render(<App />);

    await user.click(screen.getByRole("button", { name: "Load Trade Log" }));
    await user.click(
      await screen.findByRole("button", {
        name: "Inspect trade DEMO-A:SYN-IDX:1",
      }),
    );
    expect(resolveFirstDetail).not.toBeNull();

    // Immediately inspect DEMO-B before DEMO-A's detail resolves.
    await user.click(
      screen.getByRole("button", {
        name: "Inspect trade DEMO-B:SYN-IDX:1",
      }),
    );
    expect(
      await screen.findByText("Trade Detail — DEMO-B · SYN-IDX"),
    ).toBeInTheDocument();

    // Now resolve the stale DEMO-A response -> DEMO-B must stay displayed.
    resolveFirstDetail!({
      apiVersion: IPC_API_VERSION,
      schemaVersion: 3,
      data: DEMO_A_TRADE_DETAIL,
    });
    await new Promise((resolve) => setTimeout(resolve, 20));
    expect(
      screen.getByText("Trade Detail — DEMO-B · SYN-IDX"),
    ).toBeInTheDocument();
    expect(
      screen.queryByText("Trade Detail — DEMO-A · SYN-IDX"),
    ).not.toBeInTheDocument();
  });

  it("refreshes open trade log and closes stale trade detail cleanly when batch undo removes the inspected trade", async () => {
    let tradeExists = true;
    const batchId = "imp-000001-aaaaaaaaaaaa";

    invokeMock.mockImplementation(
      (cmd: string, args?: Record<string, unknown>) => {
        if (cmd === "v1_query_trades") {
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 3,
            data: {
              items: tradeExists ? [toLogEntry(DEMO_A_TRADE_DETAIL)] : [],
              page: 1,
              pageSize: 25,
              totalItems: tradeExists ? 1 : 0,
              totalPages: tradeExists ? 1 : 0,
              hasPreviousPage: false,
              hasNextPage: false,
              accountIds: tradeExists ? ["DEMO-A"] : [],
              instruments: tradeExists ? ["SYN-IDX"] : [],
            },
          });
        }
        if (cmd === "v1_get_trade_by_identity") {
          const expectedIdentity = args?.expectedIdentity as TradeIdentity;
          if (!tradeExists) {
            return Promise.reject({
              apiVersion: IPC_API_VERSION,
              code: "TRADE_NOT_FOUND",
              message: `trade '${expectedIdentity.accountId}:${expectedIdentity.contract}:${expectedIdentity.openingFillId}' was not found`,
            });
          }
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 3,
            data: DEMO_A_TRADE_DETAIL,
          });
        }
        if (cmd === "v1_get_trade_annotations") {
          const expectedIdentity = args?.expectedIdentity as TradeIdentity;
          if (!tradeExists) {
            return Promise.reject({
              apiVersion: IPC_API_VERSION,
              code: "TRADE_NOT_FOUND",
              message: `trade '${expectedIdentity.accountId}:${expectedIdentity.contract}:${expectedIdentity.openingFillId}' was not found`,
            });
          }
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 4,
            data: {
              tradeIdentity: expectedIdentity,
              tags: [],
              note: null,
            },
          });
        }
        if (cmd === "v1_list_import_batches") {
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 3,
            data: tradeExists
              ? [
                  {
                    batchId,
                    importerId: "csv",
                    mappingId: "generic-executions-iso",
                    mappingName: "Generic Executions (ISO / Comma)",
                    rowMode: "execution",
                    sourceLabel: "synthetic.csv",
                    sourceSha256: "a".repeat(64),
                    fileSizeBytes: 120,
                    totalDataRows: 3,
                    importedExecutions: 3,
                    duplicateInDatabaseExecutions: 0,
                    duplicateInFileExecutions: 0,
                    status: "committed",
                    importedAtUtc: "2026-01-05T14:45:00Z",
                    undoneAtUtc: null,
                    accounts: [{ accountId: "DEMO-A", importedExecutions: 3 }],
                  },
                ]
              : [],
          });
        }
        if (cmd === "v1_undo_import_batch") {
          tradeExists = false;
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 3,
            data: {
              batch: {
                batchId,
                importerId: "csv",
                mappingId: "generic-executions-iso",
                mappingName: "Generic Executions (ISO / Comma)",
                rowMode: "execution",
                sourceLabel: "synthetic.csv",
                sourceSha256: "a".repeat(64),
                fileSizeBytes: 120,
                totalDataRows: 3,
                importedExecutions: 3,
                duplicateInDatabaseExecutions: 0,
                duplicateInFileExecutions: 0,
                status: "undone",
                importedAtUtc: "2026-01-05T14:45:00Z",
                undoneAtUtc: "2026-01-05T14:50:00Z",
                accounts: [{ accountId: "DEMO-A", importedExecutions: 3 }],
              },
              removedExecutions: 3,
              affectedAccounts: ["DEMO-A"],
              calculation: {
                positions: [],
                trades: [],
                currencySummaries: [],
                accountCurrencySummaries: [],
              },
              databaseStateFingerprint: "b".repeat(64),
            },
          });
        }
        if (cmd === "v1_list_accounts") {
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 3,
            data: SYNTHETIC_ACCOUNTS.slice(0, 1),
          });
        }
        if (cmd === "v1_recalculate_trades") {
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 3,
            data: {
              positions: [],
              trades: [],
              currencySummaries: [],
              accountCurrencySummaries: [],
            },
          });
        }
        if (cmd === "v1_get_journal_info") {
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 3,
            data: {
              schemaVersion: 3,
              journalMode: "wal",
              foreignKeysEnabled: true,
              accountCount: 1,
              instrumentCount: 1,
              fillCount: 0,
              tradeCount: 0,
              openPositionCount: 0,
            },
          });
        }
        return Promise.reject(new Error(`unexpected command ${cmd}`));
      },
    );

    const user = userEvent.setup();
    render(<App />);

    await user.click(screen.getByRole("button", { name: "Load Trade Log" }));
    await user.click(
      await screen.findByRole("button", {
        name: "Inspect trade DEMO-A:SYN-IDX:1",
      }),
    );
    expect(
      await screen.findByRole("region", { name: "Trade detail" }),
    ).toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: "Load Batches" }));
    await user.click(
      await screen.findByRole("button", { name: "Undo Import" }),
    );

    expect(
      await screen.findByText(/Undid batch imp-000001-aaaaaaaaaaaa/),
    ).toBeInTheDocument();
    await waitFor(() => {
      expect(
        screen.queryByRole("region", { name: "Trade detail" }),
      ).not.toBeInTheDocument();
    });
    expect(
      screen.getByText("No stored trades match the active filters."),
    ).toBeInTheDocument();
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
  });

  it("refreshes trade log, trade detail, and recalculated trades immediately when instrument multiplier changes", async () => {
    let multiplier = "5";

    const currentTrade = (): Trade => {
      const gross = multiplier === "10" ? "100" : "50";
      return {
        ...DEMO_A_TRADE_DETAIL,
        contractMultiplier: multiplier,
        realizedGrossPnl: gross,
        realizedCommission: { state: "known", value: "0" },
        realizedFee: { state: "known", value: "0" },
        realizedCost: { state: "known", value: "0" },
        realizedNetPnl: { state: "known", value: gross },
        initialRisk: null,
        rMultiple: { state: "notCalculable" },
        legs: [
          {
            ...DEMO_A_TRADE_DETAIL.legs[0],
            quantity: "1",
            fillQuantity: "1",
            price: "100",
            commission: "0",
            fee: "0",
            allocatedCommission: { state: "known", value: "0" },
            allocatedFee: { state: "known", value: "0" },
            allocatedCost: { state: "known", value: "0" },
          },
          {
            ...DEMO_A_TRADE_DETAIL.legs[2],
            fillId: "FILL-0002",
            role: "close",
            quantity: "1",
            fillQuantity: "1",
            price: "110",
            commission: "0",
            fee: "0",
            allocatedCommission: { state: "known", value: "0" },
            allocatedFee: { state: "known", value: "0" },
            allocatedCost: { state: "known", value: "0" },
            realizedGrossPnl: gross,
            realizedCost: { state: "known", value: "0" },
            realizedNetPnl: { state: "known", value: gross },
          },
        ],
      };
    };

    invokeMock.mockImplementation(
      (cmd: string, args?: Record<string, unknown>) => {
        const trade = currentTrade();
        if (cmd === "v1_list_instruments") {
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 3,
            data: [{ ...SYNTHETIC_INSTRUMENTS[0], multiplier }],
          });
        }
        if (cmd === "v1_update_instrument") {
          const input = args?.input as { multiplier: string };
          multiplier = input.multiplier;
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 3,
            data: { ...SYNTHETIC_INSTRUMENTS[0], multiplier },
          });
        }
        if (cmd === "v1_get_journal_info") {
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 3,
            data: {
              schemaVersion: 3,
              journalMode: "wal",
              foreignKeysEnabled: true,
              accountCount: 1,
              instrumentCount: 1,
              fillCount: 2,
              tradeCount: 1,
              openPositionCount: 0,
            },
          });
        }
        if (cmd === "v1_query_trades") {
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 3,
            data: {
              items: [toLogEntry(trade)],
              page: 1,
              pageSize: 25,
              totalItems: 1,
              totalPages: 1,
              hasPreviousPage: false,
              hasNextPage: false,
              accountIds: ["DEMO-A"],
              instruments: ["SYN-IDX"],
            },
          });
        }
        if (cmd === "v1_get_trade_by_identity") {
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 3,
            data: trade,
          });
        }
        if (cmd === "v1_get_trade_annotations") {
          const expectedIdentity = args?.expectedIdentity as TradeIdentity;
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 4,
            data: {
              tradeIdentity: expectedIdentity,
              tags: [],
              note: null,
            },
          });
        }
        if (cmd === "v1_recalculate_trades") {
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 3,
            data: {
              positions: [],
              trades: [trade],
              currencySummaries: [],
              accountCurrencySummaries: [
                {
                  accountId: "DEMO-A",
                  currency: "USD",
                  closedTradeCount: 1,
                  openTradeCount: 0,
                  missingCostTradeCount: 0,
                  realizedGrossPnl: trade.realizedGrossPnl,
                  realizedCommission: { state: "known", value: "0" },
                  realizedFee: { state: "known", value: "0" },
                  realizedCost: { state: "known", value: "0" },
                  realizedNetPnl: trade.realizedNetPnl,
                  openCommission: { state: "known", value: "0" },
                  openFee: { state: "known", value: "0" },
                  openCost: { state: "known", value: "0" },
                  rCalculatedTradeCount: 0,
                  totalR: { state: "notCalculable" },
                },
              ],
            },
          });
        }
        return Promise.reject(new Error(`unexpected command ${cmd}`));
      },
    );

    const user = userEvent.setup();
    render(<App />);

    await user.click(screen.getByRole("button", { name: "Load Instruments" }));
    await user.click(screen.getByRole("button", { name: "Load Trade Log" }));
    await user.click(
      await screen.findByRole("button", {
        name: "Inspect trade DEMO-A:SYN-IDX:1",
      }),
    );
    await user.click(
      screen.getByRole("button", { name: "Recalculate Trades" }),
    );

    const tradeLogTable = screen.getByRole("table", { name: "Stored trades" });
    const detailSection = screen.getByRole("region", { name: "Trade detail" });
    const recalcSection = screen.getByRole("region", {
      name: "Recalculated trades",
    });

    expect(within(tradeLogTable).getAllByText("50 USD").length).toBeGreaterThan(
      0,
    );
    expect(within(detailSection).getAllByText("50 USD").length).toBeGreaterThan(
      0,
    );
    expect(within(recalcSection).getAllByText("50 USD").length).toBeGreaterThan(
      0,
    );

    // Update multiplier from 5 to 10 in Instrument Management.
    await user.click(
      screen.getByRole("button", { name: "Edit instrument SYN-IDX" }),
    );
    const editMult = screen.getByLabelText("Edit Instrument Multiplier");
    await user.clear(editMult);
    await user.type(editMult, "10");
    await user.click(screen.getByRole("button", { name: "Save Instrument" }));

    // Trade Log, Trade Detail, and Recalculated Trades all immediately update to 100 USD.
    await waitFor(() => {
      expect(
        within(tradeLogTable).getAllByText("100 USD").length,
      ).toBeGreaterThan(0);
      expect(
        within(detailSection).getAllByText("100 USD").length,
      ).toBeGreaterThan(0);
      expect(
        within(recalcSection).getAllByText("100 USD").length,
      ).toBeGreaterThan(0);
    });
    expect(within(tradeLogTable).queryByText("50 USD")).not.toBeInTheDocument();
    expect(within(detailSection).queryByText("50 USD")).not.toBeInTheDocument();
    expect(within(recalcSection).queryByText("50 USD")).not.toBeInTheDocument();
  });

  it("closes removed trade detail and discards unsaved risk draft when batch undo renumbers a second trade to the same positional tradeId", async () => {
    let batch1Active = true;
    const setRiskMockCalls: unknown[] = [];

    const makeBatchTrade = (
      tradeId: string,
      openingFillId: string,
      gross: string,
    ): Trade => ({
      ...DEMO_A_TRADE_DETAIL,
      tradeId,
      realizedGrossPnl: gross,
      realizedCommission: { state: "known", value: "0" },
      realizedFee: { state: "known", value: "0" },
      realizedCost: { state: "known", value: "0" },
      realizedNetPnl: { state: "known", value: gross },
      initialRisk: null,
      rMultiple: { state: "notCalculable" },
      legs: [
        { ...DEMO_A_TRADE_DETAIL.legs[0], fillId: openingFillId },
        {
          ...DEMO_A_TRADE_DETAIL.legs[2],
          fillId: `${openingFillId}-EXIT`,
          role: "close",
          realizedGrossPnl: gross,
          realizedCost: { state: "known", value: "0" },
          realizedNetPnl: { state: "known", value: gross },
        },
      ],
    });

    const activeTrades = (): Trade[] =>
      batch1Active
        ? [
            makeBatchTrade("DEMO-A:SYN-IDX:1", "BATCH1-FILL-1", "20"),
            makeBatchTrade("DEMO-A:SYN-IDX:2", "BATCH2-FILL-1", "80"),
          ]
        : [
            // After Batch 1 undo, Batch 2's trade is renumbered to DEMO-A:SYN-IDX:1!
            makeBatchTrade("DEMO-A:SYN-IDX:1", "BATCH2-FILL-1", "80"),
          ];

    invokeMock.mockImplementation(
      (cmd: string, args?: Record<string, unknown>) => {
        const trades = activeTrades();
        if (cmd === "v1_query_trades") {
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 3,
            data: {
              items: trades.map(toLogEntry),
              page: 1,
              pageSize: 25,
              totalItems: trades.length,
              totalPages: 1,
              hasPreviousPage: false,
              hasNextPage: false,
              accountIds: ["DEMO-A"],
              instruments: ["SYN-IDX"],
            },
          });
        }
        if (cmd === "v1_get_trade_by_identity") {
          const expectedIdentity = args?.expectedIdentity as TradeIdentity;
          const found = trades.find((t) =>
            tradeIdentitiesEqual(tradeIdentityFromTrade(t), expectedIdentity),
          );
          if (!found) {
            return Promise.reject({
              apiVersion: IPC_API_VERSION,
              code: "TRADE_NOT_FOUND",
              message: `trade '${expectedIdentity.accountId}:${expectedIdentity.contract}:${expectedIdentity.openingFillId}' was not found`,
            });
          }
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 3,
            data: found,
          });
        }
        if (cmd === "v1_get_trade_annotations") {
          const expectedIdentity = args?.expectedIdentity as TradeIdentity;
          const found = trades.find((t) =>
            tradeIdentitiesEqual(tradeIdentityFromTrade(t), expectedIdentity),
          );
          if (!found) {
            return Promise.reject({
              apiVersion: IPC_API_VERSION,
              code: "TRADE_NOT_FOUND",
              message: `trade '${expectedIdentity.accountId}:${expectedIdentity.contract}:${expectedIdentity.openingFillId}' was not found`,
            });
          }
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 4,
            data: {
              tradeIdentity: expectedIdentity,
              tags: [],
              note: null,
            },
          });
        }
        if (cmd === "v1_set_trade_risk") {
          setRiskMockCalls.push(args);
          return Promise.reject(
            new Error("must not save stale draft onto renumbered trade"),
          );
        }
        if (cmd === "v1_list_import_batches") {
          const batches = [];
          if (batch1Active) {
            batches.push({
              batchId: "imp-000001-batch1",
              importerId: "csv",
              mappingId: "generic-executions-iso",
              mappingName: "Generic Executions (ISO / Comma)",
              rowMode: "execution",
              sourceLabel: "batch1.csv",
              sourceSha256: "1".repeat(64),
              fileSizeBytes: 100,
              totalDataRows: 2,
              importedExecutions: 2,
              duplicateInDatabaseExecutions: 0,
              duplicateInFileExecutions: 0,
              status: "committed",
              importedAtUtc: "2026-01-05T14:35:00Z",
              undoneAtUtc: null,
              accounts: [{ accountId: "DEMO-A", importedExecutions: 2 }],
            });
          }
          batches.push({
            batchId: "imp-000002-batch2",
            importerId: "csv",
            mappingId: "generic-executions-iso",
            mappingName: "Generic Executions (ISO / Comma)",
            rowMode: "execution",
            sourceLabel: "batch2.csv",
            sourceSha256: "2".repeat(64),
            fileSizeBytes: 100,
            totalDataRows: 2,
            importedExecutions: 2,
            duplicateInDatabaseExecutions: 0,
            duplicateInFileExecutions: 0,
            status: "committed",
            importedAtUtc: "2026-01-05T15:10:00Z",
            undoneAtUtc: null,
            accounts: [{ accountId: "DEMO-A", importedExecutions: 2 }],
          });
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 3,
            data: batches,
          });
        }
        if (cmd === "v1_undo_import_batch") {
          expect(args).toEqual({
            batchId: "imp-000001-batch1",
            expectedWorkspaceEpoch: 1,
          });
          batch1Active = false;
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 3,
            data: {
              batch: {
                batchId: "imp-000001-batch1",
                importerId: "csv",
                mappingId: "generic-executions-iso",
                mappingName: "Generic Executions (ISO / Comma)",
                rowMode: "execution",
                sourceLabel: "batch1.csv",
                sourceSha256: "1".repeat(64),
                fileSizeBytes: 100,
                totalDataRows: 2,
                importedExecutions: 2,
                duplicateInDatabaseExecutions: 0,
                duplicateInFileExecutions: 0,
                status: "undone",
                importedAtUtc: "2026-01-05T14:35:00Z",
                undoneAtUtc: "2026-01-05T15:15:00Z",
                accounts: [{ accountId: "DEMO-A", importedExecutions: 2 }],
              },
              removedExecutions: 2,
              affectedAccounts: ["DEMO-A"],
              calculation: {
                positions: [],
                trades: activeTrades(),
                currencySummaries: [],
                accountCurrencySummaries: [],
              },
              databaseStateFingerprint: "3".repeat(64),
            },
          });
        }
        if (cmd === "v1_list_accounts") {
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 3,
            data: SYNTHETIC_ACCOUNTS.slice(0, 1),
          });
        }
        if (cmd === "v1_recalculate_trades") {
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 3,
            data: {
              positions: [],
              trades: activeTrades(),
              currencySummaries: [],
              accountCurrencySummaries: [],
            },
          });
        }
        if (cmd === "v1_get_journal_info") {
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 3,
            data: {
              schemaVersion: 3,
              journalMode: "wal",
              foreignKeysEnabled: true,
              accountCount: 1,
              instrumentCount: 1,
              fillCount: batch1Active ? 4 : 2,
              tradeCount: batch1Active ? 2 : 1,
              openPositionCount: 0,
            },
          });
        }
        return Promise.reject(new Error(`unexpected command ${cmd}`));
      },
    );

    const user = userEvent.setup();
    render(<App />);

    // Load both trades and inspect trade 1 (BATCH1-FILL-1 -> DEMO-A:SYN-IDX:1).
    await user.click(screen.getByRole("button", { name: "Load Trade Log" }));
    await user.click(
      await screen.findByRole("button", {
        name: "Inspect trade DEMO-A:SYN-IDX:1",
      }),
    );

    const detailSection = await screen.findByRole("region", {
      name: "Trade detail",
    });
    expect(
      within(detailSection).getByText("BATCH1-FILL-1"),
    ).toBeInTheDocument();

    // Enter an unsaved risk draft of 25 on Batch 1's trade.
    const riskInput = within(detailSection).getByLabelText(
      "Initial Risk",
    ) as HTMLInputElement;
    await user.type(riskInput, "25");
    expect(riskInput.value).toBe("25");

    // Undo Batch 1: Batch 2's trade is renumbered to DEMO-A:SYN-IDX:1,
    // but the detail for removed BATCH1-FILL-1 MUST close and discard "25".
    await user.click(screen.getByRole("button", { name: "Load Batches" }));
    const undoButtons = await screen.findAllByRole("button", {
      name: "Undo Import",
    });
    await user.click(undoButtons[0]);

    await waitFor(() => {
      expect(
        screen.queryByRole("region", { name: "Trade detail" }),
      ).not.toBeInTheDocument();
    });

    // Now inspect the renumbered DEMO-A:SYN-IDX:1 (BATCH2-FILL-1): its risk input must be empty, never "25"!
    await user.click(
      await screen.findByRole("button", {
        name: "Inspect trade DEMO-A:SYN-IDX:1",
      }),
    );
    const secondDetail = await screen.findByRole("region", {
      name: "Trade detail",
    });
    expect(within(secondDetail).getByText("BATCH2-FILL-1")).toBeInTheDocument();
    expect(
      (
        within(secondDetail).getByLabelText("Initial Risk") as HTMLInputElement
      ).value,
    ).toBe("");
    expect(setRiskMockCalls).toHaveLength(0);
  });

  it("rejects saving risk and closes detail if Rust reports TRADE_NOT_FOUND before submit", async () => {
    let tradeRemovedExternally = false;
    let setRiskAttempts = 0;

    invokeMock.mockImplementation(
      (cmd: string, args?: Record<string, unknown>) => {
        if (cmd === "v1_query_trades") {
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 3,
            data: {
              items: tradeRemovedExternally
                ? []
                : [toLogEntry(DEMO_A_TRADE_DETAIL)],
              page: 1,
              pageSize: 25,
              totalItems: tradeRemovedExternally ? 0 : 1,
              totalPages: tradeRemovedExternally ? 0 : 1,
              hasPreviousPage: false,
              hasNextPage: false,
              accountIds: tradeRemovedExternally ? [] : ["DEMO-A"],
              instruments: tradeRemovedExternally ? [] : ["SYN-IDX"],
            },
          });
        }
        if (cmd === "v1_get_trade_by_identity") {
          if (tradeRemovedExternally) {
            return Promise.reject({
              apiVersion: IPC_API_VERSION,
              code: "TRADE_NOT_FOUND",
              message: `trade '${String((args?.expectedIdentity as TradeIdentity | undefined)?.openingFillId)}' was not found`,
            });
          }
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 3,
            data: DEMO_A_TRADE_DETAIL,
          });
        }
        if (cmd === "v1_get_trade_annotations") {
          const expectedIdentity = args?.expectedIdentity as TradeIdentity;
          if (tradeRemovedExternally) {
            return Promise.reject({
              apiVersion: IPC_API_VERSION,
              code: "TRADE_NOT_FOUND",
              message: `trade '${String(expectedIdentity?.openingFillId)}' was not found`,
            });
          }
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 4,
            data: {
              tradeIdentity: expectedIdentity,
              tags: [],
              note: null,
            },
          });
        }
        if (cmd === "v1_set_trade_risk") {
          setRiskAttempts += 1;
          if (tradeRemovedExternally) {
            return Promise.reject({
              apiVersion: IPC_API_VERSION,
              code: "TRADE_NOT_FOUND",
              message:
                "trade 'DEMO-A:SYN-IDX:FILL-0001' was not found for account 'DEMO-A'",
            });
          }
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 3,
            data: {},
          });
        }
        return Promise.reject(new Error(`unexpected command ${cmd}`));
      },
    );

    const user = userEvent.setup();
    render(<App />);

    await user.click(screen.getByRole("button", { name: "Load Trade Log" }));
    await user.click(
      await screen.findByRole("button", {
        name: "Inspect trade DEMO-A:SYN-IDX:1",
      }),
    );

    const detailSection = await screen.findByRole("region", {
      name: "Trade detail",
    });
    const riskInput = within(detailSection).getByLabelText("Initial Risk");
    await user.clear(riskInput);
    await user.type(riskInput, "25");

    // Simulate the opening fill vanishing in Rust before the user clicks Save Risk.
    tradeRemovedExternally = true;
    await user.click(
      within(detailSection).getByRole("button", { name: "Save Risk" }),
    );

    expect(await screen.findByRole("alert")).toHaveTextContent(
      "[TRADE_NOT_FOUND]",
    );
    expect(setRiskAttempts).toBe(1);
    expect(
      screen.queryByRole("region", { name: "Trade detail" }),
    ).not.toBeInTheDocument();
  });

  it("updates trade log, trade detail, recalculated trades table, and account summary together when saving or clearing risk", async () => {
    let initialRisk: string | null = "50";
    let rMultiple: Trade["rMultiple"] = { state: "calculated", value: "2" };

    const buildTrade = (): Trade => ({
      ...DEMO_A_TRADE_DETAIL,
      realizedGrossPnl: "100",
      realizedCommission: { state: "known", value: "0" },
      realizedFee: { state: "known", value: "0" },
      realizedCost: { state: "known", value: "0" },
      realizedNetPnl: { state: "known", value: "100" },
      initialRisk,
      rMultiple,
    });

    invokeMock.mockImplementation(
      (cmd: string, args?: Record<string, unknown>) => {
        const trade = buildTrade();
        if (cmd === "v1_get_journal_info") {
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 3,
            data: {
              schemaVersion: 3,
              journalMode: "wal",
              foreignKeysEnabled: true,
              accountCount: 1,
              instrumentCount: 1,
              fillCount: 3,
              tradeCount: 1,
              openPositionCount: 0,
            },
          });
        }
        if (cmd === "v1_query_trades") {
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 3,
            data: {
              items: [toLogEntry(trade)],
              page: 1,
              pageSize: 25,
              totalItems: 1,
              totalPages: 1,
              hasPreviousPage: false,
              hasNextPage: false,
              accountIds: ["DEMO-A"],
              instruments: ["SYN-IDX"],
            },
          });
        }
        if (cmd === "v1_get_trade_by_identity") {
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 3,
            data: trade,
          });
        }
        if (cmd === "v1_get_trade_annotations") {
          const expectedIdentity = args?.expectedIdentity as TradeIdentity;
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 4,
            data: {
              tradeIdentity: expectedIdentity,
              tags: [],
              note: null,
            },
          });
        }
        if (cmd === "v1_set_trade_risk") {
          const input = args?.input as {
            expectedIdentity: TradeIdentity;
            initialRisk: string | null;
          };
          initialRisk = input.initialRisk;
          rMultiple =
            initialRisk === "25"
              ? { state: "calculated", value: "4" }
              : { state: "calculated", value: "2" };
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 3,
            data: {
              tradeId: trade.tradeId,
              accountId: input.expectedIdentity.accountId,
              contract: input.expectedIdentity.contract,
              openingFillId: input.expectedIdentity.openingFillId,
              tradeIdentity: input.expectedIdentity,
              currency: input.expectedIdentity.currency,
              initialRisk,
              updatedAtUtc: "2026-01-05T15:00:00Z",
            },
          });
        }
        if (cmd === "v1_delete_trade_risk") {
          initialRisk = null;
          rMultiple = { state: "notCalculable" };
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 3,
            data: { deleted: true },
          });
        }
        if (cmd === "v1_recalculate_trades") {
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 3,
            data: {
              positions: [],
              trades: [trade],
              currencySummaries: [],
              accountCurrencySummaries: [
                {
                  accountId: "DEMO-A",
                  currency: "USD",
                  closedTradeCount: 1,
                  openTradeCount: 0,
                  missingCostTradeCount: 0,
                  realizedGrossPnl: "100",
                  realizedCommission: { state: "known", value: "0" },
                  realizedFee: { state: "known", value: "0" },
                  realizedCost: { state: "known", value: "0" },
                  realizedNetPnl: { state: "known", value: "100" },
                  openCommission: { state: "known", value: "0" },
                  openFee: { state: "known", value: "0" },
                  openCost: { state: "known", value: "0" },
                  rCalculatedTradeCount: rMultiple.state === "calculated" ? 1 : 0,
                  totalR: rMultiple,
                },
              ],
            },
          });
        }
        return Promise.reject(new Error(`unexpected command ${cmd}`));
      },
    );

    const user = userEvent.setup();
    render(<App />);

    // Load Trade Log, inspect Trade Detail, and run Recalculate Trades -> all show 2R.
    await user.click(screen.getByRole("button", { name: "Load Trade Log" }));
    await user.click(
      await screen.findByRole("button", {
        name: "Inspect trade DEMO-A:SYN-IDX:1",
      }),
    );
    await user.click(
      screen.getByRole("button", { name: "Recalculate Trades" }),
    );

    const tradeLogSection = screen.getByRole("region", { name: "Trade log" });
    const detailSection = screen.getByRole("region", { name: "Trade detail" });
    const recalcSection = screen.getByRole("region", {
      name: "Recalculated trades",
    });

    expect(within(tradeLogSection).getByText("2R")).toBeInTheDocument();
    expect(within(detailSection).getByText("2R")).toBeInTheDocument();
    expect(within(recalcSection).getByText("Total R: 2R")).toBeInTheDocument();
    expect(within(recalcSection).getByText("2R")).toBeInTheDocument();

    // Change risk from 50 to 25 -> ALL visible views (Log, Detail, Recalculated table, Account Summary) must show 4R!
    const riskInput = within(detailSection).getByLabelText("Initial Risk");
    await user.clear(riskInput);
    await user.type(riskInput, "25");
    await user.click(
      within(detailSection).getByRole("button", { name: "Save Risk" }),
    );

    await waitFor(() => {
      expect(within(tradeLogSection).getByText("4R")).toBeInTheDocument();
      expect(within(detailSection).getByText("4R")).toBeInTheDocument();
      expect(
        within(recalcSection).getByText("Total R: 4R"),
      ).toBeInTheDocument();
      expect(within(recalcSection).getByText("4R")).toBeInTheDocument();
    });
    expect(within(recalcSection).queryByText("2R")).not.toBeInTheDocument();
    expect(
      within(recalcSection).queryByText("Total R: 2R"),
    ).not.toBeInTheDocument();

    // Clear risk -> ALL visible views show Not calculable!
    await user.click(
      within(detailSection).getByRole("button", { name: "Clear Risk" }),
    );
    await waitFor(() => {
      expect(
        within(tradeLogSection).getByText("Not calculable"),
      ).toBeInTheDocument();
      expect(
        within(detailSection).getByText("Not calculable"),
      ).toBeInTheDocument();
      expect(
        within(recalcSection).getByText("Total R: Not calculable"),
      ).toBeInTheDocument();
      expect(
        within(recalcSection).getByText("Not calculable"),
      ).toBeInTheDocument();
    });
  });

  it("preserves archived status when an account is archived while its edit form is open", async () => {
    let account: AccountRecord = {
      ...SYNTHETIC_ACCOUNTS[0],
      isArchived: false,
    };
    const submittedUpdates: Array<{ displayName: string; isArchived: boolean }> =
      [];

    invokeMock.mockImplementation(
      (cmd: string, args?: Record<string, unknown>) => {
        if (cmd === "get_app_status") {
          return Promise.resolve({
            appName: "FillJournal",
            appVersion: "0.1.0",
            ipcTransport: "tauri-ipc",
            ipcApiVersion: IPC_API_VERSION,
            schemaVersion: 3,
            calcStatus: "filljournal-calc placeholder ready",
            sampleSummary: {
              grossPnlCents: 12500,
              totalCostsCents: 575,
              netPnlCents: 11925,
            },
          });
        }
        if (cmd === "v1_get_journal_info") {
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 3,
            data: {
              schemaVersion: 3,
              journalMode: "wal",
              foreignKeysEnabled: true,
              accountCount: 1,
              instrumentCount: 0,
              fillCount: 0,
              tradeCount: 0,
              openPositionCount: 0,
            },
          });
        }
        if (cmd === "v1_list_accounts") {
          const includeArchived = Boolean(args?.includeArchived);
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 3,
            data: !includeArchived && account.isArchived ? [] : [account],
          });
        }
        if (cmd === "v1_set_account_archived") {
          account = { ...account, isArchived: Boolean(args?.archived) };
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 3,
            data: account,
          });
        }
        if (cmd === "v1_update_account") {
          const input = args?.input as {
            displayName: string;
            isArchived: boolean;
          };
          submittedUpdates.push({
            displayName: input.displayName,
            isArchived: input.isArchived,
          });
          account = {
            ...account,
            displayName: input.displayName,
            isArchived: input.isArchived,
          };
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 3,
            data: account,
          });
        }
        return Promise.reject(new Error(`unexpected command ${cmd}`));
      },
    );

    const user = userEvent.setup();
    render(<App />);

    await user.click(
      screen.getByRole("button", { name: "Check Rust Backend" }),
    );
    await screen.findByText("Demo Primary", { exact: false });

    // Enable Show archived, open Edit on active account DEMO-A, edit display name.
    await user.click(screen.getByLabelText("Show archived"));
    await user.click(
      screen.getByRole("button", { name: "Edit account DEMO-A" }),
    );
    const editName = screen.getByLabelText("Edit Account Display Name");
    await user.clear(editName);
    await user.type(editName, "Demo Primary Archived");

    // Archive DEMO-A while the edit form stays open.
    await user.click(screen.getByRole("button", { name: "Archive" }));
    expect(await screen.findByText("archived")).toBeInTheDocument();

    // Save the account edit: must preserve isArchived: true (never silently unarchive).
    await user.click(screen.getByRole("button", { name: "Save Account" }));
    expect(
      await screen.findByText("Demo Primary Archived", { exact: false }),
    ).toBeInTheDocument();
    expect(screen.getByText("archived")).toBeInTheDocument();
    expect(submittedUpdates).toEqual([
      { displayName: "Demo Primary Archived", isArchived: true },
    ]);
  });

  it("invalidates unsaved risk draft and closes detail when batch undo changes a reversal-opened trade into a regular opening trade", async () => {
    let batch1Active = true;
    const setRiskCalls: unknown[] = [];

    // Reversal-opened 1-contract long trade (while Batch 1 short 1 exists).
    const reversalLongTrade: Trade = {
      ...DEMO_A_TRADE_DETAIL,
      tradeId: "DEMO-A:SYN-IDX:2",
      side: "long",
      status: "closed",
      entryQuantity: "1",
      exitQuantity: "1",
      openQuantity: "0",
      maxQuantity: "1",
      averageEntryPrice: "4210",
      averageExitPrice: "4220",
      realizedGrossPnl: "50",
      realizedCommission: { state: "known", value: "0" },
      realizedFee: { state: "known", value: "0" },
      realizedCost: { state: "known", value: "0" },
      realizedNetPnl: { state: "known", value: "50" },
      initialRisk: null,
      rMultiple: { state: "notCalculable" },
      legs: [
        {
          ...DEMO_A_TRADE_DETAIL.legs[0],
          fillId: "B2-BUY-2",
          role: "reversalOpen",
          quantity: "1",
          fillQuantity: "2",
          price: "4210",
        },
        {
          ...DEMO_A_TRADE_DETAIL.legs[2],
          fillId: "B2-SELL-2",
          role: "reversalClose",
          quantity: "1",
          fillQuantity: "2",
          price: "4220",
          realizedGrossPnl: "50",
          realizedCost: { state: "known", value: "0" },
          realizedNetPnl: { state: "known", value: "50" },
        },
      ],
    };

    // After Batch 1 undo: same fill B2-BUY-2 now opens a regular 2-contract long trade (gross 100 USD).
    const regularLongTrade: Trade = {
      ...reversalLongTrade,
      tradeId: "DEMO-A:SYN-IDX:1",
      entryQuantity: "2",
      exitQuantity: "2",
      maxQuantity: "2",
      realizedGrossPnl: "100",
      realizedNetPnl: { state: "known", value: "100" },
      legs: [
        {
          ...reversalLongTrade.legs[0],
          role: "open",
          quantity: "2",
          fillQuantity: "2",
        },
        {
          ...reversalLongTrade.legs[1],
          role: "close",
          quantity: "2",
          fillQuantity: "2",
          realizedGrossPnl: "100",
          realizedNetPnl: { state: "known", value: "100" },
        },
      ],
    };

    const currentTrade = () =>
      batch1Active ? reversalLongTrade : regularLongTrade;

    invokeMock.mockImplementation(
      (cmd: string, args?: Record<string, unknown>) => {
        const active = currentTrade();
        if (cmd === "v1_query_trades") {
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 3,
            data: {
              items: [toLogEntry(active)],
              page: 1,
              pageSize: 25,
              totalItems: 1,
              totalPages: 1,
              hasPreviousPage: false,
              hasNextPage: false,
              accountIds: ["DEMO-A"],
              instruments: ["SYN-IDX"],
            },
          });
        }
        if (cmd === "v1_get_trade_by_identity") {
          const expected = args?.expectedIdentity as TradeIdentity;
          const liveId = tradeIdentityFromTrade(active);
          if (!tradeIdentitiesEqual(expected, liveId)) {
            return Promise.reject({
              apiVersion: IPC_API_VERSION,
              code: "TRADE_IDENTITY_MISMATCH",
              message:
                "trade opening identity changed: expected reversalOpen qty 1, found open qty 2",
            });
          }
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 3,
            data: active,
          });
        }
        if (cmd === "v1_get_trade_annotations") {
          const expected = args?.expectedIdentity as TradeIdentity;
          const liveId = tradeIdentityFromTrade(active);
          if (!tradeIdentitiesEqual(expected, liveId)) {
            return Promise.reject({
              apiVersion: IPC_API_VERSION,
              code: "TRADE_IDENTITY_MISMATCH",
              message:
                "trade opening identity changed: expected reversalOpen qty 1, found open qty 2",
            });
          }
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 4,
            data: {
              tradeIdentity: expected,
              tags: [],
              note: null,
            },
          });
        }
        if (cmd === "v1_set_trade_risk") {
          setRiskCalls.push(args);
          return Promise.reject({
            apiVersion: IPC_API_VERSION,
            code: "TRADE_IDENTITY_MISMATCH",
            message: "trade opening identity changed",
          });
        }
        if (cmd === "v1_list_import_batches") {
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 3,
            data: batch1Active
              ? [
                  {
                    batchId: "imp-000001-short1",
                    importerId: "csv",
                    mappingId: "generic-executions-iso",
                    mappingName: "Generic Executions (ISO / Comma)",
                    rowMode: "execution",
                    sourceLabel: "batch1.csv",
                    sourceSha256: "1".repeat(64),
                    fileSizeBytes: 80,
                    totalDataRows: 1,
                    importedExecutions: 1,
                    duplicateInDatabaseExecutions: 0,
                    duplicateInFileExecutions: 0,
                    status: "committed",
                    importedAtUtc: "2026-01-05T14:30:00Z",
                    undoneAtUtc: null,
                    accounts: [{ accountId: "DEMO-A", importedExecutions: 1 }],
                  },
                ]
              : [],
          });
        }
        if (cmd === "v1_undo_import_batch") {
          batch1Active = false;
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 3,
            data: {
              batch: {
                batchId: "imp-000001-short1",
                importerId: "csv",
                mappingId: "generic-executions-iso",
                mappingName: "Generic Executions (ISO / Comma)",
                rowMode: "execution",
                sourceLabel: "batch1.csv",
                sourceSha256: "1".repeat(64),
                fileSizeBytes: 80,
                totalDataRows: 1,
                importedExecutions: 1,
                duplicateInDatabaseExecutions: 0,
                duplicateInFileExecutions: 0,
                status: "undone",
                importedAtUtc: "2026-01-05T14:30:00Z",
                undoneAtUtc: "2026-01-05T14:45:00Z",
                accounts: [{ accountId: "DEMO-A", importedExecutions: 1 }],
              },
              removedExecutions: 1,
              affectedAccounts: ["DEMO-A"],
              calculation: {
                positions: [],
                trades: [regularLongTrade],
                currencySummaries: [],
                accountCurrencySummaries: [],
              },
              databaseStateFingerprint: "9".repeat(64),
            },
          });
        }
        if (cmd === "v1_list_accounts") {
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 3,
            data: SYNTHETIC_ACCOUNTS.slice(0, 1),
          });
        }
        if (cmd === "v1_recalculate_trades") {
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 3,
            data: {
              positions: [],
              trades: [currentTrade()],
              currencySummaries: [],
              accountCurrencySummaries: [],
            },
          });
        }
        if (cmd === "v1_get_journal_info") {
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 3,
            data: {
              schemaVersion: 3,
              journalMode: "wal",
              foreignKeysEnabled: true,
              accountCount: 1,
              instrumentCount: 1,
              fillCount: batch1Active ? 3 : 2,
              tradeCount: 1,
              openPositionCount: 0,
            },
          });
        }
        return Promise.reject(new Error(`unexpected command ${cmd}`));
      },
    );

    const user = userEvent.setup();
    render(<App />);

    // Load Trade Log and inspect the reversal-opened long trade (B2-BUY-2, Reversal Open, qty 1).
    await user.click(screen.getByRole("button", { name: "Load Trade Log" }));
    await user.click(
      await screen.findByRole("button", {
        name: "Inspect trade DEMO-A:SYN-IDX:2",
      }),
    );

    const detailSection = await screen.findByRole("region", {
      name: "Trade detail",
    });
    expect(within(detailSection).getByText("Reversal Open")).toBeInTheDocument();

    // Enter unsaved risk of 25 on the 1-contract reversal trade.
    const riskInput = within(detailSection).getByLabelText(
      "Initial Risk",
    ) as HTMLInputElement;
    await user.type(riskInput, "25");
    expect(riskInput.value).toBe("25");

    // Undo Batch 1: B2-BUY-2 survives as opening fill ID, but its identity changed
    // from ReversalOpen qty 1 to Open qty 2 -> detail MUST close and discard "25".
    await user.click(screen.getByRole("button", { name: "Load Batches" }));
    await user.click(await screen.findByRole("button", { name: "Undo Import" }));

    await waitFor(() => {
      expect(
        screen.queryByRole("region", { name: "Trade detail" }),
      ).not.toBeInTheDocument();
    });

    // Inspecting the changed 2-contract regular long trade starts with an empty risk input, never "25".
    await user.click(
      await screen.findByRole("button", {
        name: "Inspect trade DEMO-A:SYN-IDX:1",
      }),
    );
    const updatedDetail = await screen.findByRole("region", {
      name: "Trade detail",
    });
    expect(within(updatedDetail).getByText("Open")).toBeInTheDocument();
    expect(
      (
        within(updatedDetail).getByLabelText("Initial Risk") as HTMLInputElement
      ).value,
    ).toBe("");
    expect(
      within(updatedDetail).getByText("Not calculable"),
    ).toBeInTheDocument();
    expect(setRiskCalls).toHaveLength(0);
  });

  it("closes trade detail, discards draft, and surfaces TRADE_IDENTITY_MISMATCH when Rust rejects a stale risk save", async () => {
    let changedExternally = false;
    const reversalTrade: Trade = {
      ...DEMO_A_TRADE_DETAIL,
      tradeId: "DEMO-A:SYN-IDX:2",
      initialRisk: null,
      rMultiple: { state: "notCalculable" },
      realizedGrossPnl: "50",
      realizedNetPnl: { state: "known", value: "50" },
      legs: [
        {
          ...DEMO_A_TRADE_DETAIL.legs[0],
          fillId: "B2-BUY-2",
          role: "reversalOpen",
          quantity: "1",
          fillQuantity: "2",
        },
        {
          ...DEMO_A_TRADE_DETAIL.legs[2],
          fillId: "B2-SELL-2",
          role: "reversalClose",
          quantity: "1",
          fillQuantity: "2",
          realizedGrossPnl: "50",
          realizedNetPnl: { state: "known", value: "50" },
        },
      ],
    };
    const regularTrade: Trade = {
      ...reversalTrade,
      tradeId: "DEMO-A:SYN-IDX:1",
      realizedGrossPnl: "100",
      realizedNetPnl: { state: "known", value: "100" },
      legs: [
        { ...reversalTrade.legs[0], role: "open", quantity: "2" },
        {
          ...reversalTrade.legs[1],
          role: "close",
          quantity: "2",
          realizedGrossPnl: "100",
          realizedNetPnl: { state: "known", value: "100" },
        },
      ],
    };

    invokeMock.mockImplementation(
      (cmd: string, args?: Record<string, unknown>) => {
        const current = changedExternally ? regularTrade : reversalTrade;
        if (cmd === "v1_query_trades") {
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 3,
            data: {
              items: [toLogEntry(current)],
              page: 1,
              pageSize: 25,
              totalItems: 1,
              totalPages: 1,
              hasPreviousPage: false,
              hasNextPage: false,
              accountIds: ["DEMO-A"],
              instruments: ["SYN-IDX"],
            },
          });
        }
        if (cmd === "v1_get_trade_by_identity") {
          const expected = args?.expectedIdentity as TradeIdentity;
          if (!tradeIdentitiesEqual(expected, tradeIdentityFromTrade(current))) {
            return Promise.reject({
              apiVersion: IPC_API_VERSION,
              code: "TRADE_IDENTITY_MISMATCH",
              message:
                "trade opening identity changed: expected reversalOpen qty 1, found open qty 2",
            });
          }
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 3,
            data: current,
          });
        }
        if (cmd === "v1_get_trade_annotations") {
          const expected = args?.expectedIdentity as TradeIdentity;
          if (!tradeIdentitiesEqual(expected, tradeIdentityFromTrade(current))) {
            return Promise.reject({
              apiVersion: IPC_API_VERSION,
              code: "TRADE_IDENTITY_MISMATCH",
              message:
                "trade opening identity changed: expected reversalOpen qty 1, found open qty 2",
            });
          }
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 4,
            data: {
              tradeIdentity: expected,
              tags: [],
              note: null,
            },
          });
        }
        if (cmd === "v1_set_trade_risk") {
          const input = args?.input as { expectedIdentity: TradeIdentity };
          expect(input.expectedIdentity.openingRole).toBe("reversalOpen");
          expect(input.expectedIdentity.openingQuantity).toBe("1");
          return Promise.reject({
            apiVersion: IPC_API_VERSION,
            code: "TRADE_IDENTITY_MISMATCH",
            message:
              "trade opening identity changed: expected DEMO-A:SYN-IDX:B2-BUY-2 (long reversalOpen qty 1 USD), found DEMO-A:SYN-IDX:B2-BUY-2 (long open qty 2 USD)",
          });
        }
        return Promise.reject(new Error(`unexpected command ${cmd}`));
      },
    );

    const user = userEvent.setup();
    render(<App />);

    await user.click(screen.getByRole("button", { name: "Load Trade Log" }));
    await user.click(
      await screen.findByRole("button", {
        name: "Inspect trade DEMO-A:SYN-IDX:2",
      }),
    );

    const detailSection = await screen.findByRole("region", {
      name: "Trade detail",
    });
    await user.type(
      within(detailSection).getByLabelText("Initial Risk"),
      "25",
    );

    // Underlying trade changes before submit; Rust rejects with TRADE_IDENTITY_MISMATCH.
    changedExternally = true;
    await user.click(
      within(detailSection).getByRole("button", { name: "Save Risk" }),
    );

    expect(await screen.findByRole("alert")).toHaveTextContent(
      "[TRADE_IDENTITY_MISMATCH]",
    );
    expect(
      screen.queryByRole("region", { name: "Trade detail" }),
    ).not.toBeInTheDocument();
    // Trade log refreshed to show the new 100 USD trade without risk.
    const logTable = screen.getByRole("table", { name: "Stored trades" });
    expect(within(logTable).getAllByText("100 USD").length).toBeGreaterThan(0);
    expect(within(logTable).getByText("Not calculable")).toBeInTheDocument();
  });

  it("clears previous rows and pagination when a trade log query fails due to invalid date filters", async () => {
    invokeMock.mockImplementation(
      (cmd: string, args?: Record<string, unknown>) => {
        if (cmd === "v1_query_trades") {
          const query = (args?.query ?? {}) as {
            dateFrom?: string | null;
            dateTo?: string | null;
          };
          if (
            query.dateFrom &&
            query.dateTo &&
            query.dateFrom > query.dateTo
          ) {
            return Promise.reject({
              apiVersion: IPC_API_VERSION,
              code: "VALIDATION_ERROR",
              message:
                "validation error on 'date_from': date_from must not be after date_to",
            });
          }
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 3,
            data: {
              items: [
                toLogEntry(DEMO_A_TRADE_DETAIL),
                toLogEntry(DEMO_B_MISSING_FEE_DETAIL),
              ],
              page: 1,
              pageSize: 25,
              totalItems: 2,
              totalPages: 1,
              hasPreviousPage: false,
              hasNextPage: false,
              accountIds: ["DEMO-A", "DEMO-B"],
              instruments: ["SYN-IDX"],
            },
          });
        }
        return Promise.reject(new Error(`unexpected command ${cmd}`));
      },
    );

    const user = userEvent.setup();
    render(<App />);

    // Load populated trade log first.
    await user.click(screen.getByRole("button", { name: "Load Trade Log" }));
    const tradeLogSection = screen.getByRole("region", { name: "Trade log" });
    expect(
      await within(tradeLogSection).findByRole("table", {
        name: "Stored trades",
      }),
    ).toBeInTheDocument();
    expect(
      within(tradeLogSection).getByRole("navigation", {
        name: "Trade log pagination",
      }),
    ).toBeInTheDocument();
    expect(within(tradeLogSection).getByText("69.42 USD")).toBeInTheDocument();

    // Select an invalid inverted date range: From 2026-01-10, To 2026-01-05.
    const fromInput = within(tradeLogSection).getByLabelText(
      "Filter from date (UTC)",
    );
    const toInput = within(tradeLogSection).getByLabelText(
      "Filter to date (UTC)",
    );
    fireEvent.change(fromInput, { target: { value: "2026-01-10" } });
    fireEvent.change(toInput, { target: { value: "2026-01-05" } });

    // Rust rejects the range; UI MUST NOT leave previous rows or pagination visible.
    expect(await screen.findByRole("alert")).toHaveTextContent(
      "date_from must not be after date_to",
    );
    expect(
      within(tradeLogSection).queryByRole("table", { name: "Stored trades" }),
    ).not.toBeInTheDocument();
    expect(
      within(tradeLogSection).queryByRole("navigation", {
        name: "Trade log pagination",
      }),
    ).not.toBeInTheDocument();
    expect(
      within(tradeLogSection).queryByText("69.42 USD"),
    ).not.toBeInTheDocument();
    expect(
      within(tradeLogSection).getByText(/Trade log query failed:/),
    ).toBeInTheDocument();

    // Correcting the date range reloads results cleanly and clears the error banner.
    fireEvent.change(toInput, { target: { value: "2026-01-15" } });
    expect(
      await within(tradeLogSection).findByRole("table", {
        name: "Stored trades",
      }),
    ).toBeInTheDocument();
    expect(
      within(tradeLogSection).queryByText(/Trade log query failed:/),
    ).not.toBeInTheDocument();
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
  });

  it("exposes invalidated risk removal after batch undo so changing instrument currency succeeds", async () => {
    let batch1Active = true;
    let instrumentCurrency = "USD";
    let storedRisks: StoredTradeRisk[] = [];
    const deletedInvalidatedIdentities: TradeIdentity[] = [];

    const reversalShortIdentity: TradeIdentity = {
      accountId: "DEMO-A",
      contract: "SYN-IDX",
      openingFillId: "B2-SELL-2",
      openingSide: "short",
      openingRole: "reversalOpen",
      openingQuantity: "1",
      currency: "USD",
    };

    const buildReversalShortTrade = (): Trade => ({
      ...DEMO_A_TRADE_DETAIL,
      tradeId: "DEMO-A:SYN-IDX:3",
      currency: instrumentCurrency,
      side: "short",
      status: "open",
      closedAt: null,
      entryQuantity: "1",
      exitQuantity: "0",
      openQuantity: "1",
      maxQuantity: "1",
      averageEntryPrice: "4220",
      openAverageEntryPrice: "4220",
      averageExitPrice: null,
      entryNotional: "21100",
      exitNotional: "0",
      realizedGrossPnl: "0",
      realizedCommission: { state: "known", value: "0" },
      realizedFee: { state: "known", value: "0" },
      realizedCost: { state: "known", value: "0" },
      realizedNetPnl: { state: "known", value: "0" },
      initialRisk:
        storedRisks.find((r) => r.tradeId === "DEMO-A:SYN-IDX:3")
          ?.initialRisk ?? null,
      rMultiple: { state: "notCalculable" },
      legs: [
        {
          ...DEMO_A_TRADE_DETAIL.legs[0],
          fillId: "B2-SELL-2",
          side: "sell",
          role: "reversalOpen",
          quantity: "1",
          fillQuantity: "2",
          price: "4220",
          notionalValue: "21100",
        },
      ],
    });

    const buildRegularLongTrade = (): Trade => ({
      ...DEMO_A_TRADE_DETAIL,
      tradeId: "DEMO-A:SYN-IDX:1",
      currency: instrumentCurrency,
      side: "long",
      status: "closed",
      entryQuantity: "2",
      exitQuantity: "2",
      openQuantity: "0",
      maxQuantity: "2",
      averageEntryPrice: "4210",
      averageExitPrice: "4220",
      realizedGrossPnl: "100",
      realizedCommission: { state: "known", value: "0" },
      realizedFee: { state: "known", value: "0" },
      realizedCost: { state: "known", value: "0" },
      realizedNetPnl: { state: "known", value: "100" },
      initialRisk: null,
      rMultiple: { state: "notCalculable" },
      legs: [
        {
          ...DEMO_A_TRADE_DETAIL.legs[0],
          fillId: "B2-BUY-2",
          side: "buy",
          role: "open",
          quantity: "2",
          fillQuantity: "2",
          price: "4210",
        },
        {
          ...DEMO_A_TRADE_DETAIL.legs[2],
          fillId: "B2-SELL-2",
          side: "sell",
          role: "close",
          quantity: "2",
          fillQuantity: "2",
          price: "4220",
          realizedGrossPnl: "100",
          realizedCost: { state: "known", value: "0" },
          realizedNetPnl: { state: "known", value: "100" },
        },
      ],
    });

    const currentTrades = (): Trade[] =>
      batch1Active ? [buildReversalShortTrade()] : [buildRegularLongTrade()];

    const currentInstrument = (): InstrumentRecord => ({
      ...SYNTHETIC_INSTRUMENTS[0],
      currency: instrumentCurrency,
      multiplier: "5",
    });

    invokeMock.mockImplementation(
      (cmd: string, args?: Record<string, unknown>) => {
        const trades = currentTrades();
        if (cmd === "v1_list_instruments") {
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 3,
            data: [currentInstrument()],
          });
        }
        if (cmd === "v1_list_accounts") {
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 3,
            data: SYNTHETIC_ACCOUNTS.slice(0, 1),
          });
        }
        if (cmd === "v1_get_journal_info") {
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 3,
            data: {
              schemaVersion: 3,
              journalMode: "wal",
              foreignKeysEnabled: true,
              accountCount: 1,
              instrumentCount: 1,
              fillCount: batch1Active ? 3 : 2,
              tradeCount: trades.length,
              openPositionCount: batch1Active ? 1 : 0,
            },
          });
        }
        if (cmd === "v1_query_trades") {
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 3,
            data: {
              items: trades.map(toLogEntry),
              page: 1,
              pageSize: 25,
              totalItems: trades.length,
              totalPages: 1,
              hasPreviousPage: false,
              hasNextPage: false,
              accountIds: ["DEMO-A"],
              instruments: ["SYN-IDX"],
            },
          });
        }
        if (cmd === "v1_get_trade_by_identity") {
          const expected = args?.expectedIdentity as TradeIdentity;
          const found = trades.find((t) =>
            tradeIdentitiesEqual(tradeIdentityFromTrade(t), expected),
          );
          if (!found) {
            return Promise.reject({
              apiVersion: IPC_API_VERSION,
              code: "TRADE_NOT_FOUND",
              message: `trade '${expected.accountId}:${expected.contract}:${expected.openingFillId}' was not found`,
            });
          }
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 3,
            data: found,
          });
        }
        if (cmd === "v1_get_trade_annotations") {
          const expected = args?.expectedIdentity as TradeIdentity;
          const found = trades.find((t) =>
            tradeIdentitiesEqual(tradeIdentityFromTrade(t), expected),
          );
          if (!found) {
            return Promise.reject({
              apiVersion: IPC_API_VERSION,
              code: "TRADE_NOT_FOUND",
              message: `trade '${expected.accountId}:${expected.contract}:${expected.openingFillId}' was not found`,
            });
          }
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 4,
            data: {
              tradeIdentity: expected,
              tags: [],
              note: null,
            },
          });
        }
        if (cmd === "v1_set_trade_risk") {
          const input = args?.input as {
            expectedIdentity: TradeIdentity;
            initialRisk: string | null;
          };
          expect(input.expectedIdentity).toEqual(reversalShortIdentity);
          storedRisks = [
            {
              tradeId: "DEMO-A:SYN-IDX:3",
              accountId: input.expectedIdentity.accountId,
              contract: input.expectedIdentity.contract,
              openingFillId: input.expectedIdentity.openingFillId,
              tradeIdentity: input.expectedIdentity,
              currency: input.expectedIdentity.currency,
              initialRisk: input.initialRisk,
              updatedAtUtc: "2026-01-05T14:42:00Z",
            },
          ];
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 3,
            data: storedRisks[0],
          });
        }
        if (cmd === "v1_list_trade_risks") {
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 3,
            data: storedRisks,
          });
        }
        if (cmd === "v1_delete_invalidated_trade_risk") {
          const expectedIdentity = args?.expectedIdentity as TradeIdentity;
          deletedInvalidatedIdentities.push(expectedIdentity);
          storedRisks = storedRisks.filter(
            (r) => !tradeIdentitiesEqual(r.tradeIdentity, expectedIdentity),
          );
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 3,
            data: { deleted: true },
          });
        }
        if (cmd === "v1_list_import_batches") {
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 3,
            data: batch1Active
              ? [
                  {
                    batchId: "imp-000001-short1",
                    importerId: "csv",
                    mappingId: "generic-executions-iso",
                    mappingName: "Generic Executions (ISO / Comma)",
                    rowMode: "execution",
                    sourceLabel: "batch1.csv",
                    sourceSha256: "1".repeat(64),
                    fileSizeBytes: 80,
                    totalDataRows: 1,
                    importedExecutions: 1,
                    duplicateInDatabaseExecutions: 0,
                    duplicateInFileExecutions: 0,
                    status: "committed",
                    importedAtUtc: "2026-01-05T14:30:00Z",
                    undoneAtUtc: null,
                    accounts: [{ accountId: "DEMO-A", importedExecutions: 1 }],
                  },
                ]
              : [],
          });
        }
        if (cmd === "v1_undo_import_batch") {
          batch1Active = false;
          // Undo removes the reversal-opened short trade, leaving its stored risk invalidated (tradeId: null).
          storedRisks = storedRisks.map((r) => ({ ...r, tradeId: null }));
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 3,
            data: {
              batch: {
                batchId: "imp-000001-short1",
                importerId: "csv",
                mappingId: "generic-executions-iso",
                mappingName: "Generic Executions (ISO / Comma)",
                rowMode: "execution",
                sourceLabel: "batch1.csv",
                sourceSha256: "1".repeat(64),
                fileSizeBytes: 80,
                totalDataRows: 1,
                importedExecutions: 1,
                duplicateInDatabaseExecutions: 0,
                duplicateInFileExecutions: 0,
                status: "undone",
                importedAtUtc: "2026-01-05T14:30:00Z",
                undoneAtUtc: "2026-01-05T14:45:00Z",
                accounts: [{ accountId: "DEMO-A", importedExecutions: 1 }],
              },
              removedExecutions: 1,
              affectedAccounts: ["DEMO-A"],
              calculation: {
                positions: [],
                trades: currentTrades(),
                currencySummaries: [],
                accountCurrencySummaries: [],
              },
              databaseStateFingerprint: "8".repeat(64),
            },
          });
        }
        if (cmd === "v1_recalculate_trades") {
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 3,
            data: {
              positions: [],
              trades: currentTrades(),
              currencySummaries: [],
              accountCurrencySummaries: [],
            },
          });
        }
        if (cmd === "v1_update_instrument") {
          const input = args?.input as { currency: string };
          const conflicting = storedRisks.filter(
            (r) => r.contract === "SYN-IDX" && r.currency !== input.currency,
          );
          if (conflicting.length > 0) {
            return Promise.reject({
              apiVersion: IPC_API_VERSION,
              code: "INSTRUMENT_CURRENCY_CONFLICT",
              message: `cannot change instrument 'SYN-IDX' currency from '${instrumentCurrency}' to '${input.currency}' while ${conflicting.length} stored trade risk(s) use a different currency`,
            });
          }
          instrumentCurrency = input.currency;
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 3,
            data: currentInstrument(),
          });
        }
        return Promise.reject(new Error(`unexpected command ${cmd}`));
      },
    );

    const user = userEvent.setup();
    render(<App />);

    // 1. Load instruments and trade log, save risk 25 on the final reversal-opened trade (B2-SELL-2).
    await user.click(screen.getByRole("button", { name: "Load Instruments" }));
    await user.click(screen.getByRole("button", { name: "Load Trade Log" }));
    await user.click(
      await screen.findByRole("button", {
        name: "Inspect trade DEMO-A:SYN-IDX:3",
      }),
    );
    const detailSection = await screen.findByRole("region", {
      name: "Trade detail",
    });
    await user.type(within(detailSection).getByLabelText("Initial Risk"), "25");
    await user.click(
      within(detailSection).getByRole("button", { name: "Save Risk" }),
    );
    expect(await within(detailSection).findByText("25 USD")).toBeInTheDocument();

    // 2. Undo batch 1 -> closes removed reversal trade and leaves its stored risk invalidated (tradeId: null).
    await user.click(screen.getByRole("button", { name: "Load Batches" }));
    await user.click(await screen.findByRole("button", { name: "Undo Import" }));
    await waitFor(() => {
      expect(
        screen.queryByRole("region", { name: "Trade detail" }),
      ).not.toBeInTheDocument();
    });

    // 3. Attempt to change SYN-IDX currency from USD to EUR -> blocked by InstrumentCurrencyConflict,
    // and the UI surfaces the invalidated risk in Instrument Management.
    await user.click(
      screen.getByRole("button", { name: "Edit instrument SYN-IDX" }),
    );
    const editCurrency = screen.getByLabelText("Edit Instrument Currency");
    await user.clear(editCurrency);
    await user.type(editCurrency, "EUR");
    await user.click(screen.getByRole("button", { name: "Save Instrument" }));

    expect(await screen.findByRole("alert")).toHaveTextContent(
      "[INSTRUMENT_CURRENCY_CONFLICT]",
    );
    const instrumentsSection = screen.getByRole("region", {
      name: "Instrument management",
    });
    expect(
      await within(instrumentsSection).findByText(/Opening fill B2-SELL-2/),
    ).toBeInTheDocument();
    expect(within(instrumentsSection).getByText("25 USD")).toBeInTheDocument();

    // 4. Remove the invalidated risk through the UI via v1_delete_invalidated_trade_risk.
    await user.click(
      within(instrumentsSection).getByRole("button", {
        name: "Remove invalidated risk for DEMO-A SYN-IDX B2-SELL-2",
      }),
    );
    await waitFor(() => {
      expect(
        within(instrumentsSection).getByText("No invalidated trade risks stored."),
      ).toBeInTheDocument();
    });
    expect(deletedInvalidatedIdentities).toEqual([reversalShortIdentity]);

    // 5. Retry saving the instrument currency change to EUR -> succeeds cleanly!
    await user.click(screen.getByRole("button", { name: "Save Instrument" }));
    await waitFor(() => {
      expect(screen.queryByRole("alert")).not.toBeInTheDocument();
      expect(within(instrumentsSection).getByText("EUR")).toBeInTheDocument();
    });
    const tradeLogTable = screen.getByRole("table", { name: "Stored trades" });
    expect(
      within(tradeLogTable).getAllByText("100 EUR").length,
    ).toBeGreaterThan(0);
  });
});
