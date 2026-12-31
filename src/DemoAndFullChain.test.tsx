import {
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import App from "./App";
import {
  AccountRecord,
  BackupRecord,
  CsvExportResult,
  DemoModeStatus,
  IPC_API_VERSION,
  ImportBatchRecord,
  ImportCommitResult,
  ImportPreviewResult,
  InstrumentRecord,
  JournalInfo,
  StoredImportMapping,
  TagRecord,
  Trade,
  TradeAnnotations,
  TradeLogEntry,
  TradeReport,
} from "./ipc";

const invokeMock = vi.fn();

vi.mock("@tauri-apps/api/core", () => ({
  invoke: (...args: unknown[]) => invokeMock(...args),
}));

function wrap<T>(data: T) {
  return Promise.resolve({
    apiVersion: IPC_API_VERSION,
    schemaVersion: 4,
    data,
  });
}

const BUILTIN_ISO_MAPPING: StoredImportMapping = {
  mappingId: "generic-executions-iso",
  name: "Generic Executions (ISO / Comma)",
  description: "Synthetic ISO mapping",
  sourceFormat: "csv",
  rowMode: "execution",
  mappingSchemaVersion: 1,
  mappingJson: JSON.stringify({
    schemaVersion: 1,
    mappingId: "generic-executions-iso",
    name: "Generic Executions (ISO / Comma)",
    rowMode: "execution",
    csv: {
      delimiter: ",",
      quoteChar: '"',
      hasHeader: true,
      skipRows: 0,
      trimFields: true,
      ignoreEmptyRows: true,
      commentPrefix: null,
    },
    numberFormat: {
      decimalSeparator: ".",
      thousandsSeparator: null,
      currencySymbols: [],
      allowParenthesesNegative: false,
      costSignConvention: "nonNegative",
    },
    timestamp: {
      formats: ["rfc3339"],
      timezone: { mode: "requireExplicit" },
    },
    defaults: { accountId: null, contract: null },
    sideValues: { buy: ["buy"], sell: ["sell"] },
    columns: {
      fillId: { header: "fill_id" },
      orderId: { header: "order_id" },
      sequence: { header: "sequence" },
      timestamp: { header: "timestamp" },
      date: null,
      time: null,
      timezone: { header: "timezone" },
      accountId: { header: "account_id" },
      contract: { header: "contract" },
      side: { header: "side" },
      quantity: { header: "quantity" },
      price: { header: "price" },
      commission: { header: "commission" },
      fee: { header: "fee" },
    },
  }),
  isBuiltIn: true,
  createdAtUtc: null,
  updatedAtUtc: null,
};

const USER_ACCOUNT: AccountRecord = {
  accountId: "USER-SIM",
  displayName: "User Personal Journal",
  accountKind: "sim",
  baseCurrency: "USD",
  broker: "Synthetic Broker",
  isArchived: false,
  notes: null,
  createdAtUtc: "2026-01-05T10:00:00Z",
  updatedAtUtc: "2026-01-05T10:00:00Z",
};

const DEMO_ACCOUNTS: AccountRecord[] = [
  {
    accountId: "DEMO-A",
    displayName: "Demo Primary",
    accountKind: "demo",
    baseCurrency: "USD",
    broker: "Synthetic Demo Broker",
    isArchived: false,
    notes: "Synthetic demo account",
    createdAtUtc: "2026-01-05T14:30:00Z",
    updatedAtUtc: "2026-01-05T14:30:00Z",
  },
  {
    accountId: "PAPER-A",
    displayName: "Paper Trading",
    accountKind: "paper",
    baseCurrency: "USD",
    broker: "Synthetic Demo Broker",
    isArchived: false,
    notes: "Synthetic demo account",
    createdAtUtc: "2026-01-05T14:30:00Z",
    updatedAtUtc: "2026-01-05T14:30:00Z",
  },
];

const DEMO_INSTRUMENT: InstrumentRecord = {
  symbol: "SYN-IDX",
  rootSymbol: "SYN-IDX",
  name: "Synthetic Index Micro",
  assetClass: "future",
  currency: "USD",
  multiplier: "5",
  tickSize: "0.25",
  createdAtUtc: "2026-01-05T14:30:00Z",
  updatedAtUtc: "2026-01-05T14:30:00Z",
};

const USER_TRADE_ENTRY: TradeLogEntry = {
  tradeId: "USER-SIM:SYN-IDX:1",
  accountId: "USER-SIM",
  contract: "SYN-IDX",
  instrument: "SYN-IDX",
  currency: "USD",
  contractMultiplier: "5",
  side: "long",
  status: "closed",
  openedAt: "2026-01-04T14:30:00Z",
  closedAt: "2026-01-04T14:40:00Z",
  openingFillId: "U-1",
  tradeIdentity: {
    accountId: "USER-SIM",
    contract: "SYN-IDX",
    openingFillId: "U-1",
    openingSide: "long",
    openingRole: "open",
    openingQuantity: "1",
    currency: "USD",
  },
  entryQuantity: "1",
  exitQuantity: "1",
  openQuantity: "0",
  maxQuantity: "1",
  averageEntryPrice: "4100",
  openAverageEntryPrice: null,
  averageExitPrice: "4110",
  entryNotional: "20500",
  exitNotional: "20550",
  realizedGrossPnl: "50",
  realizedCommission: { state: "known", value: "1.3" },
  realizedFee: { state: "known", value: "0.56" },
  realizedCost: { state: "known", value: "1.86" },
  realizedNetPnl: { state: "known", value: "48.14" },
  openCommission: { state: "known", value: "0" },
  openFee: { state: "known", value: "0" },
  openCost: { state: "known", value: "0" },
  initialRisk: "24.07",
  rMultiple: { state: "calculated", value: "2" },
  hasMissingFee: false,
  hasMissingCost: false,
  executionCount: 2,
  tags: [],
  hasNote: false,
};

const DEMO_TRADE_ENTRY: TradeLogEntry = {
  tradeId: "DEMO-A:SYN-IDX:1",
  accountId: "DEMO-A",
  contract: "SYN-IDX",
  instrument: "SYN-IDX",
  currency: "USD",
  contractMultiplier: "5",
  side: "long",
  status: "closed",
  openedAt: "2026-01-05T14:30:00Z",
  closedAt: "2026-01-05T14:40:00Z",
  openingFillId: "FILL-0001",
  tradeIdentity: {
    accountId: "DEMO-A",
    contract: "SYN-IDX",
    openingFillId: "FILL-0001",
    openingSide: "long",
    openingRole: "open",
    openingQuantity: "2",
    currency: "USD",
  },
  entryQuantity: "2",
  exitQuantity: "2",
  openQuantity: "0",
  maxQuantity: "2",
  averageEntryPrice: "4200",
  openAverageEntryPrice: null,
  averageExitPrice: "4205",
  entryNotional: "42000",
  exitNotional: "42050",
  realizedGrossPnl: "50",
  realizedCommission: { state: "known", value: "2.6" },
  realizedFee: { state: "known", value: "1.12" },
  realizedCost: { state: "known", value: "3.72" },
  realizedNetPnl: { state: "known", value: "46.28" },
  openCommission: { state: "known", value: "0" },
  openFee: { state: "known", value: "0" },
  openCost: { state: "known", value: "0" },
  initialRisk: "23.14",
  rMultiple: { state: "calculated", value: "2" },
  hasMissingFee: false,
  hasMissingCost: false,
  executionCount: 2,
  tags: [{ tagId: 1, name: "Breakout Review" }],
  hasNote: true,
};

function makeEmptyReport(): TradeReport {
  return {
    separateSimulationAccounts: true,
    isEmpty: true,
    totalTradeCount: 0,
    liveTradeCount: 0,
    simulationTradeCount: 0,
    missingCostTradeCount: 0,
    missingFeeTradeCount: 0,
    currencies: [],
    sections: [],
  };
}

function makeSingleTradeReport(
  accountId: string,
  tagName: string | null,
  netPnl: string,
): TradeReport {
  const metrics = {
    tradeCount: 1,
    closedTradeCount: 1,
    openTradeCount: 0,
    winningTradeCount: 1,
    losingTradeCount: 0,
    breakevenTradeCount: 0,
    unknownOutcomeTradeCount: 0,
    winRate: { state: "calculated" as const, value: "100" },
    realizedGrossPnl: "50",
    realizedCommission: { state: "known" as const, value: "2.6" },
    realizedFee: { state: "known" as const, value: "1.12" },
    realizedCost: { state: "known" as const, value: "3.72" },
    realizedNetPnl: { state: "known" as const, value: netPnl },
    openCommission: { state: "known" as const, value: "0" },
    openFee: { state: "known" as const, value: "0" },
    openCost: { state: "known" as const, value: "0" },
    rCalculatedTradeCount: 1,
    rUnknownTradeCount: 0,
    rNotCalculableTradeCount: 0,
    totalR: { state: "calculated" as const, value: "2" },
    averageR: { state: "calculated" as const, value: "2" },
    missingCostTradeCount: 0,
    missingFeeTradeCount: 0,
    missingRealizedCostTradeCount: 0,
    missingOpenCostTradeCount: 0,
  };
  return {
    separateSimulationAccounts: true,
    isEmpty: false,
    totalTradeCount: 1,
    liveTradeCount: 0,
    simulationTradeCount: 1,
    missingCostTradeCount: 0,
    missingFeeTradeCount: 0,
    currencies: ["USD"],
    sections: [
      {
        scope: "simulation",
        label: "Simulation Accounts",
        isSimulation: true,
        tradeCount: 1,
        missingCostTradeCount: 0,
        missingFeeTradeCount: 0,
        accountIds: [accountId],
        currencies: [
          {
            currency: "USD",
            summary: metrics,
            realizedCurve: {
              points: [
                {
                  pointIndex: 1,
                  tradeId: `${accountId}:SYN-IDX:1`,
                  accountId,
                  contract: "SYN-IDX",
                  instrument: "SYN-IDX",
                  timestampUtc: "2026-01-05T14:40:00Z",
                  dayUtc: "2026-01-05",
                  tradeRealizedGrossPnl: "50",
                  tradeRealizedCost: { state: "known", value: "3.72" },
                  tradeRealizedNetPnl: { state: "known", value: netPnl },
                  cumulativeRealizedGrossPnl: "50",
                  cumulativeRealizedCost: { state: "known", value: "3.72" },
                  cumulativeRealizedNetPnl: { state: "known", value: netPnl },
                  hasMissingCost: false,
                  xPermille: 1000,
                  grossYPermille: 0,
                  netYPermille: 74,
                },
              ],
              minValue: "0",
              maxValue: "50",
              zeroYPermille: 1000,
              hasUnknownNetSegment: false,
            },
            byInstrument: [
              {
                instrument: "SYN-IDX",
                contracts: ["SYN-IDX"],
                metrics,
                chart: { grossMagnitudePermille: 1000, netMagnitudePermille: 926 },
              },
            ],
            byTag: [
              {
                tagId: tagName ? 1 : null,
                tagName: tagName ?? "Untagged",
                isUntagged: !tagName,
                metrics,
                chart: { grossMagnitudePermille: 1000, netMagnitudePermille: 926 },
              },
            ],
            byAccount: [
              {
                accountId,
                displayName: accountId,
                accountKind: "demo",
                isSimulation: true,
                metrics,
                chart: { grossMagnitudePermille: 1000, netMagnitudePermille: 926 },
              },
            ],
            byDay: [
              {
                dayUtc: "2026-01-05",
                metrics,
                chart: { grossMagnitudePermille: 1000, netMagnitudePermille: 926 },
              },
            ],
            hasMultiTagOverlap: false,
          },
        ],
      },
    ],
  };
}

describe("Phase 15 Separate Demo Mode and Full-Chain UI Flow", () => {
  beforeEach(() => {
    invokeMock.mockReset();
    delete (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__;
  });

  afterEach(() => {
    vi.restoreAllMocks();
    delete (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__;
  });

  it("enters, resets, exits, and removes isolated Demo Mode without touching user journal data or passing paths", async () => {
    (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__ = {};

    let activeMode: "user" | "demo" = "user";
    let demoExists = false;

    const userInfo: JournalInfo = {
      schemaVersion: 4,
      journalMode: "wal",
      foreignKeysEnabled: true,
      accountCount: 1,
      instrumentCount: 1,
      fillCount: 2,
      tradeCount: 1,
      openPositionCount: 0,
    };

    const demoInfo: JournalInfo = {
      schemaVersion: 4,
      journalMode: "wal",
      foreignKeysEnabled: true,
      accountCount: 2,
      instrumentCount: 1,
      fillCount: 2,
      tradeCount: 1,
      openPositionCount: 0,
    };

    function currentDemoStatus(): DemoModeStatus {
      return {
        activeMode,
        demoExists,
        demoSeed: 20260105,
        demoAccountCount: demoExists ? 2 : 0,
        demoInstrumentCount: demoExists ? 1 : 0,
        demoFillCount: demoExists ? 2 : 0,
        demoTradeCount: demoExists ? 1 : 0,
        demoTagCount: demoExists ? 1 : 0,
        demoNoteCount: demoExists ? 1 : 0,
        demoBackupCount: 0,
        userJournalProtected: true,
      };
    }

    invokeMock.mockImplementation((cmd: string, args?: Record<string, unknown>) => {
      if (args) {
        expect(args).not.toHaveProperty("path");
        expect(args).not.toHaveProperty("filePath");
      }
      if (cmd === "v1_get_demo_status") {
        return wrap(currentDemoStatus());
      }
      if (cmd === "v1_enter_demo_mode") {
        const seededFresh = !demoExists;
        demoExists = true;
        activeMode = "demo";
        return wrap({
          status: currentDemoStatus(),
          journalInfo: demoInfo,
          seededFresh,
        });
      }
      if (cmd === "v1_reset_demo_mode") {
        demoExists = true;
        activeMode = "demo";
        return wrap({
          status: currentDemoStatus(),
          journalInfo: demoInfo,
          seededFresh: true,
        });
      }
      if (cmd === "v1_exit_demo_mode") {
        activeMode = "user";
        return wrap({
          status: currentDemoStatus(),
          journalInfo: userInfo,
          seededFresh: false,
        });
      }
      if (cmd === "v1_remove_demo_data") {
        const switchedToUserJournal = activeMode === "demo";
        const removedDemoDatabase = demoExists;
        activeMode = "user";
        demoExists = false;
        return wrap({
          status: currentDemoStatus(),
          journalInfo: userInfo,
          removedDemoDatabase,
          removedDemoBackups: 0,
          switchedToUserJournal,
        });
      }
      if (cmd === "v1_get_journal_info") {
        return wrap(activeMode === "demo" ? demoInfo : userInfo);
      }
      if (cmd === "v1_list_accounts") {
        return wrap(activeMode === "demo" ? DEMO_ACCOUNTS : [USER_ACCOUNT]);
      }
      if (cmd === "v1_list_instruments") {
        return wrap([DEMO_INSTRUMENT]);
      }
      if (cmd === "v1_list_import_mappings") {
        return wrap([BUILTIN_ISO_MAPPING]);
      }
      if (cmd === "v1_list_import_batches") {
        return wrap([]);
      }
      if (cmd === "v1_list_tags") {
        return wrap(
          activeMode === "demo"
            ? [
                {
                  tagId: 1,
                  name: "Breakout Review",
                  tradeCount: 1,
                  createdAtUtc: "2026-01-05T14:40:00Z",
                  updatedAtUtc: "2026-01-05T14:40:00Z",
                },
              ]
            : [],
        );
      }
      if (cmd === "v1_list_backups") {
        return wrap([]);
      }
      if (cmd === "v1_query_trades") {
        const entry =
          activeMode === "demo" ? DEMO_TRADE_ENTRY : USER_TRADE_ENTRY;
        return wrap({
          items: [entry],
          page: 1,
          pageSize: 25,
          totalItems: 1,
          totalPages: 1,
          hasPreviousPage: false,
          hasNextPage: false,
          accountIds: [entry.accountId],
          instruments: ["SYN-IDX"],
        });
      }
      if (cmd === "v1_query_report") {
        return wrap(
          activeMode === "demo"
            ? makeSingleTradeReport("DEMO-A", "Breakout Review", "46.28")
            : makeSingleTradeReport("USER-SIM", null, "48.14"),
        );
      }
      throw new Error(`Unexpected command: ${cmd}`);
    });

    render(<App />);

    const demoSection = screen.getByRole("region", { name: "Demo mode" });
    const tradeLog = screen.getByRole("region", { name: "Trade log" });

    // Initial state: user's own journal is loaded.
    await waitFor(() => {
      expect(within(tradeLog).getByText("48.14 USD")).toBeInTheDocument();
    });
    expect(within(demoSection).getByText("YOUR JOURNAL")).toBeInTheDocument();

    // Enter isolated Demo Mode.
    fireEvent.click(
      within(demoSection).getByRole("button", { name: "Enter Demo Mode" }),
    );
    await waitFor(() => {
      expect(
        within(demoSection).getByText("DEMO MODE · SYNTHETIC DATA ONLY"),
      ).toBeInTheDocument();
      const currentTradeLog = screen.getByRole("region", { name: "Trade log" });
      expect(within(currentTradeLog).getByText("46.28 USD")).toBeInTheDocument();
      expect(
        within(currentTradeLog).queryByText("48.14 USD"),
      ).not.toBeInTheDocument();
    });

    // Reset Demo Data stays in Demo Mode with fresh synthetic data.
    fireEvent.click(
      within(demoSection).getByRole("button", { name: "Reset Demo Data" }),
    );
    await waitFor(() => {
      expect(
        within(demoSection).getByText(/Reset Demo Mode to fresh synthetic data/),
      ).toBeInTheDocument();
    });

    // Exit Demo Mode returns to the user's untouched journal while demo stays saved.
    fireEvent.click(
      within(demoSection).getByRole("button", { name: "Exit Demo Mode" }),
    );
    await waitFor(() => {
      expect(within(demoSection).getByText("YOUR JOURNAL")).toBeInTheDocument();
      expect(
        within(screen.getByRole("region", { name: "Trade log" })).getByText(
          "48.14 USD",
        ),
      ).toBeInTheDocument();
    });
    expect(
      within(demoSection).getByRole("button", { name: "Remove Demo Data" }),
    ).toBeInTheDocument();

    // Remove Demo Data from User Mode deletes only demo data and preserves user's journal.
    fireEvent.click(
      within(demoSection).getByRole("button", { name: "Remove Demo Data" }),
    );
    await waitFor(() => {
      expect(
        within(demoSection).getByText(
          /Removed isolated demo data.*Your own journal was not modified/,
        ),
      ).toBeInTheDocument();
    });
    expect(
      within(demoSection).queryByRole("button", { name: "Remove Demo Data" }),
    ).not.toBeInTheDocument();
    expect(
      within(screen.getByRole("region", { name: "Trade log" })).getByText(
        "48.14 USD",
      ),
    ).toBeInTheDocument();
  });

  it("executes the full UI chain: CSV import -> Trade Log -> Tag -> Note -> Report -> Backup & Safe CSV Export", async () => {
    (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__ = {};
    const createObjectUrlMock = vi.fn(() => "blob:synthetic-e2e");
    const revokeObjectUrlMock = vi.fn();
    vi.spyOn(HTMLAnchorElement.prototype, "click").mockImplementation(() => {});
    vi.stubGlobal("URL", {
      ...URL,
      createObjectURL: createObjectUrlMock,
      revokeObjectURL: revokeObjectUrlMock,
    });

    let imported = false;
    let tags: TagRecord[] = [];
    let attachedTagIds: number[] = [];
    let savedNoteBody: string | null = null;
    let backups: BackupRecord[] = [];

    const tradeIdentity = DEMO_TRADE_ENTRY.tradeIdentity;
    const importedTradeDetail: Trade = {
      tradeId: DEMO_TRADE_ENTRY.tradeId,
      accountId: "DEMO-A",
      contract: "SYN-IDX",
      instrument: "SYN-IDX",
      currency: "USD",
      contractMultiplier: "5",
      side: "long",
      status: "closed",
      openedAt: "2026-01-05T14:30:00Z",
      closedAt: "2026-01-05T14:40:00Z",
      entryQuantity: "2",
      exitQuantity: "2",
      openQuantity: "0",
      maxQuantity: "2",
      averageEntryPrice: "4200",
      openAverageEntryPrice: null,
      averageExitPrice: "4205",
      entryNotional: "42000",
      exitNotional: "42050",
      realizedGrossPnl: "50",
      realizedCommission: { state: "known", value: "2.6" },
      realizedFee: { state: "known", value: "1.12" },
      realizedCost: { state: "known", value: "3.72" },
      realizedNetPnl: { state: "known", value: "46.28" },
      openCommission: { state: "known", value: "0" },
      openFee: { state: "known", value: "0" },
      openCost: { state: "known", value: "0" },
      initialRisk: "23.14",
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
          commission: "1.3",
          fee: "0.56",
          allocatedCommission: { state: "known", value: "1.3" },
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
          timestampUtc: "2026-01-05T14:40:00Z",
          side: "sell",
          role: "close",
          quantity: "2",
          fillQuantity: "2",
          price: "4205",
          notionalValue: "42050",
          matchedEntryPrice: "4200",
          positionQuantityAfter: "0",
          positionAverageEntryPriceAfter: null,
          commission: "1.3",
          fee: "0.56",
          allocatedCommission: { state: "known", value: "1.3" },
          allocatedFee: { state: "known", value: "0.56" },
          allocatedCost: { state: "known", value: "1.86" },
          matchedEntryCost: { state: "known", value: "1.86" },
          realizedGrossPnl: "50",
          realizedCost: { state: "known", value: "3.72" },
          realizedNetPnl: { state: "known", value: "46.28" },
        },
      ],
    };

    const previewResult: ImportPreviewResult = {
      importerId: "csv",
      mappingId: "generic-executions-iso",
      mappingName: "Generic Executions (ISO / Comma)",
      rowMode: "execution",
      sourceLabel: "synthetic.csv",
      sourceSha256: "1111111111111111111111111111111111111111111111111111111111111111",
      decisionFingerprint:
        "2222222222222222222222222222222222222222222222222222222222222222",
      databaseStateFingerprint:
        "3333333333333333333333333333333333333333333333333333333333333333",
      fileSizeBytes: 160,
      maxFileBytes: 10485760,
      headers: [
        "fill_id",
        "timestamp",
        "account_id",
        "contract",
        "side",
        "quantity",
        "price",
        "commission",
        "fee",
      ],
      warnings: [],
      readyToImport: true,
      summary: {
        totalDataRows: 2,
        newRows: 2,
        duplicateRows: 0,
        partialDuplicateRows: 0,
        invalidRows: 0,
        needsUserInputRows: 0,
        totalGeneratedExecutions: 2,
        newExecutions: 2,
        duplicateInDatabaseExecutions: 0,
        duplicateInFileExecutions: 0,
        pendingQuestionCount: 0,
        missingAccounts: [],
        missingInstruments: [],
      },
      accountSummaries: [
        {
          accountId: "DEMO-A",
          existsInDatabase: true,
          newExecutions: 2,
          duplicateInDatabaseExecutions: 0,
          duplicateInFileExecutions: 0,
          contracts: ["SYN-IDX"],
        },
      ],
      questions: [],
      rows: [],
      candidateFills: [],
      simulation: { state: "skipped", reason: "ok", missingInstruments: [] },
    };

    const batchRecord: ImportBatchRecord = {
      batchId: "BATCH-E2E-1",
      importerId: "csv",
      mappingId: "generic-executions-iso",
      mappingName: "Generic Executions (ISO / Comma)",
      rowMode: "execution",
      sourceLabel: "synthetic.csv",
      sourceSha256: previewResult.sourceSha256 ?? "",
      fileSizeBytes: 160,
      totalDataRows: 2,
      importedExecutions: 2,
      duplicateInDatabaseExecutions: 0,
      duplicateInFileExecutions: 0,
      status: "committed",
      importedAtUtc: "2026-01-05T14:45:00Z",
      undoneAtUtc: null,
      accounts: [{ accountId: "DEMO-A", importedExecutions: 2 }],
    };

    function currentAnnotations(): TradeAnnotations {
      return {
        tradeIdentity,
        tags: tags
          .filter((t) => attachedTagIds.includes(t.tagId))
          .map((t) => ({ tagId: t.tagId, name: t.name })),
        note: savedNoteBody
          ? {
              accountId: tradeIdentity.accountId,
              contract: tradeIdentity.contract,
              openingFillId: tradeIdentity.openingFillId,
              body: savedNoteBody,
              createdAtUtc: "2026-01-05T14:50:00Z",
              updatedAtUtc: "2026-01-05T14:50:00Z",
            }
          : null,
      };
    }

    invokeMock.mockImplementation((cmd: string, args?: Record<string, unknown>) => {
      if (cmd === "v1_get_demo_status") {
        return wrap({
          activeMode: "user",
          demoExists: false,
          demoSeed: 20260105,
          demoAccountCount: 0,
          demoInstrumentCount: 0,
          demoFillCount: 0,
          demoTradeCount: 0,
          demoTagCount: 0,
          demoNoteCount: 0,
          demoBackupCount: 0,
          userJournalProtected: true,
        });
      }
      if (cmd === "v1_get_journal_info") {
        return wrap({
          schemaVersion: 4,
          journalMode: "wal",
          foreignKeysEnabled: true,
          accountCount: 1,
          instrumentCount: 1,
          fillCount: imported ? 2 : 0,
          tradeCount: imported ? 1 : 0,
          openPositionCount: 0,
        });
      }
      if (cmd === "v1_list_accounts") {
        return wrap([DEMO_ACCOUNTS[0]]);
      }
      if (cmd === "v1_list_instruments") {
        return wrap([DEMO_INSTRUMENT]);
      }
      if (cmd === "v1_list_import_mappings") {
        return wrap([BUILTIN_ISO_MAPPING]);
      }
      if (cmd === "v1_list_import_batches") {
        return wrap(imported ? [batchRecord] : []);
      }
      if (cmd === "v1_preview_csv_import") {
        return wrap(previewResult);
      }
      if (cmd === "v1_confirm_csv_import") {
        imported = true;
        const result: ImportCommitResult = {
          status: "committed",
          batch: batchRecord,
          importedExecutions: 2,
          duplicateInDatabaseExecutions: 0,
          duplicateInFileExecutions: 0,
          affectedAccounts: ["DEMO-A"],
          calculation: {
            positions: [],
            trades: [importedTradeDetail],
            currencySummaries: [],
            accountCurrencySummaries: [],
          },
          databaseStateFingerprint:
            "4444444444444444444444444444444444444444444444444444444444444444",
        };
        return wrap(result);
      }
      if (cmd === "v1_recalculate_trades") {
        return wrap({
          positions: [],
          trades: imported ? [importedTradeDetail] : [],
          currencySummaries: [],
          accountCurrencySummaries: [],
        });
      }
      if (cmd === "v1_query_trades") {
        const entry: TradeLogEntry = {
          ...DEMO_TRADE_ENTRY,
          tags: currentAnnotations().tags,
          hasNote: savedNoteBody !== null,
        };
        return wrap({
          items: imported ? [entry] : [],
          page: 1,
          pageSize: 25,
          totalItems: imported ? 1 : 0,
          totalPages: imported ? 1 : 0,
          hasPreviousPage: false,
          hasNextPage: false,
          accountIds: imported ? ["DEMO-A"] : [],
          instruments: imported ? ["SYN-IDX"] : [],
        });
      }
      if (cmd === "v1_get_trade_by_identity") {
        return wrap(importedTradeDetail);
      }
      if (cmd === "v1_get_trade_annotations") {
        return wrap(currentAnnotations());
      }
      if (cmd === "v1_list_tags") {
        return wrap(
          tags.map((t) => ({
            ...t,
            tradeCount: attachedTagIds.includes(t.tagId) ? 1 : 0,
          })),
        );
      }
      if (cmd === "v1_create_tag") {
        const input = args?.input as { name: string };
        const created: TagRecord = {
          tagId: 1,
          name: input.name,
          tradeCount: 0,
          createdAtUtc: "2026-01-05T14:46:00Z",
          updatedAtUtc: "2026-01-05T14:46:00Z",
        };
        tags = [created];
        return wrap(created);
      }
      if (cmd === "v1_attach_trade_tag") {
        const input = args?.input as { tagId: number };
        if (!attachedTagIds.includes(input.tagId)) {
          attachedTagIds = [...attachedTagIds, input.tagId];
        }
        return wrap(currentAnnotations());
      }
      if (cmd === "v1_set_trade_note") {
        const input = args?.input as { body: string };
        savedNoteBody = input.body;
        return wrap(currentAnnotations().note);
      }
      if (cmd === "v1_query_report") {
        if (!imported) {
          return wrap(makeEmptyReport());
        }
        const attachedTagName =
          attachedTagIds.length > 0 ? tags[0]?.name ?? null : null;
        return wrap(makeSingleTradeReport("DEMO-A", attachedTagName, "46.28"));
      }
      if (cmd === "v1_list_backups") {
        return wrap(backups);
      }
      if (cmd === "v1_create_backup") {
        const backup: BackupRecord = {
          backupId: "filljournal-backup-v4-20260105T150000Z-0001.sqlite3",
          reason: { kind: "manual" },
          schemaVersion: 4,
          createdAtUtc: "2026-01-05T15:00:00Z",
          sizeBytes: 40960,
          sha256:
            "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
          databaseStateFingerprint:
            "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
          accountCount: 1,
          instrumentCount: 1,
          fillCount: 2,
          tradeCount: 1,
          openPositionCount: 0,
          tagCount: tags.length,
          noteCount: savedNoteBody ? 1 : 0,
        };
        backups = [backup];
        return wrap({ backup, bytesBase64: null });
      }
      if (cmd === "v1_export_csv") {
        const result: CsvExportResult = {
          dataset: "trades",
          suggestedFileName: "filljournal-trades-v4-20260105T150100Z.csv",
          schemaVersion: 4,
          rowCount: 1,
          sanitizedCellCount: 0,
          sizeBytes: 256,
          sha256:
            "cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc",
          csvContent: "trade_id,account_id,realized_net_pnl\nDEMO-A:SYN-IDX:1,DEMO-A,46.28\n",
        };
        return wrap(result);
      }
      throw new Error(`Unexpected command: ${cmd}`);
    });

    render(<App />);
    await waitFor(() => {
      expect(screen.getByText("0 trades")).toBeInTheDocument();
    });

    // 1. Import CSV (fast fireEvent.change avoids slow keystroke simulation on Windows CI)
    const csvTextarea = screen.getByLabelText("CSV Content");
    fireEvent.change(csvTextarea, {
      target: {
        value:
          "fill_id,timestamp,account_id,contract,side,quantity,price,commission,fee\nFILL-0001,2026-01-05T14:30:00Z,DEMO-A,SYN-IDX,buy,2,4200,1.30,0.56\nFILL-0002,2026-01-05T14:40:00Z,DEMO-A,SYN-IDX,sell,2,4205,1.30,0.56",
      },
    });
    fireEvent.click(screen.getByRole("button", { name: "Preview CSV Import" }));

    const confirmButton = await screen.findByRole("button", {
      name: "Confirm & Commit Import",
    });
    fireEvent.click(confirmButton);

    // 2. Trade Log reflects committed trade
    const tradeLog = screen.getByRole("region", { name: "Trade log" });
    await waitFor(() => {
      expect(within(tradeLog).getByText("46.28 USD")).toBeInTheDocument();
    });

    // 3. Create Tag and inspect Trade Detail to attach Tag and save Note
    const tagsSection = screen.getByRole("region", { name: "Tag management" });
    fireEvent.change(within(tagsSection).getByLabelText("New tag name"), {
      target: { value: "E2E Breakout" },
    });
    fireEvent.click(
      within(tagsSection).getByRole("button", { name: "Create Tag" }),
    );
    await waitFor(() => {
      expect(within(tagsSection).getByText("E2E Breakout")).toBeInTheDocument();
    });

    fireEvent.click(
      within(tradeLog).getByRole("button", {
        name: "Inspect trade DEMO-A:SYN-IDX:1",
      }),
    );
    const detailSection = await screen.findByRole("region", {
      name: "Trade detail",
    });
    await waitFor(() => {
      expect(
        within(detailSection).getByRole("button", { name: "Attach Tag" }),
      ).toBeInTheDocument();
    });
    fireEvent.click(
      within(detailSection).getByRole("button", { name: "Attach Tag" }),
    );
    await waitFor(() => {
      expect(
        within(detailSection).getByRole("button", {
          name: "Remove tag E2E Breakout",
        }),
      ).toBeInTheDocument();
    });

    const noteTextarea = within(detailSection).getByRole("textbox", {
      name: "Trade note",
    });
    fireEvent.change(noteTextarea, {
      target: { value: "**Full-chain synthetic note** verified cleanly." },
    });
    fireEvent.click(
      within(detailSection).getByRole("button", { name: "Save Note" }),
    );

    await waitFor(() => {
      expect(
        within(detailSection).getByTestId("trade-note-display"),
      ).toHaveTextContent("**Full-chain synthetic note** verified cleanly.");
    });

    // Toggle Safe Markdown rendering on the saved note
    fireEvent.click(
      within(detailSection).getByRole("button", { name: "Safe Markdown" }),
    );
    await waitFor(() => {
      const display = within(detailSection).getByTestId("trade-note-display");
      expect(display.querySelector("strong")?.textContent).toBe(
        "Full-chain synthetic note",
      );
    });

    // 4. Report reflects imported trade and attached tag
    const reportsSection = screen.getByRole("region", {
      name: "Reports",
    });
    fireEvent.click(within(reportsSection).getByRole("tab", { name: "By Tag" }));
    await waitFor(() => {
      expect(
        within(reportsSection).getAllByText("E2E Breakout").length,
      ).toBeGreaterThanOrEqual(1);
      expect(
        within(reportsSection).getAllByText("100%").length,
      ).toBeGreaterThanOrEqual(1);
    });

    // 5. Create Backup & Export Safe CSV
    const backupSection = screen.getByRole("region", {
      name: "Backup, restore, and export",
    });
    fireEvent.click(
      within(backupSection).getByRole("button", { name: "Create Backup" }),
    );
    await waitFor(() => {
      expect(
        within(backupSection).getByText(
          "filljournal-backup-v4-20260105T150000Z-0001.sqlite3",
        ),
      ).toBeInTheDocument();
      expect(
        within(backupSection).getByText(/1 acct, 2 fills, 1 trades, 1 tags, 1 notes/),
      ).toBeInTheDocument();
    });

    fireEvent.click(
      within(backupSection).getByRole("button", { name: "Export Safe CSV" }),
    );
    await waitFor(() => {
      expect(
        within(backupSection).getByText(
          "filljournal-trades-v4-20260105T150100Z.csv",
        ),
      ).toBeInTheDocument();
    });
    expect(createObjectUrlMock).toHaveBeenCalledTimes(1);
    expect(revokeObjectUrlMock).toHaveBeenCalledTimes(1);
  });

  it("clears personal CSV content, file bytes, preview, and pending child editing drafts across workspace switches", async () => {
    (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__ = {};

    let activeMode: "user" | "demo" = "user";
    const userInfo: JournalInfo = {
      schemaVersion: 4,
      journalMode: "wal",
      foreignKeysEnabled: true,
      accountCount: 1,
      instrumentCount: 1,
      fillCount: 2,
      tradeCount: 1,
      openPositionCount: 0,
    };
    const demoInfo: JournalInfo = {
      schemaVersion: 4,
      journalMode: "wal",
      foreignKeysEnabled: true,
      accountCount: 2,
      instrumentCount: 1,
      fillCount: 2,
      tradeCount: 1,
      openPositionCount: 0,
    };

    const userTags: TagRecord[] = [
      {
        tagId: 1,
        name: "PersonalTag",
        tradeCount: 1,
        createdAtUtc: "2026-01-04T14:40:00Z",
        updatedAtUtc: "2026-01-04T14:40:00Z",
      },
    ];
    const demoTags: TagRecord[] = [
      {
        tagId: 1,
        name: "Breakout Review",
        tradeCount: 1,
        createdAtUtc: "2026-01-05T14:40:00Z",
        updatedAtUtc: "2026-01-05T14:40:00Z",
      },
    ];

    const previewResult: ImportPreviewResult = {
      importerId: "csv",
      mappingId: "generic-executions-iso",
      mappingName: "Generic Executions (ISO / Comma)",
      rowMode: "execution",
      sourceLabel: "personal-export.csv",
      sourceSha256:
        "1111111111111111111111111111111111111111111111111111111111111111",
      decisionFingerprint:
        "2222222222222222222222222222222222222222222222222222222222222222",
      databaseStateFingerprint:
        "3333333333333333333333333333333333333333333333333333333333333333",
      fileSizeBytes: 120,
      maxFileBytes: 10485760,
      headers: [
        "fill_id",
        "timestamp",
        "account_id",
        "contract",
        "side",
        "quantity",
        "price",
      ],
      warnings: [],
      readyToImport: true,
      summary: {
        totalDataRows: 1,
        newRows: 1,
        duplicateRows: 0,
        partialDuplicateRows: 0,
        invalidRows: 0,
        needsUserInputRows: 0,
        totalGeneratedExecutions: 1,
        newExecutions: 1,
        duplicateInDatabaseExecutions: 0,
        duplicateInFileExecutions: 0,
        pendingQuestionCount: 0,
        missingAccounts: [],
        missingInstruments: [],
      },
      accountSummaries: [],
      questions: [],
      rows: [],
      candidateFills: [],
      simulation: { state: "skipped", reason: "ok", missingInstruments: [] },
    };

    invokeMock.mockImplementation((cmd: string) => {
      if (cmd === "v1_get_demo_status") {
        return wrap({
          activeMode,
          demoExists: activeMode === "demo",
          demoSeed: 20260105,
          demoAccountCount: activeMode === "demo" ? 2 : 0,
          demoInstrumentCount: activeMode === "demo" ? 1 : 0,
          demoFillCount: activeMode === "demo" ? 2 : 0,
          demoTradeCount: activeMode === "demo" ? 1 : 0,
          demoTagCount: activeMode === "demo" ? 1 : 0,
          demoNoteCount: activeMode === "demo" ? 1 : 0,
          demoBackupCount: 0,
          userJournalProtected: true,
        });
      }
      if (cmd === "v1_enter_demo_mode") {
        activeMode = "demo";
        return wrap({
          status: {
            activeMode: "demo",
            demoExists: true,
            demoSeed: 20260105,
            demoAccountCount: 2,
            demoInstrumentCount: 1,
            demoFillCount: 2,
            demoTradeCount: 1,
            demoTagCount: 1,
            demoNoteCount: 1,
            demoBackupCount: 0,
            userJournalProtected: true,
          },
          journalInfo: demoInfo,
          seededFresh: true,
        });
      }
      if (cmd === "v1_get_journal_info") {
        return wrap(activeMode === "demo" ? demoInfo : userInfo);
      }
      if (cmd === "v1_list_accounts") {
        return wrap(activeMode === "demo" ? DEMO_ACCOUNTS : [USER_ACCOUNT]);
      }
      if (cmd === "v1_list_instruments") {
        return wrap([DEMO_INSTRUMENT]);
      }
      if (cmd === "v1_list_import_mappings") {
        return wrap([BUILTIN_ISO_MAPPING]);
      }
      if (cmd === "v1_list_import_batches") {
        return wrap([]);
      }
      if (cmd === "v1_list_tags") {
        return wrap(activeMode === "demo" ? demoTags : userTags);
      }
      if (cmd === "v1_list_backups") {
        return wrap([]);
      }
      if (cmd === "v1_preview_csv_import") {
        return wrap(previewResult);
      }
      if (cmd === "v1_query_trades") {
        const entry =
          activeMode === "demo" ? DEMO_TRADE_ENTRY : USER_TRADE_ENTRY;
        return wrap({
          items: [entry],
          page: 1,
          pageSize: 25,
          totalItems: 1,
          totalPages: 1,
          hasPreviousPage: false,
          hasNextPage: false,
          accountIds: [entry.accountId],
          instruments: ["SYN-IDX"],
        });
      }
      if (cmd === "v1_query_report") {
        return wrap(
          activeMode === "demo"
            ? makeSingleTradeReport("DEMO-A", "Breakout Review", "46.28")
            : makeSingleTradeReport("USER-SIM", "PersonalTag", "48.14"),
        );
      }
      throw new Error(`Unexpected command: ${cmd}`);
    });

    render(<App />);

    const tagsSection = screen.getByRole("region", { name: "Tag management" });
    await waitFor(() => {
      expect(within(tagsSection).getByText("PersonalTag")).toBeInTheDocument();
    });

    // 1. Load a personal CSV file and run a preview in User Mode.
    const csvFileInput = screen.getByLabelText("Load Synthetic CSV File");
    const personalCsvFile = new File(
      [
        "fill_id,timestamp,account_id,contract,side,quantity,price\nP-1,2026-01-04T10:00:00Z,USER-SIM,SYN-IDX,buy,1,4100",
      ],
      "personal-export.csv",
      { type: "text/csv" },
    );
    fireEvent.change(csvFileInput, { target: { files: [personalCsvFile] } });
    await waitFor(() => {
      expect(screen.getByText("personal-export.csv")).toBeInTheDocument();
    });
    fireEvent.click(screen.getByRole("button", { name: "Preview CSV Import" }));
    await waitFor(() => {
      expect(
        screen.getByRole("button", { name: "Confirm & Commit Import" }),
      ).toBeInTheDocument();
    });

    // 2. Start editing a personal tag rename and account form draft without submitting.
    fireEvent.click(
      within(tagsSection).getByRole("button", {
        name: "Rename tag PersonalTag",
      }),
    );
    const editTagInput = within(tagsSection).getByLabelText("Edit tag name");
    fireEvent.change(editTagInput, {
      target: { value: "UnsavedPersonalRename" },
    });
    fireEvent.change(screen.getByLabelText("Account ID"), {
      target: { value: "UNSAVED-ACCT" },
    });

    // 3. Switch to Demo Mode.
    const demoSection = screen.getByRole("region", { name: "Demo mode" });
    fireEvent.click(
      within(demoSection).getByRole("button", { name: "Enter Demo Mode" }),
    );

    await waitFor(() => {
      expect(
        within(demoSection).getByText("DEMO MODE · SYNTHETIC DATA ONLY"),
      ).toBeInTheDocument();
      expect(
        within(
          screen.getByRole("region", { name: "Tag management" }),
        ).getByText("Breakout Review"),
      ).toBeInTheDocument();
    });

    // 4. Verify personal CSV content, file label, preview, and pending child drafts are completely cleared.
    expect(
      (screen.getByLabelText("CSV Content") as HTMLTextAreaElement).value,
    ).toBe("");
    expect(screen.queryByText("personal-export.csv")).not.toBeInTheDocument();
    expect(
      screen.queryByRole("button", { name: "Confirm & Commit Import" }),
    ).not.toBeInTheDocument();
    expect(screen.queryByLabelText("Edit tag name")).not.toBeInTheDocument();
    expect(
      screen.queryByDisplayValue("UnsavedPersonalRename"),
    ).not.toBeInTheDocument();
    expect(
      (screen.getByLabelText("Account ID") as HTMLInputElement).value,
    ).toBe("");
  });

  it("reconciles UI workspace mode with backend when demo removal or reset fails", async () => {
    (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__ = {};

    let backendMode: "user" | "demo" = "demo";
    let failMode: "stayDemo" | "switchedToUser" = "stayDemo";

    const userInfo: JournalInfo = {
      schemaVersion: 4,
      journalMode: "wal",
      foreignKeysEnabled: true,
      accountCount: 1,
      instrumentCount: 1,
      fillCount: 2,
      tradeCount: 1,
      openPositionCount: 0,
    };
    const demoInfo: JournalInfo = {
      schemaVersion: 4,
      journalMode: "wal",
      foreignKeysEnabled: true,
      accountCount: 2,
      instrumentCount: 1,
      fillCount: 2,
      tradeCount: 1,
      openPositionCount: 0,
    };

    invokeMock.mockImplementation((cmd: string) => {
      if (cmd === "v1_get_demo_status") {
        return wrap({
          activeMode: backendMode,
          demoExists: true,
          demoSeed: 20260105,
          demoAccountCount: 2,
          demoInstrumentCount: 1,
          demoFillCount: 2,
          demoTradeCount: 1,
          demoTagCount: 1,
          demoNoteCount: 1,
          demoBackupCount: 0,
          userJournalProtected: true,
        });
      }
      if (cmd === "v1_remove_demo_data") {
        if (failMode === "switchedToUser") {
          backendMode = "user";
        }
        return Promise.reject({
          apiVersion: IPC_API_VERSION,
          code: "VALIDATION_ERROR",
          message: "refusing to delete unverified staging contents",
        });
      }
      if (cmd === "v1_reset_demo_mode") {
        return Promise.reject({
          apiVersion: IPC_API_VERSION,
          code: "VALIDATION_ERROR",
          message: "refusing to reset aliased demo workspace",
        });
      }
      if (cmd === "v1_get_journal_info") {
        return wrap(backendMode === "demo" ? demoInfo : userInfo);
      }
      if (cmd === "v1_list_accounts") {
        return wrap(backendMode === "demo" ? DEMO_ACCOUNTS : [USER_ACCOUNT]);
      }
      if (cmd === "v1_list_instruments") {
        return wrap([DEMO_INSTRUMENT]);
      }
      if (cmd === "v1_list_import_mappings") {
        return wrap([BUILTIN_ISO_MAPPING]);
      }
      if (cmd === "v1_list_import_batches") {
        return wrap([]);
      }
      if (cmd === "v1_list_tags") {
        return wrap([]);
      }
      if (cmd === "v1_list_backups") {
        return wrap([]);
      }
      if (cmd === "v1_query_trades") {
        const entry =
          backendMode === "demo" ? DEMO_TRADE_ENTRY : USER_TRADE_ENTRY;
        return wrap({
          items: [entry],
          page: 1,
          pageSize: 25,
          totalItems: 1,
          totalPages: 1,
          hasPreviousPage: false,
          hasNextPage: false,
          accountIds: [entry.accountId],
          instruments: ["SYN-IDX"],
        });
      }
      if (cmd === "v1_query_report") {
        return wrap(
          backendMode === "demo"
            ? makeSingleTradeReport("DEMO-A", null, "46.28")
            : makeSingleTradeReport("USER-SIM", null, "48.14"),
        );
      }
      throw new Error(`Unexpected command: ${cmd}`);
    });

    render(<App />);
    const demoSection = screen.getByRole("region", { name: "Demo mode" });
    const tradeLog = screen.getByRole("region", { name: "Trade log" });

    await waitFor(() => {
      expect(
        within(demoSection).getByText("DEMO MODE · SYNTHETIC DATA ONLY"),
      ).toBeInTheDocument();
      expect(within(tradeLog).getByText("46.28 USD")).toBeInTheDocument();
    });

    // 1. Failed reset when backend stays in Demo Mode -> UI stays in Demo Mode and surfaces error.
    fireEvent.click(
      within(demoSection).getByRole("button", { name: "Reset Demo Data" }),
    );
    await waitFor(() => {
      expect(within(demoSection).getByRole("alert")).toHaveTextContent(
        "refusing to reset aliased demo workspace",
      );
      expect(
        within(demoSection).getByText("DEMO MODE · SYNTHETIC DATA ONLY"),
      ).toBeInTheDocument();
    });

    // 2. Failed removal where backend switched to User Mode -> UI reconciles immediately to User Mode.
    failMode = "switchedToUser";
    fireEvent.click(
      within(demoSection).getByRole("button", { name: "Remove Demo Data" }),
    );
    await waitFor(() => {
      expect(within(demoSection).getByText("YOUR JOURNAL")).toBeInTheDocument();
      expect(
        within(screen.getByRole("region", { name: "Trade log" })).getByText(
          "48.14 USD",
        ),
      ).toBeInTheDocument();
      expect(within(demoSection).getByRole("alert")).toHaveTextContent(
        "refusing to delete unverified staging contents",
      );
    });
  });

  it("keeps backup controls usable when switching workspaces during an in-flight backup inspection", async () => {
    (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__ = {};

    let activeMode: "user" | "demo" = "user";
    let demoBackups: BackupRecord[] = [];
    const userBackup: BackupRecord = {
      backupId: "filljournal-user-backup-v4-20260104T150000Z-0001.sqlite3",
      reason: { kind: "manual" },
      schemaVersion: 4,
      createdAtUtc: "2026-01-04T15:00:00Z",
      sizeBytes: 32768,
      sha256:
        "1111111111111111111111111111111111111111111111111111111111111111",
      databaseStateFingerprint:
        "2222222222222222222222222222222222222222222222222222222222222222",
      accountCount: 1,
      instrumentCount: 1,
      fillCount: 2,
      tradeCount: 1,
      openPositionCount: 0,
      tagCount: 0,
      noteCount: 0,
    };

    let resolveInspect!: (value: unknown) => void;
    const pendingInspect = new Promise((resolve) => {
      resolveInspect = resolve;
    });

    const userInfo: JournalInfo = {
      schemaVersion: 4,
      journalMode: "wal",
      foreignKeysEnabled: true,
      accountCount: 1,
      instrumentCount: 1,
      fillCount: 2,
      tradeCount: 1,
      openPositionCount: 0,
    };
    const demoInfo: JournalInfo = {
      schemaVersion: 4,
      journalMode: "wal",
      foreignKeysEnabled: true,
      accountCount: 2,
      instrumentCount: 1,
      fillCount: 2,
      tradeCount: 1,
      openPositionCount: 0,
    };

    invokeMock.mockImplementation((cmd: string) => {
      if (cmd === "v1_get_demo_status") {
        return wrap({
          activeMode,
          demoExists: activeMode === "demo",
          demoSeed: 20260105,
          demoAccountCount: activeMode === "demo" ? 2 : 0,
          demoInstrumentCount: activeMode === "demo" ? 1 : 0,
          demoFillCount: activeMode === "demo" ? 2 : 0,
          demoTradeCount: activeMode === "demo" ? 1 : 0,
          demoTagCount: activeMode === "demo" ? 1 : 0,
          demoNoteCount: activeMode === "demo" ? 1 : 0,
          demoBackupCount: demoBackups.length,
          userJournalProtected: true,
        });
      }
      if (cmd === "v1_enter_demo_mode") {
        activeMode = "demo";
        return wrap({
          status: {
            activeMode: "demo",
            demoExists: true,
            demoSeed: 20260105,
            demoAccountCount: 2,
            demoInstrumentCount: 1,
            demoFillCount: 2,
            demoTradeCount: 1,
            demoTagCount: 1,
            demoNoteCount: 1,
            demoBackupCount: demoBackups.length,
            userJournalProtected: true,
          },
          journalInfo: demoInfo,
          seededFresh: true,
        });
      }
      if (cmd === "v1_get_journal_info") {
        return wrap(activeMode === "demo" ? demoInfo : userInfo);
      }
      if (cmd === "v1_list_accounts") {
        return wrap(activeMode === "demo" ? DEMO_ACCOUNTS : [USER_ACCOUNT]);
      }
      if (cmd === "v1_list_instruments") {
        return wrap([DEMO_INSTRUMENT]);
      }
      if (cmd === "v1_list_import_mappings") {
        return wrap([BUILTIN_ISO_MAPPING]);
      }
      if (cmd === "v1_list_import_batches") {
        return wrap([]);
      }
      if (cmd === "v1_list_tags") {
        return wrap([]);
      }
      if (cmd === "v1_list_backups") {
        return wrap(activeMode === "demo" ? demoBackups : [userBackup]);
      }
      if (cmd === "v1_inspect_backup") {
        return pendingInspect;
      }
      if (cmd === "v1_create_backup") {
        const created: BackupRecord = {
          backupId: "filljournal-demo-backup-v4-20260105T160000Z-0001.sqlite3",
          reason: { kind: "manual" },
          schemaVersion: 4,
          createdAtUtc: "2026-01-05T16:00:00Z",
          sizeBytes: 40960,
          sha256:
            "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
          databaseStateFingerprint:
            "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
          accountCount: 2,
          instrumentCount: 1,
          fillCount: 2,
          tradeCount: 1,
          openPositionCount: 0,
          tagCount: 1,
          noteCount: 1,
        };
        demoBackups = [created];
        return wrap({ backup: created, bytesBase64: null });
      }
      if (cmd === "v1_query_trades") {
        const entry =
          activeMode === "demo" ? DEMO_TRADE_ENTRY : USER_TRADE_ENTRY;
        return wrap({
          items: [entry],
          page: 1,
          pageSize: 25,
          totalItems: 1,
          totalPages: 1,
          hasPreviousPage: false,
          hasNextPage: false,
          accountIds: [entry.accountId],
          instruments: ["SYN-IDX"],
        });
      }
      if (cmd === "v1_query_report") {
        return wrap(
          activeMode === "demo"
            ? makeSingleTradeReport("DEMO-A", null, "46.28")
            : makeSingleTradeReport("USER-SIM", null, "48.14"),
        );
      }
      throw new Error(`Unexpected command: ${cmd}`);
    });

    render(<App />);

    const initialBackupSection = screen.getByRole("region", {
      name: "Backup, restore, and export",
    });
    await waitFor(() => {
      expect(
        within(initialBackupSection).getByText(userBackup.backupId),
      ).toBeInTheDocument();
    });

    // Start a backup inspection that remains in flight.
    fireEvent.click(
      within(initialBackupSection).getByRole("button", { name: "Inspect" }),
    );
    await waitFor(() => {
      expect(
        within(initialBackupSection).getByRole("button", {
          name: "Working...",
        }),
      ).toBeDisabled();
      expect(
        within(initialBackupSection).getByRole("button", {
          name: "Refresh Backups",
        }),
      ).toBeDisabled();
    });

    // Switch workspaces while backup inspection is still pending.
    const demoSection = screen.getByRole("region", { name: "Demo mode" });
    fireEvent.click(
      within(demoSection).getByRole("button", { name: "Enter Demo Mode" }),
    );

    await waitFor(() => {
      expect(
        within(demoSection).getByText("DEMO MODE · SYNTHETIC DATA ONLY"),
      ).toBeInTheDocument();
      expect(
        within(screen.getByRole("region", { name: "Trade log" })).getByText(
          "46.28 USD",
        ),
      ).toBeInTheDocument();
    });

    // Backup controls must be immediately usable (not stuck disabled).
    const demoBackupSection = screen.getByRole("region", {
      name: "Backup, restore, and export",
    });
    expect(
      within(demoBackupSection).getByRole("button", { name: "Create Backup" }),
    ).toBeEnabled();
    expect(
      within(demoBackupSection).getByRole("button", {
        name: "Create & Download Copy",
      }),
    ).toBeEnabled();
    expect(
      within(demoBackupSection).getByRole("button", {
        name: "Refresh Backups",
      }),
    ).toBeEnabled();
    expect(
      within(demoBackupSection).getByLabelText("Backup SQLite file"),
    ).toBeEnabled();
    expect(
      within(demoBackupSection).getByRole("button", {
        name: "Export Safe CSV",
      }),
    ).toBeEnabled();

    // Settling the stale inspection from the previous workspace must be ignored
    // and must not show the old inspection or disable backup controls.
    resolveInspect({
      apiVersion: IPC_API_VERSION,
      schemaVersion: 4,
      data: {
        sourceLabel: userBackup.backupId,
        schemaVersion: 4,
        currentSchemaVersion: 4,
        willUpgradeSchema: false,
        sizeBytes: userBackup.sizeBytes,
        sha256: userBackup.sha256,
        databaseStateFingerprint: userBackup.databaseStateFingerprint,
        accountCount: 1,
        instrumentCount: 1,
        fillCount: 2,
        tradeCount: 1,
        openPositionCount: 0,
        tagCount: 0,
        noteCount: 0,
      },
    });
    await Promise.resolve();

    expect(
      within(demoBackupSection).queryByLabelText("Backup inspection"),
    ).not.toBeInTheDocument();

    // Creating a backup in Demo Mode works cleanly right away.
    fireEvent.click(
      within(demoBackupSection).getByRole("button", { name: "Create Backup" }),
    );
    await waitFor(() => {
      expect(
        within(demoBackupSection).getByText(
          "filljournal-demo-backup-v4-20260105T160000Z-0001.sqlite3",
        ),
      ).toBeInTheDocument();
    });
  });

  it("clears previous workspace records before loading so a failed refresh never shows stale data under the new banner", async () => {
    (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__ = {};

    let activeMode: "user" | "demo" = "user";
    const userInstrument: InstrumentRecord = {
      symbol: "SYN-USER",
      rootSymbol: "SYN-USER",
      name: "Personal Synthetic Instrument",
      assetClass: "future",
      currency: "USD",
      multiplier: "5",
      tickSize: "0.25",
      createdAtUtc: "2026-01-04T14:30:00Z",
      updatedAtUtc: "2026-01-04T14:30:00Z",
    };
    const userTag: TagRecord = {
      tagId: 1,
      name: "PersonalSecretTag",
      tradeCount: 1,
      createdAtUtc: "2026-01-04T14:40:00Z",
      updatedAtUtc: "2026-01-04T14:40:00Z",
    };
    const userBatch: ImportBatchRecord = {
      batchId: "BATCH-USER-1",
      importerId: "csv",
      mappingId: "generic-executions-iso",
      mappingName: "Generic Executions (ISO / Comma)",
      rowMode: "execution",
      sourceLabel: "personal-history.csv",
      sourceSha256:
        "1111111111111111111111111111111111111111111111111111111111111111",
      fileSizeBytes: 120,
      totalDataRows: 2,
      importedExecutions: 2,
      duplicateInDatabaseExecutions: 0,
      duplicateInFileExecutions: 0,
      status: "committed",
      importedAtUtc: "2026-01-04T14:45:00Z",
      undoneAtUtc: null,
      accounts: [{ accountId: "USER-SIM", importedExecutions: 2 }],
    };
    const userBackup: BackupRecord = {
      backupId: "filljournal-personal-v4-20260104T150000Z-0001.sqlite3",
      reason: { kind: "manual" },
      schemaVersion: 4,
      createdAtUtc: "2026-01-04T15:00:00Z",
      sizeBytes: 32768,
      sha256:
        "1111111111111111111111111111111111111111111111111111111111111111",
      databaseStateFingerprint:
        "2222222222222222222222222222222222222222222222222222222222222222",
      accountCount: 1,
      instrumentCount: 1,
      fillCount: 2,
      tradeCount: 1,
      openPositionCount: 0,
      tagCount: 1,
      noteCount: 1,
    };
    const userTradeDetail: Trade = {
      tradeId: USER_TRADE_ENTRY.tradeId,
      accountId: "USER-SIM",
      contract: "SYN-IDX",
      instrument: "SYN-IDX",
      currency: "USD",
      contractMultiplier: "5",
      side: "long",
      status: "closed",
      openedAt: "2026-01-04T14:30:00Z",
      closedAt: "2026-01-04T14:40:00Z",
      entryQuantity: "1",
      exitQuantity: "1",
      openQuantity: "0",
      maxQuantity: "1",
      averageEntryPrice: "4100",
      openAverageEntryPrice: null,
      averageExitPrice: "4110",
      entryNotional: "20500",
      exitNotional: "20550",
      realizedGrossPnl: "50",
      realizedCommission: { state: "known", value: "1.3" },
      realizedFee: { state: "known", value: "0.56" },
      realizedCost: { state: "known", value: "1.86" },
      realizedNetPnl: { state: "known", value: "48.14" },
      openCommission: { state: "known", value: "0" },
      openFee: { state: "known", value: "0" },
      openCost: { state: "known", value: "0" },
      initialRisk: "24.07",
      rMultiple: { state: "calculated", value: "2" },
      hasMissingFee: false,
      hasMissingCost: false,
      legs: [
        {
          fillId: "U-1",
          orderId: "U-ORD-1",
          sequence: 1,
          timestampUtc: "2026-01-04T14:30:00Z",
          side: "buy",
          role: "open",
          quantity: "1",
          fillQuantity: "1",
          price: "4100",
          notionalValue: "20500",
          matchedEntryPrice: null,
          positionQuantityAfter: "1",
          positionAverageEntryPriceAfter: "4100",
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
          fillId: "U-2",
          orderId: "U-ORD-2",
          sequence: 2,
          timestampUtc: "2026-01-04T14:40:00Z",
          side: "sell",
          role: "close",
          quantity: "1",
          fillQuantity: "1",
          price: "4110",
          notionalValue: "20550",
          matchedEntryPrice: "4100",
          positionQuantityAfter: "0",
          positionAverageEntryPriceAfter: null,
          commission: "0.65",
          fee: "0.28",
          allocatedCommission: { state: "known", value: "0.65" },
          allocatedFee: { state: "known", value: "0.28" },
          allocatedCost: { state: "known", value: "0.93" },
          matchedEntryCost: { state: "known", value: "0.93" },
          realizedGrossPnl: "50",
          realizedCost: { state: "known", value: "1.86" },
          realizedNetPnl: { state: "known", value: "48.14" },
        },
      ],
    };
    const userInfo: JournalInfo = {
      schemaVersion: 4,
      journalMode: "wal",
      foreignKeysEnabled: true,
      accountCount: 1,
      instrumentCount: 1,
      fillCount: 2,
      tradeCount: 1,
      openPositionCount: 0,
    };
    const demoInfo: JournalInfo = {
      schemaVersion: 4,
      journalMode: "wal",
      foreignKeysEnabled: true,
      accountCount: 3,
      instrumentCount: 3,
      fillCount: 14,
      tradeCount: 6,
      openPositionCount: 0,
    };

    invokeMock.mockImplementation((cmd: string) => {
      if (cmd === "v1_get_demo_status") {
        return wrap({
          activeMode,
          demoExists: activeMode === "demo",
          demoSeed: 20260105,
          demoAccountCount: activeMode === "demo" ? 3 : 0,
          demoInstrumentCount: activeMode === "demo" ? 3 : 0,
          demoFillCount: activeMode === "demo" ? 14 : 0,
          demoTradeCount: activeMode === "demo" ? 6 : 0,
          demoTagCount: activeMode === "demo" ? 4 : 0,
          demoNoteCount: activeMode === "demo" ? 2 : 0,
          demoBackupCount: 0,
          userJournalProtected: true,
        });
      }
      if (cmd === "v1_enter_demo_mode") {
        activeMode = "demo";
        return wrap({
          status: {
            activeMode: "demo",
            demoExists: true,
            demoSeed: 20260105,
            demoAccountCount: 3,
            demoInstrumentCount: 3,
            demoFillCount: 14,
            demoTradeCount: 6,
            demoTagCount: 4,
            demoNoteCount: 2,
            demoBackupCount: 0,
            userJournalProtected: true,
          },
          journalInfo: demoInfo,
          seededFresh: true,
        });
      }
      if (cmd === "v1_get_journal_info") {
        return wrap(activeMode === "demo" ? demoInfo : userInfo);
      }
      if (cmd === "v1_list_accounts") {
        if (activeMode === "demo") {
          return Promise.reject({
            apiVersion: IPC_API_VERSION,
            code: "SQLITE_ERROR",
            message: "simulated workspace refresh failure",
          });
        }
        return wrap([USER_ACCOUNT]);
      }
      if (cmd === "v1_list_instruments") {
        return wrap([userInstrument]);
      }
      if (cmd === "v1_list_import_mappings") {
        return wrap([BUILTIN_ISO_MAPPING]);
      }
      if (cmd === "v1_list_import_batches") {
        return wrap([userBatch]);
      }
      if (cmd === "v1_list_tags") {
        return wrap([userTag]);
      }
      if (cmd === "v1_list_backups") {
        if (activeMode === "demo") {
          return Promise.reject({
            apiVersion: IPC_API_VERSION,
            code: "IO_ERROR",
            message: "simulated backup refresh failure",
          });
        }
        return wrap([userBackup]);
      }
      if (cmd === "v1_query_trades") {
        return wrap({
          items: [
            {
              ...USER_TRADE_ENTRY,
              tags: [{ tagId: 1, name: "PersonalSecretTag" }],
              hasNote: true,
            },
          ],
          page: 1,
          pageSize: 25,
          totalItems: 1,
          totalPages: 1,
          hasPreviousPage: false,
          hasNextPage: false,
          accountIds: ["USER-SIM"],
          instruments: ["SYN-IDX"],
        });
      }
      if (cmd === "v1_get_trade_by_identity") {
        return wrap(userTradeDetail);
      }
      if (cmd === "v1_get_trade_annotations") {
        return wrap({
          tradeIdentity: USER_TRADE_ENTRY.tradeIdentity,
          tags: [{ tagId: 1, name: "PersonalSecretTag" }],
          note: {
            accountId: "USER-SIM",
            contract: "SYN-IDX",
            openingFillId: "U-1",
            body: "Personal private review note",
            createdAtUtc: "2026-01-04T14:50:00Z",
            updatedAtUtc: "2026-01-04T14:50:00Z",
          },
        });
      }
      if (cmd === "v1_query_report") {
        return wrap(
          makeSingleTradeReport("USER-SIM", "PersonalSecretTag", "48.14"),
        );
      }
      throw new Error(`Unexpected command: ${cmd}`);
    });

    render(<App />);

    // Wait for all personal journal sections to be populated and open trade detail.
    const initialTradeLog = screen.getByRole("region", { name: "Trade log" });
    await waitFor(() => {
      expect(within(initialTradeLog).getByText("48.14 USD")).toBeInTheDocument();
      expect(
        within(
          screen.getByRole("region", { name: "Tag management" }),
        ).getByText("PersonalSecretTag"),
      ).toBeInTheDocument();
      expect(
        within(
          screen.getByRole("region", { name: "Import batches" }),
        ).getByText("personal-history.csv"),
      ).toBeInTheDocument();
      expect(
        within(
          screen.getByRole("region", { name: "Backup, restore, and export" }),
        ).getByText(userBackup.backupId),
      ).toBeInTheDocument();
    });

    fireEvent.click(
      within(initialTradeLog).getByRole("button", {
        name: "Inspect trade USER-SIM:SYN-IDX:1",
      }),
    );
    await waitFor(() => {
      expect(screen.getByTestId("trade-note-display")).toHaveTextContent(
        "Personal private review note",
      );
    });

    // Switch to Demo Mode while the new workspace's list refresh fails.
    const demoSection = screen.getByRole("region", { name: "Demo mode" });
    fireEvent.click(
      within(demoSection).getByRole("button", { name: "Enter Demo Mode" }),
    );

    await waitFor(() => {
      expect(
        within(demoSection).getByText("DEMO MODE · SYNTHETIC DATA ONLY"),
      ).toBeInTheDocument();
      expect(within(demoSection).getByRole("alert")).toHaveTextContent(
        "simulated workspace refresh failure",
      );
    });

    // ZERO personal journal records may remain visible under the Demo Mode banner.
    expect(screen.queryByText("48.14 USD")).not.toBeInTheDocument();
    expect(screen.queryByText("USER-SIM")).not.toBeInTheDocument();
    expect(
      screen.queryByText("User Personal Journal"),
    ).not.toBeInTheDocument();
    expect(
      screen.queryByText("Personal Synthetic Instrument"),
    ).not.toBeInTheDocument();
    expect(screen.queryByText("PersonalSecretTag")).not.toBeInTheDocument();
    expect(
      screen.queryByText("Personal private review note"),
    ).not.toBeInTheDocument();
    expect(screen.queryByText("personal-history.csv")).not.toBeInTheDocument();
    expect(screen.queryByText(userBackup.backupId)).not.toBeInTheDocument();
  });

  it("prevents Create Tag from writing to the personal journal while exiting Demo Mode is in progress", async () => {
    (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__ = {};

    let activeMode: "user" | "demo" = "demo";
    let activeEpoch = 2;
    const personalTags: TagRecord[] = [];
    const demoTags: TagRecord[] = [
      {
        tagId: 1,
        name: "Breakout Review",
        tradeCount: 1,
        createdAtUtc: "2026-01-05T14:40:00Z",
        updatedAtUtc: "2026-01-05T14:40:00Z",
      },
    ];

    let resolveExit!: (value: unknown) => void;
    const pendingExit = new Promise((resolve) => {
      resolveExit = resolve;
    });

    const userInfo: JournalInfo = {
      schemaVersion: 4,
      journalMode: "wal",
      foreignKeysEnabled: true,
      accountCount: 1,
      instrumentCount: 1,
      fillCount: 2,
      tradeCount: 1,
      openPositionCount: 0,
    };
    const demoInfo: JournalInfo = {
      schemaVersion: 4,
      journalMode: "wal",
      foreignKeysEnabled: true,
      accountCount: 2,
      instrumentCount: 1,
      fillCount: 2,
      tradeCount: 1,
      openPositionCount: 0,
    };

    function wrapWithEpoch<T>(data: T, mode = activeMode, epoch = activeEpoch) {
      return Promise.resolve({
        apiVersion: IPC_API_VERSION,
        schemaVersion: 4,
        workspaceId: mode,
        workspaceEpoch: epoch,
        data,
      });
    }

    invokeMock.mockImplementation((cmd: string, args?: Record<string, unknown>) => {
      if (cmd === "v1_get_demo_status") {
        return wrapWithEpoch({
          activeMode,
          demoExists: true,
          demoSeed: 20260105,
          demoAccountCount: 2,
          demoInstrumentCount: 1,
          demoFillCount: 2,
          demoTradeCount: 1,
          demoTagCount: demoTags.length,
          demoNoteCount: 1,
          demoBackupCount: 0,
          userJournalProtected: true,
        });
      }
      if (cmd === "v1_exit_demo_mode") {
        // Simulate backend already completing the switch to the personal journal
        // while the IPC response to the renderer is still delayed in transit.
        activeMode = "user";
        activeEpoch = 3;
        return pendingExit;
      }
      if (cmd === "v1_create_tag") {
        const expectedEpoch = args?.expectedWorkspaceEpoch;
        if (expectedEpoch !== activeEpoch) {
          return Promise.reject({
            apiVersion: IPC_API_VERSION,
            code: "WORKSPACE_EPOCH_MISMATCH",
            message: `active journal workspace changed (expected epoch ${String(expectedEpoch)}, active epoch ${activeEpoch})`,
          });
        }
        const input = args?.input as { name: string };
        const created: TagRecord = {
          tagId: 100 + personalTags.length + demoTags.length,
          name: input.name,
          tradeCount: 0,
          createdAtUtc: "2026-01-05T15:00:00Z",
          updatedAtUtc: "2026-01-05T15:00:00Z",
        };
        if (activeMode === "user") {
          personalTags.push(created);
        } else {
          demoTags.push(created);
        }
        return wrapWithEpoch(created);
      }
      if (cmd === "v1_get_journal_info") {
        return wrapWithEpoch(activeMode === "demo" ? demoInfo : userInfo);
      }
      if (cmd === "v1_list_accounts") {
        return wrapWithEpoch(
          activeMode === "demo" ? DEMO_ACCOUNTS : [USER_ACCOUNT],
        );
      }
      if (cmd === "v1_list_instruments") {
        return wrapWithEpoch([DEMO_INSTRUMENT]);
      }
      if (cmd === "v1_list_import_mappings") {
        return wrapWithEpoch([BUILTIN_ISO_MAPPING]);
      }
      if (cmd === "v1_list_import_batches") {
        return wrapWithEpoch([]);
      }
      if (cmd === "v1_list_tags") {
        return wrapWithEpoch(
          activeMode === "demo" ? [...demoTags] : [...personalTags],
        );
      }
      if (cmd === "v1_list_backups") {
        return wrapWithEpoch([]);
      }
      if (cmd === "v1_query_trades") {
        const entry =
          activeMode === "demo" ? DEMO_TRADE_ENTRY : USER_TRADE_ENTRY;
        return wrapWithEpoch({
          items: [entry],
          page: 1,
          pageSize: 25,
          totalItems: 1,
          totalPages: 1,
          hasPreviousPage: false,
          hasNextPage: false,
          accountIds: [entry.accountId],
          instruments: ["SYN-IDX"],
        });
      }
      if (cmd === "v1_query_report") {
        return wrapWithEpoch(
          activeMode === "demo"
            ? makeSingleTradeReport("DEMO-A", "Breakout Review", "46.28")
            : makeSingleTradeReport("USER-SIM", null, "48.14"),
        );
      }
      throw new Error(`Unexpected command: ${cmd}`);
    });

    render(<App />);

    const demoSection = screen.getByRole("region", { name: "Demo mode" });
    const tagsSection = screen.getByRole("region", { name: "Tag management" });
    await waitFor(() => {
      expect(
        within(demoSection).getByText("DEMO MODE · SYNTHETIC DATA ONLY"),
      ).toBeInTheDocument();
      expect(
        within(tagsSection).getByText("Breakout Review"),
      ).toBeInTheDocument();
    });

    // Type a tag draft while in Demo Mode so Create Tag is enabled before switching.
    fireEvent.change(within(tagsSection).getByLabelText("New tag name"), {
      target: { value: "ShouldNotLeakToPersonal" },
    });
    expect(
      within(tagsSection).getByRole("button", { name: "Create Tag" }),
    ).toBeEnabled();

    // Start exiting Demo Mode: backend has already switched to "user" (epoch 3),
    // while renderer is still waiting for v1_exit_demo_mode to resolve.
    fireEvent.click(
      within(demoSection).getByRole("button", { name: "Exit Demo Mode" }),
    );

    // Every writing control must be disabled for the entire duration of the switch.
    await waitFor(() => {
      expect(
        within(tagsSection).getByRole("button", { name: "Create Tag" }),
      ).toBeDisabled();
      expect(
        within(tagsSection).getByLabelText("New tag name"),
      ).toBeDisabled();
      expect(
        screen.getByRole("button", { name: "Add Account" }),
      ).toBeDisabled();
      expect(
        screen.getByRole("button", { name: "Add Instrument" }),
      ).toBeDisabled();
      expect(
        screen.getByRole("button", { name: "Recalculate Trades" }),
      ).toBeDisabled();
      expect(
        screen.getByRole("button", { name: "Create Backup" }),
      ).toBeDisabled();
    });

    // Even a programmatic form submit during the in-flight exit must NOT write.
    fireEvent.submit(within(tagsSection).getByRole("form", { name: "Create tag" }));
    await Promise.resolve();
    expect(invokeMock).not.toHaveBeenCalledWith(
      "v1_create_tag",
      expect.anything(),
    );
    expect(personalTags).toHaveLength(0);

    // Complete the delayed exit response (epoch 3, user journal).
    resolveExit({
      apiVersion: IPC_API_VERSION,
      schemaVersion: 4,
      workspaceId: "user",
      workspaceEpoch: 3,
      data: {
        status: {
          activeMode: "user",
          demoExists: true,
          demoSeed: 20260105,
          demoAccountCount: 2,
          demoInstrumentCount: 1,
          demoFillCount: 2,
          demoTradeCount: 1,
          demoTagCount: 1,
          demoNoteCount: 1,
          demoBackupCount: 0,
          userJournalProtected: true,
        },
        journalInfo: userInfo,
        seededFresh: false,
      },
    });

    await waitFor(() => {
      expect(within(demoSection).getByText("YOUR JOURNAL")).toBeInTheDocument();
      expect(
        within(screen.getByRole("region", { name: "Trade log" })).getByText(
          "48.14 USD",
        ),
      ).toBeInTheDocument();
    });
    expect(personalTags).toHaveLength(0);

    // Creating a tag in the personal journal now uses the new active epoch (3).
    const personalTagsSection = screen.getByRole("region", {
      name: "Tag management",
    });
    fireEvent.change(
      within(personalTagsSection).getByLabelText("New tag name"),
      { target: { value: "PersonalAfterExit" } },
    );
    fireEvent.click(
      within(personalTagsSection).getByRole("button", { name: "Create Tag" }),
    );
    await waitFor(() => {
      expect(
        within(personalTagsSection).getByText("PersonalAfterExit"),
      ).toBeInTheDocument();
    });
    expect(invokeMock).toHaveBeenCalledWith("v1_create_tag", {
      input: { name: "PersonalAfterExit" },
      expectedWorkspaceEpoch: 3,
    });
  });

  it("discards a delayed personal account response (Show archived) so personal accounts never appear in Demo Mode", async () => {
    (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__ = {};

    let activeMode: "user" | "demo" = "user";
    let activeEpoch = 1;

    const archivedPersonalAccount: AccountRecord = {
      accountId: "USER-ARCHIVED",
      displayName: "Archived Personal Account",
      accountKind: "live",
      baseCurrency: "USD",
      broker: "Synthetic Broker",
      isArchived: true,
      notes: null,
      createdAtUtc: "2026-01-03T10:00:00Z",
      updatedAtUtc: "2026-01-03T10:00:00Z",
    };

    let resolveDelayedPersonalAccounts!: (value: unknown) => void;
    const delayedPersonalAccountsPromise = new Promise((resolve) => {
      resolveDelayedPersonalAccounts = resolve;
    });

    const userInfo: JournalInfo = {
      schemaVersion: 4,
      journalMode: "wal",
      foreignKeysEnabled: true,
      accountCount: 2,
      instrumentCount: 1,
      fillCount: 2,
      tradeCount: 1,
      openPositionCount: 0,
    };
    const demoInfo: JournalInfo = {
      schemaVersion: 4,
      journalMode: "wal",
      foreignKeysEnabled: true,
      accountCount: 2,
      instrumentCount: 1,
      fillCount: 2,
      tradeCount: 1,
      openPositionCount: 0,
    };

    function wrapWithEpoch<T>(data: T, mode = activeMode, epoch = activeEpoch) {
      return Promise.resolve({
        apiVersion: IPC_API_VERSION,
        schemaVersion: 4,
        workspaceId: mode,
        workspaceEpoch: epoch,
        data,
      });
    }

    invokeMock.mockImplementation((cmd: string, args?: Record<string, unknown>) => {
      if (cmd === "v1_get_demo_status") {
        return wrapWithEpoch({
          activeMode,
          demoExists: activeMode === "demo",
          demoSeed: 20260105,
          demoAccountCount: activeMode === "demo" ? 2 : 0,
          demoInstrumentCount: activeMode === "demo" ? 1 : 0,
          demoFillCount: activeMode === "demo" ? 2 : 0,
          demoTradeCount: activeMode === "demo" ? 1 : 0,
          demoTagCount: 0,
          demoNoteCount: 0,
          demoBackupCount: 0,
          userJournalProtected: true,
        });
      }
      if (cmd === "v1_enter_demo_mode") {
        activeMode = "demo";
        activeEpoch = 2;
        return wrapWithEpoch({
          status: {
            activeMode: "demo",
            demoExists: true,
            demoSeed: 20260105,
            demoAccountCount: 2,
            demoInstrumentCount: 1,
            demoFillCount: 2,
            demoTradeCount: 1,
            demoTagCount: 0,
            demoNoteCount: 0,
            demoBackupCount: 0,
            userJournalProtected: true,
          },
          journalInfo: demoInfo,
          seededFresh: true,
        });
      }
      if (cmd === "v1_get_journal_info") {
        return wrapWithEpoch(activeMode === "demo" ? demoInfo : userInfo);
      }
      if (cmd === "v1_list_accounts") {
        if (activeMode === "user" && args?.includeArchived === true) {
          return delayedPersonalAccountsPromise;
        }
        return wrapWithEpoch(
          activeMode === "demo" ? DEMO_ACCOUNTS : [USER_ACCOUNT],
        );
      }
      if (cmd === "v1_list_instruments") {
        return wrapWithEpoch([DEMO_INSTRUMENT]);
      }
      if (cmd === "v1_list_import_mappings") {
        return wrapWithEpoch([BUILTIN_ISO_MAPPING]);
      }
      if (cmd === "v1_list_import_batches") {
        return wrapWithEpoch([]);
      }
      if (cmd === "v1_list_tags") {
        return wrapWithEpoch([]);
      }
      if (cmd === "v1_list_backups") {
        return wrapWithEpoch([]);
      }
      if (cmd === "v1_query_trades") {
        const entry =
          activeMode === "demo" ? DEMO_TRADE_ENTRY : USER_TRADE_ENTRY;
        return wrapWithEpoch({
          items: [entry],
          page: 1,
          pageSize: 25,
          totalItems: 1,
          totalPages: 1,
          hasPreviousPage: false,
          hasNextPage: false,
          accountIds: [entry.accountId],
          instruments: ["SYN-IDX"],
        });
      }
      if (cmd === "v1_query_report") {
        return wrapWithEpoch(
          activeMode === "demo"
            ? makeSingleTradeReport("DEMO-A", null, "46.28")
            : makeSingleTradeReport("USER-SIM", null, "48.14"),
        );
      }
      throw new Error(`Unexpected command: ${cmd}`);
    });

    render(<App />);

    const initialAccountsSection = screen.getByRole("region", {
      name: "Account management",
    });
    await waitFor(() => {
      expect(
        within(initialAccountsSection).getByText("USER-SIM"),
      ).toBeInTheDocument();
    });

    // Toggle "Show archived" in User Mode -> v1_list_accounts stays pending.
    fireEvent.click(
      within(initialAccountsSection).getByLabelText("Show archived"),
    );

    // Switch to Demo Mode before the delayed personal accounts response resolves.
    const demoSection = screen.getByRole("region", { name: "Demo mode" });
    fireEvent.click(
      within(demoSection).getByRole("button", { name: "Enter Demo Mode" }),
    );

    await waitFor(() => {
      expect(
        within(demoSection).getByText("DEMO MODE · SYNTHETIC DATA ONLY"),
      ).toBeInTheDocument();
      const demoAccountsSection = screen.getByRole("region", {
        name: "Account management",
      });
      expect(within(demoAccountsSection).getByText("DEMO-A")).toBeInTheDocument();
    });

    // Now resolve the delayed personal Show archived response from epoch 1.
    resolveDelayedPersonalAccounts({
      apiVersion: IPC_API_VERSION,
      schemaVersion: 4,
      workspaceId: "user",
      workspaceEpoch: 1,
      data: [USER_ACCOUNT, archivedPersonalAccount],
    });
    await Promise.resolve();
    await Promise.resolve();

    // Personal accounts must be discarded; Demo Mode accounts stay intact.
    const demoAccountsSection = screen.getByRole("region", {
      name: "Account management",
    });
    expect(
      within(demoAccountsSection).queryByText("USER-SIM"),
    ).not.toBeInTheDocument();
    expect(
      within(demoAccountsSection).queryByText("USER-ARCHIVED"),
    ).not.toBeInTheDocument();
    expect(
      within(demoAccountsSection).queryByText("Archived Personal Account"),
    ).not.toBeInTheDocument();
    expect(within(demoAccountsSection).getByText("DEMO-A")).toBeInTheDocument();
    expect(
      within(demoAccountsSection).getByText("PAPER-A"),
    ).toBeInTheDocument();
  });

  it("discards a delayed personal import-batch response so personal import history never appears in Demo Mode", async () => {
    (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__ = {};

    let activeMode: "user" | "demo" = "user";
    let activeEpoch = 1;

    const personalBatch: ImportBatchRecord = {
      batchId: "BATCH-PERSONAL-DELAYED",
      importerId: "csv",
      mappingId: "generic-executions-iso",
      mappingName: "Generic Executions (ISO / Comma)",
      rowMode: "execution",
      sourceLabel: "personal-delayed-history.csv",
      sourceSha256:
        "1111111111111111111111111111111111111111111111111111111111111111",
      fileSizeBytes: 120,
      totalDataRows: 2,
      importedExecutions: 2,
      duplicateInDatabaseExecutions: 0,
      duplicateInFileExecutions: 0,
      status: "undone",
      importedAtUtc: "2026-01-04T14:45:00Z",
      undoneAtUtc: "2026-01-04T15:00:00Z",
      accounts: [{ accountId: "USER-SIM", importedExecutions: 2 }],
    };

    const demoBatch: ImportBatchRecord = {
      batchId: "BATCH-DEMO-SEED",
      importerId: "csv",
      mappingId: "generic-executions-iso",
      mappingName: "Generic Executions (ISO / Comma)",
      rowMode: "execution",
      sourceLabel: "synthetic-demo-seed-20260105.csv",
      sourceSha256:
        "2222222222222222222222222222222222222222222222222222222222222222",
      fileSizeBytes: 420,
      totalDataRows: 12,
      importedExecutions: 12,
      duplicateInDatabaseExecutions: 0,
      duplicateInFileExecutions: 0,
      status: "committed",
      importedAtUtc: "2026-01-05T14:45:00Z",
      undoneAtUtc: null,
      accounts: [{ accountId: "DEMO-A", importedExecutions: 12 }],
    };

    let resolveDelayedPersonalBatches!: (value: unknown) => void;
    const delayedPersonalBatchesPromise = new Promise((resolve) => {
      resolveDelayedPersonalBatches = resolve;
    });

    const userInfo: JournalInfo = {
      schemaVersion: 4,
      journalMode: "wal",
      foreignKeysEnabled: true,
      accountCount: 1,
      instrumentCount: 1,
      fillCount: 2,
      tradeCount: 1,
      openPositionCount: 0,
    };
    const demoInfo: JournalInfo = {
      schemaVersion: 4,
      journalMode: "wal",
      foreignKeysEnabled: true,
      accountCount: 2,
      instrumentCount: 1,
      fillCount: 2,
      tradeCount: 1,
      openPositionCount: 0,
    };

    function wrapWithEpoch<T>(data: T, mode = activeMode, epoch = activeEpoch) {
      return Promise.resolve({
        apiVersion: IPC_API_VERSION,
        schemaVersion: 4,
        workspaceId: mode,
        workspaceEpoch: epoch,
        data,
      });
    }

    invokeMock.mockImplementation((cmd: string, args?: Record<string, unknown>) => {
      if (cmd === "v1_get_demo_status") {
        return wrapWithEpoch({
          activeMode,
          demoExists: activeMode === "demo",
          demoSeed: 20260105,
          demoAccountCount: activeMode === "demo" ? 2 : 0,
          demoInstrumentCount: activeMode === "demo" ? 1 : 0,
          demoFillCount: activeMode === "demo" ? 2 : 0,
          demoTradeCount: activeMode === "demo" ? 1 : 0,
          demoTagCount: 0,
          demoNoteCount: 0,
          demoBackupCount: 0,
          userJournalProtected: true,
        });
      }
      if (cmd === "v1_enter_demo_mode") {
        activeMode = "demo";
        activeEpoch = 2;
        return wrapWithEpoch({
          status: {
            activeMode: "demo",
            demoExists: true,
            demoSeed: 20260105,
            demoAccountCount: 2,
            demoInstrumentCount: 1,
            demoFillCount: 2,
            demoTradeCount: 1,
            demoTagCount: 0,
            demoNoteCount: 0,
            demoBackupCount: 0,
            userJournalProtected: true,
          },
          journalInfo: demoInfo,
          seededFresh: true,
        });
      }
      if (cmd === "v1_get_journal_info") {
        return wrapWithEpoch(activeMode === "demo" ? demoInfo : userInfo);
      }
      if (cmd === "v1_list_accounts") {
        return wrapWithEpoch(
          activeMode === "demo" ? DEMO_ACCOUNTS : [USER_ACCOUNT],
        );
      }
      if (cmd === "v1_list_instruments") {
        return wrapWithEpoch([DEMO_INSTRUMENT]);
      }
      if (cmd === "v1_list_import_mappings") {
        return wrapWithEpoch([BUILTIN_ISO_MAPPING]);
      }
      if (cmd === "v1_list_import_batches") {
        if (activeMode === "user" && args?.includeUndone === true) {
          return delayedPersonalBatchesPromise;
        }
        return wrapWithEpoch(activeMode === "demo" ? [demoBatch] : []);
      }
      if (cmd === "v1_list_tags") {
        return wrapWithEpoch([]);
      }
      if (cmd === "v1_list_backups") {
        return wrapWithEpoch([]);
      }
      if (cmd === "v1_query_trades") {
        const entry =
          activeMode === "demo" ? DEMO_TRADE_ENTRY : USER_TRADE_ENTRY;
        return wrapWithEpoch({
          items: [entry],
          page: 1,
          pageSize: 25,
          totalItems: 1,
          totalPages: 1,
          hasPreviousPage: false,
          hasNextPage: false,
          accountIds: [entry.accountId],
          instruments: ["SYN-IDX"],
        });
      }
      if (cmd === "v1_query_report") {
        return wrapWithEpoch(
          activeMode === "demo"
            ? makeSingleTradeReport("DEMO-A", null, "46.28")
            : makeSingleTradeReport("USER-SIM", null, "48.14"),
        );
      }
      throw new Error(`Unexpected command: ${cmd}`);
    });

    render(<App />);

    const initialBatchesSection = screen.getByRole("region", {
      name: "Import batches",
    });
    await waitFor(() => {
      expect(
        within(screen.getByRole("region", { name: "Trade log" })).getByText(
          "48.14 USD",
        ),
      ).toBeInTheDocument();
    });

    // Toggle "Show undone" in User Mode -> v1_list_import_batches stays pending.
    fireEvent.click(
      within(initialBatchesSection).getByLabelText("Show undone"),
    );

    // Switch to Demo Mode before the delayed personal import-batch response resolves.
    const demoSection = screen.getByRole("region", { name: "Demo mode" });
    fireEvent.click(
      within(demoSection).getByRole("button", { name: "Enter Demo Mode" }),
    );

    await waitFor(() => {
      expect(
        within(demoSection).getByText("DEMO MODE · SYNTHETIC DATA ONLY"),
      ).toBeInTheDocument();
      const demoBatchesSection = screen.getByRole("region", {
        name: "Import batches",
      });
      expect(
        within(demoBatchesSection).getByText(
          "synthetic-demo-seed-20260105.csv",
        ),
      ).toBeInTheDocument();
    });

    // Now resolve the delayed personal import-batch response from epoch 1.
    resolveDelayedPersonalBatches({
      apiVersion: IPC_API_VERSION,
      schemaVersion: 4,
      workspaceId: "user",
      workspaceEpoch: 1,
      data: [personalBatch],
    });
    await Promise.resolve();
    await Promise.resolve();

    // Delayed personal import batch must be discarded; Demo Mode batch stays intact.
    const demoBatchesSection = screen.getByRole("region", {
      name: "Import batches",
    });
    expect(
      within(demoBatchesSection).queryByText("personal-delayed-history.csv"),
    ).not.toBeInTheDocument();
    expect(
      within(demoBatchesSection).getByText("synthetic-demo-seed-20260105.csv"),
    ).toBeInTheDocument();
  });

  it("disables view controls during a workspace switch and completes full initialization even if Show archived is clicked mid-switch", async () => {
    (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__ = {};

    let activeMode: "user" | "demo" = "user";
    let activeEpoch = 1;

    const demoBatch: ImportBatchRecord = {
      batchId: "BATCH-DEMO-SEED",
      importerId: "csv",
      mappingId: "generic-executions-iso",
      mappingName: "Generic Executions (ISO / Comma)",
      rowMode: "execution",
      sourceLabel: "synthetic-demo-seed-20260105.csv",
      sourceSha256:
        "2222222222222222222222222222222222222222222222222222222222222222",
      fileSizeBytes: 420,
      totalDataRows: 12,
      importedExecutions: 12,
      duplicateInDatabaseExecutions: 0,
      duplicateInFileExecutions: 0,
      status: "committed",
      importedAtUtc: "2026-01-05T14:45:00Z",
      undoneAtUtc: null,
      accounts: [{ accountId: "DEMO-A", importedExecutions: 12 }],
    };

    const demoTags: TagRecord[] = [
      {
        tagId: 1,
        name: "Breakout Review",
        tradeCount: 1,
        createdAtUtc: "2026-01-05T14:40:00Z",
        updatedAtUtc: "2026-01-05T14:40:00Z",
      },
    ];

    const demoCustomMapping: StoredImportMapping = {
      ...BUILTIN_ISO_MAPPING,
      mappingId: "demo-custom-synthetic",
      name: "Demo Custom Synthetic Mapping",
      description: "Saved demo custom synthetic CSV mapping",
      isBuiltIn: false,
      createdAtUtc: "2026-01-05T14:35:00Z",
      updatedAtUtc: "2026-01-05T14:35:00Z",
    };

    const userInfo: JournalInfo = {
      schemaVersion: 4,
      journalMode: "wal",
      foreignKeysEnabled: true,
      accountCount: 1,
      instrumentCount: 1,
      fillCount: 2,
      tradeCount: 1,
      openPositionCount: 0,
    };
    const demoInfo: JournalInfo = {
      schemaVersion: 4,
      journalMode: "wal",
      foreignKeysEnabled: true,
      accountCount: 2,
      instrumentCount: 1,
      fillCount: 2,
      tradeCount: 1,
      openPositionCount: 0,
    };

    let resolveEnterDemo!: (value: unknown) => void;
    const pendingEnterDemo = new Promise((resolve) => {
      resolveEnterDemo = resolve;
    });

    let resolveDemoAccounts!: (value: unknown) => void;
    const pendingDemoAccounts = new Promise((resolve) => {
      resolveDemoAccounts = resolve;
    });

    function wrapWithEpoch<T>(data: T, mode = activeMode, epoch = activeEpoch) {
      return Promise.resolve({
        apiVersion: IPC_API_VERSION,
        schemaVersion: 4,
        workspaceId: mode,
        workspaceEpoch: epoch,
        data,
      });
    }

    invokeMock.mockImplementation((cmd: string) => {
      if (cmd === "v1_get_demo_status") {
        return wrapWithEpoch({
          activeMode,
          demoExists: activeMode === "demo",
          demoSeed: 20260105,
          demoAccountCount: activeMode === "demo" ? 2 : 0,
          demoInstrumentCount: activeMode === "demo" ? 1 : 0,
          demoFillCount: activeMode === "demo" ? 2 : 0,
          demoTradeCount: activeMode === "demo" ? 1 : 0,
          demoTagCount: activeMode === "demo" ? 1 : 0,
          demoNoteCount: activeMode === "demo" ? 1 : 0,
          demoBackupCount: 0,
          userJournalProtected: true,
        });
      }
      if (cmd === "v1_enter_demo_mode") {
        activeMode = "demo";
        activeEpoch = 2;
        return pendingEnterDemo;
      }
      if (cmd === "v1_get_journal_info") {
        return wrapWithEpoch(activeMode === "demo" ? demoInfo : userInfo);
      }
      if (cmd === "v1_list_accounts") {
        if (activeMode === "demo") {
          return pendingDemoAccounts;
        }
        return wrapWithEpoch([USER_ACCOUNT]);
      }
      if (cmd === "v1_list_instruments") {
        return wrapWithEpoch([DEMO_INSTRUMENT]);
      }
      if (cmd === "v1_list_import_mappings") {
        return wrapWithEpoch(
          activeMode === "demo"
            ? [BUILTIN_ISO_MAPPING, demoCustomMapping]
            : [BUILTIN_ISO_MAPPING],
        );
      }
      if (cmd === "v1_list_import_batches") {
        return wrapWithEpoch(activeMode === "demo" ? [demoBatch] : []);
      }
      if (cmd === "v1_list_tags") {
        return wrapWithEpoch(activeMode === "demo" ? demoTags : []);
      }
      if (cmd === "v1_list_backups") {
        return wrapWithEpoch([]);
      }
      if (cmd === "v1_query_trades") {
        const entry =
          activeMode === "demo" ? DEMO_TRADE_ENTRY : USER_TRADE_ENTRY;
        return wrapWithEpoch({
          items: [entry],
          page: 1,
          pageSize: 25,
          totalItems: 1,
          totalPages: 1,
          hasPreviousPage: false,
          hasNextPage: false,
          accountIds: [entry.accountId],
          instruments: ["SYN-IDX"],
        });
      }
      if (cmd === "v1_query_report") {
        return wrapWithEpoch(
          activeMode === "demo"
            ? makeSingleTradeReport("DEMO-A", "Breakout Review", "46.28")
            : makeSingleTradeReport("USER-SIM", null, "48.14"),
        );
      }
      throw new Error(`Unexpected command: ${cmd}`);
    });

    render(<App />);

    const demoSection = screen.getByRole("region", { name: "Demo mode" });
    await waitFor(() => {
      expect(
        within(screen.getByRole("region", { name: "Trade log" })).getByText(
          "48.14 USD",
        ),
      ).toBeInTheDocument();
      expect(
        within(
          screen.getByRole("region", { name: "Account management" }),
        ).getByText("USER-SIM"),
      ).toBeInTheDocument();
    });
    expect(
      within(
        within(
          screen.getByRole("region", { name: "CSV import preview" }),
        ).getByLabelText("Import Mapping"),
      ).queryByRole("option", {
        name: "Demo Custom Synthetic Mapping (saved)",
      }),
    ).not.toBeInTheDocument();

    // Start switching to Demo Mode (v1_enter_demo_mode is still in flight).
    fireEvent.click(
      within(demoSection).getByRole("button", { name: "Enter Demo Mode" }),
    );

    // Every view-changing and writing control must be disabled during the switch.
    const showArchivedDuringTransition = screen.getByLabelText("Show archived");
    await waitFor(() => {
      expect(showArchivedDuringTransition).toBeDisabled();
      expect(screen.getByLabelText("Filter by account")).toBeDisabled();
      expect(screen.getByLabelText("Filter by instrument")).toBeDisabled();
      expect(screen.getByLabelText("Filter by status")).toBeDisabled();
      expect(screen.getByLabelText("Sort trades by")).toBeDisabled();
      expect(
        screen.getByLabelText("Separate simulation accounts"),
      ).toBeDisabled();
      expect(screen.getByLabelText("Show undone")).toBeDisabled();
      expect(screen.getByLabelText("Recalculate scope")).toBeDisabled();
      expect(screen.getByLabelText("Preview Default Account")).toBeDisabled();
      expect(screen.getByLabelText("CSV File")).toBeDisabled();
      expect(
        screen.getByRole("button", { name: "Add Account" }),
      ).toBeDisabled();
    });

    // Clicking Show archived while the switch is pending must be ignored.
    fireEvent.click(showArchivedDuringTransition);

    // Now finish v1_enter_demo_mode so reloadWorkspaceAfterModeSwitch starts
    // awaiting v1_list_accounts (still pending).
    resolveEnterDemo({
      apiVersion: IPC_API_VERSION,
      schemaVersion: 4,
      workspaceId: "demo",
      workspaceEpoch: 2,
      data: {
        status: {
          activeMode: "demo",
          demoExists: true,
          demoSeed: 20260105,
          demoAccountCount: 2,
          demoInstrumentCount: 1,
          demoFillCount: 2,
          demoTradeCount: 1,
          demoTagCount: 1,
          demoNoteCount: 1,
          demoBackupCount: 0,
          userJournalProtected: true,
        },
        journalInfo: demoInfo,
        seededFresh: true,
      },
    });

    await waitFor(() => {
      expect(
        within(demoSection).getByText("DEMO MODE · SYNTHETIC DATA ONLY"),
      ).toBeInTheDocument();
    });

    // While initialization is still awaiting v1_list_accounts, Show archived
    // stays disabled and the switch must NOT yet report a success notice.
    const showArchivedDuringReload = screen.getByLabelText("Show archived");
    expect(showArchivedDuringReload).toBeDisabled();
    expect(
      within(demoSection).queryByText(/Entered Demo Mode with fresh synthetic/),
    ).not.toBeInTheDocument();

    // Attempt clicking Show archived mid-reload.
    fireEvent.click(showArchivedDuringReload);
    fireEvent.change(showArchivedDuringReload, { target: { checked: true } });

    // Resolve the Demo accounts response so initialization can finish.
    resolveDemoAccounts({
      apiVersion: IPC_API_VERSION,
      schemaVersion: 4,
      workspaceId: "demo",
      workspaceEpoch: 2,
      data: DEMO_ACCOUNTS,
    });

    // Switch reports success ONLY after full initialization completes, and
    // every Demo Mode dataset (accounts, instruments, batches, tags, trade log,
    // and reports) is populated completely.
    await waitFor(() => {
      expect(
        within(demoSection).getByText(
          /Entered Demo Mode with fresh synthetic data/,
        ),
      ).toBeInTheDocument();
    });

    expect(
      within(
        screen.getByRole("region", { name: "Account management" }),
      ).getByText("DEMO-A"),
    ).toBeInTheDocument();
    expect(
      within(
        screen.getByRole("region", { name: "Instrument management" }),
      ).getByText(/Synthetic Index Micro/),
    ).toBeInTheDocument();
    const demoImportMappingSelect = within(
      screen.getByRole("region", { name: "CSV import preview" }),
    ).getByLabelText("Import Mapping");
    expect(
      within(demoImportMappingSelect).getByRole("option", {
        name: "Demo Custom Synthetic Mapping (saved)",
      }),
    ).toBeInTheDocument();
    expect(
      within(screen.getByRole("region", { name: "Import batches" })).getByText(
        "synthetic-demo-seed-20260105.csv",
      ),
    ).toBeInTheDocument();
    expect(
      within(screen.getByRole("region", { name: "Tag management" })).getByText(
        "Breakout Review",
      ),
    ).toBeInTheDocument();
    expect(
      within(screen.getByRole("region", { name: "Trade log" })).getByText(
        "46.28 USD",
      ),
    ).toBeInTheDocument();
    expect(
      within(screen.getByRole("region", { name: "Reports" })).getAllByText(
        "46.28 USD",
      ).length,
    ).toBeGreaterThanOrEqual(1);

    // Controls re-enable cleanly once initialization is finished.
    expect(screen.getByLabelText("Show archived")).toBeEnabled();
    expect(screen.getByLabelText("Filter by account")).toBeEnabled();
    expect(screen.getByLabelText("Separate simulation accounts")).toBeEnabled();
  });

  it("marks the whole content root inert and aria-busy during a workspace switch so every rendered interactive element is non-interactive until the switch finishes", async () => {
    (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__ = {};

    let activeMode: "user" | "demo" = "user";
    let activeEpoch = 1;

    const userInfo: JournalInfo = {
      schemaVersion: 4,
      journalMode: "wal",
      foreignKeysEnabled: true,
      accountCount: 1,
      instrumentCount: 1,
      fillCount: 2,
      tradeCount: 1,
      openPositionCount: 0,
    };
    const demoInfo: JournalInfo = {
      schemaVersion: 4,
      journalMode: "wal",
      foreignKeysEnabled: true,
      accountCount: 2,
      instrumentCount: 1,
      fillCount: 2,
      tradeCount: 1,
      openPositionCount: 0,
    };

    const previewWithQuestionsAndTabs: ImportPreviewResult = {
      importerId: "csv",
      mappingId: "generic-executions-iso",
      mappingName: "Generic Executions (ISO / Comma)",
      rowMode: "execution",
      sourceLabel: "synthetic.csv",
      sourceSha256:
        "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
      databaseStateFingerprint: "db-fp-user-1",
      decisionFingerprint: "decision-fp-1",
      fileSizeBytes: 180,
      maxFileBytes: 10 * 1024 * 1024,
      headers: [
        "fill_id",
        "timestamp",
        "account_id",
        "contract",
        "side",
        "quantity",
        "price",
        "commission",
        "fee",
      ],
      warnings: [],
      readyToImport: false,
      summary: {
        totalDataRows: 2,
        newRows: 1,
        duplicateRows: 0,
        partialDuplicateRows: 0,
        invalidRows: 0,
        needsUserInputRows: 1,
        totalGeneratedExecutions: 1,
        newExecutions: 1,
        duplicateInDatabaseExecutions: 0,
        duplicateInFileExecutions: 0,
        pendingQuestionCount: 3,
        missingAccounts: [],
        missingInstruments: [],
      },
      accountSummaries: [
        {
          accountId: "USER-SIM",
          existsInDatabase: true,
          newExecutions: 1,
          duplicateInDatabaseExecutions: 0,
          duplicateInFileExecutions: 0,
          contracts: ["SYN-IDX"],
        },
      ],
      questions: [
        {
          kind: "missingTimezone",
          questionId: "q-missing-tz",
          affectedLineNumbers: [2],
          sampleValues: ["2026-01-05 09:30:00"],
          prompt: "Choose timezone for naive timestamps.",
          suggestedTimezones: [
            { value: "America/New_York", label: "America/New_York" },
            { value: "UTC", label: "UTC" },
          ],
        },
        {
          kind: "ambiguousTimezoneAbbreviation",
          questionId: "q-abbrev-tz",
          abbreviation: "CST",
          affectedLineNumbers: [3],
          sampleValues: ["2026-01-05 09:35:00 CST"],
          prompt: "Resolve ambiguous timezone abbreviation CST.",
          candidates: [
            { value: "America/Chicago", label: "America/Chicago" },
            { value: "Asia/Shanghai", label: "Asia/Shanghai" },
          ],
        },
        {
          kind: "ambiguousDstTransition",
          questionId: "q-dst-1",
          lineNumber: 4,
          field: "timestamp",
          timezone: "America/New_York",
          rawValue: "2026-11-01 01:30:00",
          prompt:
            "Select whether the repeated local time occurred before or after DST ended.",
          options: [
            {
              choice: "earlier",
              label: "Before fall-back (EDT, -04:00)",
              offset: "-04:00",
              abbreviation: "EDT",
              timestampUtc: "2026-11-01T05:30:00Z",
            },
            {
              choice: "later",
              label: "After fall-back (EST, -05:00)",
              offset: "-05:00",
              abbreviation: "EST",
              timestampUtc: "2026-11-01T06:30:00Z",
            },
          ],
        },
      ],
      rows: [
        {
          lineNumber: 2,
          status: "new",
          issues: [],
          questionIds: ["q-missing-tz"],
          executions: [
            {
              sourceLineNumber: 2,
              origin: "execution",
              fillId: "PREV-1",
              orderId: null,
              sequence: 1,
              timestampUtc: "2026-01-05T14:30:00Z",
              accountId: "USER-SIM",
              contract: "SYN-IDX",
              side: "buy",
              quantity: "1",
              price: "4200",
              commission: "1.3",
              fee: "0.56",
              duplicateStatus: { state: "new" },
            },
          ],
        },
      ],
      candidateFills: [
        {
          sourceLineNumber: 2,
          origin: "execution",
          fillId: "PREV-1",
          orderId: null,
          sequence: 1,
          timestampUtc: "2026-01-05T14:30:00Z",
          accountId: "USER-SIM",
          contract: "SYN-IDX",
          side: "buy",
          quantity: "1",
          price: "4200",
          commission: "1.3",
          fee: "0.56",
          duplicateStatus: { state: "new" },
        },
      ],
      simulation: {
        state: "skipped",
        reason: "Pending timezone answers",
        missingInstruments: [],
      },
    };

    let resolveEnterDemo!: (value: unknown) => void;
    const pendingEnterDemo = new Promise((resolve) => {
      resolveEnterDemo = resolve;
    });

    let resolveDemoAccounts!: (value: unknown) => void;
    const pendingDemoAccounts = new Promise((resolve) => {
      resolveDemoAccounts = resolve;
    });

    function wrapWithEpoch<T>(data: T, mode = activeMode, epoch = activeEpoch) {
      return Promise.resolve({
        apiVersion: IPC_API_VERSION,
        schemaVersion: 4,
        workspaceId: mode,
        workspaceEpoch: epoch,
        data,
      });
    }

    invokeMock.mockImplementation((cmd: string) => {
      if (cmd === "v1_get_demo_status") {
        return wrapWithEpoch({
          activeMode,
          demoExists: activeMode === "demo",
          demoSeed: 20260105,
          demoAccountCount: activeMode === "demo" ? 2 : 0,
          demoInstrumentCount: activeMode === "demo" ? 1 : 0,
          demoFillCount: activeMode === "demo" ? 2 : 0,
          demoTradeCount: activeMode === "demo" ? 1 : 0,
          demoTagCount: 0,
          demoNoteCount: 0,
          demoBackupCount: 0,
          userJournalProtected: true,
        });
      }
      if (cmd === "v1_enter_demo_mode") {
        activeMode = "demo";
        activeEpoch = 2;
        return pendingEnterDemo;
      }
      if (cmd === "v1_get_journal_info") {
        return wrapWithEpoch(activeMode === "demo" ? demoInfo : userInfo);
      }
      if (cmd === "v1_list_accounts") {
        if (activeMode === "demo") {
          return pendingDemoAccounts;
        }
        return wrapWithEpoch([USER_ACCOUNT]);
      }
      if (cmd === "v1_list_instruments") {
        return wrapWithEpoch([DEMO_INSTRUMENT]);
      }
      if (cmd === "v1_list_import_mappings") {
        return wrapWithEpoch([BUILTIN_ISO_MAPPING]);
      }
      if (cmd === "v1_list_import_batches") {
        return wrapWithEpoch([]);
      }
      if (cmd === "v1_list_tags") {
        return wrapWithEpoch([]);
      }
      if (cmd === "v1_list_backups") {
        return wrapWithEpoch([]);
      }
      if (cmd === "v1_query_trades") {
        const entry =
          activeMode === "demo" ? DEMO_TRADE_ENTRY : USER_TRADE_ENTRY;
        return wrapWithEpoch({
          items: [entry],
          page: 1,
          pageSize: 25,
          totalItems: 1,
          totalPages: 1,
          hasPreviousPage: false,
          hasNextPage: false,
          accountIds: [entry.accountId],
          instruments: ["SYN-IDX"],
        });
      }
      if (cmd === "v1_query_report") {
        return wrapWithEpoch(
          activeMode === "demo"
            ? makeSingleTradeReport("DEMO-A", null, "46.28")
            : makeSingleTradeReport("USER-SIM", null, "48.14"),
        );
      }
      if (cmd === "v1_preview_csv_import") {
        return wrapWithEpoch(previewWithQuestionsAndTabs);
      }
      throw new Error(`Unexpected command: ${cmd}`);
    });

    const INTERACTIVE_SELECTOR = [
      "a[href]",
      "button",
      "input",
      "select",
      "textarea",
      "summary",
      "details",
      '[contenteditable]:not([contenteditable="false"])',
      '[tabindex]:not([tabindex="-1"])',
      '[role="button"]',
      '[role="tab"]',
      '[role="link"]',
      '[role="checkbox"]',
      '[role="switch"]',
      '[role="textbox"]',
      '[role="combobox"]',
      '[role="listbox"]',
      '[role="menuitem"]',
    ].join(", ");

    function assertAllInteractiveElementsLocked(root: HTMLElement) {
      expect(root).toHaveAttribute("inert");
      expect(root).toHaveAttribute("aria-busy", "true");

      const switchStatus = screen.getByTestId("workspace-switch-status");
      expect(switchStatus).toHaveAttribute("role", "status");
      expect(switchStatus.closest("[inert]")).toBeNull();
      expect(switchStatus.querySelectorAll(INTERACTIVE_SELECTOR)).toHaveLength(
        0,
      );

      const allDocumentInteractive = Array.from(
        document.body.querySelectorAll<HTMLElement>(INTERACTIVE_SELECTOR),
      );
      const rootInteractive = Array.from(
        root.querySelectorAll<HTMLElement>(INTERACTIVE_SELECTOR),
      );
      // Every interactive element in the entire document must live under the
      // inert content root; only the non-interactive switch status is outside.
      expect(rootInteractive.length).toBe(allDocumentInteractive.length);
      expect(rootInteractive.length).toBeGreaterThan(20);

      for (const element of rootInteractive) {
        const isInert = element.closest("[inert]") !== null;
        const isDisabled =
          element.matches(":disabled") ||
          element.getAttribute("aria-disabled") === "true";
        expect(
          isInert || isDisabled,
          `Interactive element <${element.tagName.toLowerCase()}> (${element.getAttribute("aria-label") ?? element.textContent?.trim() ?? ""}) must be inert or disabled during a workspace switch`,
        ).toBe(true);
        if (element.matches("button, input, select, textarea")) {
          expect(
            element.matches(":disabled"),
            `Form control <${element.tagName.toLowerCase()}> (${element.getAttribute("aria-label") ?? element.textContent?.trim() ?? ""}) must match :disabled during a workspace switch`,
          ).toBe(true);
        }
      }
    }

    render(<App />);

    await waitFor(() => {
      expect(
        within(screen.getByRole("region", { name: "Trade log" })).getByText(
          "48.14 USD",
        ),
      ).toBeInTheDocument();
    });

    // Populate CSV Content and run a preview that renders timezone/DST answer
    // controls and preview filter tabs so they are present in the DOM when the
    // switch begins.
    const csvSection = screen.getByRole("region", {
      name: "CSV import preview",
    });
    fireEvent.change(within(csvSection).getByLabelText("CSV Content"), {
      target: {
        value:
          "fill_id,timestamp,account_id,contract,side,quantity,price,commission,fee\nPREV-1,2026-01-05 09:30:00,USER-SIM,SYN-IDX,buy,1,4200,1.3,0.56",
      },
    });
    fireEvent.click(
      within(csvSection).getByRole("button", { name: "Preview CSV Import" }),
    );

    await waitFor(() => {
      expect(
        within(csvSection).getByLabelText("Missing timezone selection"),
      ).toBeInTheDocument();
      expect(
        within(csvSection).getByLabelText("Resolve timezone CST"),
      ).toBeInTheDocument();
      expect(
        within(csvSection).getByLabelText("Resolve DST line 4"),
      ).toBeInTheDocument();
      expect(
        within(csvSection).getByRole("tablist", {
          name: "Filter preview items",
        }),
      ).toBeInTheDocument();
    });

    const contentRoot = screen.getByTestId("workspace-content-root");
    expect(contentRoot).not.toHaveAttribute("inert");
    expect(contentRoot).not.toHaveAttribute("aria-busy");
    expect(
      screen.queryByTestId("workspace-switch-status"),
    ).not.toBeInTheDocument();

    // Start switching to Demo Mode (v1_enter_demo_mode stays pending with the
    // CSV content, timezone/DST controls, and preview filter tabs mounted).
    const demoSection = screen.getByRole("region", { name: "Demo mode" });
    fireEvent.click(
      within(demoSection).getByRole("button", { name: "Enter Demo Mode" }),
    );

    await waitFor(() => {
      expect(contentRoot).toHaveAttribute("inert");
      expect(contentRoot).toHaveAttribute("aria-busy", "true");
    });

    // Confirm the rendered tree during the switch actually contains textareas,
    // selects, inputs, links, and preview filter tabs, then assert generically
    // over every rendered interactive element under the content root.
    expect(
      contentRoot.querySelectorAll("textarea").length,
    ).toBeGreaterThanOrEqual(1);
    expect(
      contentRoot.querySelectorAll('[role="tab"]').length,
    ).toBeGreaterThanOrEqual(4);
    expect(
      contentRoot.querySelectorAll("a[href]").length,
    ).toBeGreaterThanOrEqual(1);
    assertAllInteractiveElementsLocked(contentRoot);

    // Resolve v1_enter_demo_mode; initialization still awaits v1_list_accounts,
    // so the whole content root must remain inert and aria-busy.
    resolveEnterDemo({
      apiVersion: IPC_API_VERSION,
      schemaVersion: 4,
      workspaceId: "demo",
      workspaceEpoch: 2,
      data: {
        status: {
          activeMode: "demo",
          demoExists: true,
          demoSeed: 20260105,
          demoAccountCount: 2,
          demoInstrumentCount: 1,
          demoFillCount: 2,
          demoTradeCount: 1,
          demoTagCount: 0,
          demoNoteCount: 0,
          demoBackupCount: 0,
          userJournalProtected: true,
        },
        journalInfo: demoInfo,
        seededFresh: true,
      },
    });

    await waitFor(() => {
      expect(
        within(demoSection).getByText("DEMO MODE · SYNTHETIC DATA ONLY"),
      ).toBeInTheDocument();
    });
    assertAllInteractiveElementsLocked(contentRoot);

    // Resolve the remaining initialization call so the switch finishes.
    resolveDemoAccounts({
      apiVersion: IPC_API_VERSION,
      schemaVersion: 4,
      workspaceId: "demo",
      workspaceEpoch: 2,
      data: DEMO_ACCOUNTS,
    });

    await waitFor(() => {
      expect(contentRoot).not.toHaveAttribute("inert");
      expect(contentRoot).not.toHaveAttribute("aria-busy");
    });

    expect(
      screen.queryByTestId("workspace-switch-status"),
    ).not.toBeInTheDocument();

    const postSwitchInteractive = Array.from(
      contentRoot.querySelectorAll<HTMLElement>(INTERACTIVE_SELECTOR),
    );
    expect(postSwitchInteractive.length).toBeGreaterThan(20);
    for (const element of postSwitchInteractive) {
      expect(element.closest("[inert]")).toBeNull();
    }
    expect(screen.getByLabelText("CSV Content")).toBeEnabled();
    expect(screen.getByLabelText("Show archived")).toBeEnabled();
    expect(
      within(demoSection).getByRole("button", { name: "Exit Demo Mode" }),
    ).toBeEnabled();
  });
});
