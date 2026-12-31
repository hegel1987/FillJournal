import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import App from "./App";
import {
  autoMatchColumnsFromHeaders,
  columnRefToOptionValue,
  createBuiltinStarterProfile,
  optionValueToColumnRef,
  parseMappingProfileJson,
  stringifyMappingProfile,
  suggestCustomMappingId,
  switchProfileRowMode,
} from "./csvMapping";
import {
  AccountRecord,
  CsvInspectRequest,
  CsvImportConfirmRequest,
  CsvImportPreviewRequest,
  CsvMappingProfile,
  DEFAULT_MAX_CSV_BYTES,
  IPC_API_VERSION,
  ImportBatchRecord,
  ImportPreviewResult,
  InstrumentRecord,
  StoredImportMapping,
  Trade,
  TradeIdentity,
  TradeLogEntry,
  formatByteSize,
  tradeIdentitiesEqual,
  tradeIdentityFromTrade,
} from "./ipc";

const invokeMock = vi.fn();

vi.mock("@tauri-apps/api/core", () => ({
  invoke: (...args: unknown[]) => invokeMock(...args),
}));

const DEMO_ACCOUNTS: AccountRecord[] = [
  {
    accountId: "DEMO-A",
    displayName: "Demo Primary",
    accountKind: "demo",
    baseCurrency: "USD",
    broker: "Synthetic Broker",
    isArchived: false,
    notes: null,
    createdAtUtc: "2026-01-05T14:00:00Z",
    updatedAtUtc: "2026-01-05T14:00:00Z",
  },
  {
    accountId: "DEMO-B",
    displayName: "Demo Secondary",
    accountKind: "paper",
    baseCurrency: "USD",
    broker: null,
    isArchived: false,
    notes: null,
    createdAtUtc: "2026-01-05T14:00:00Z",
    updatedAtUtc: "2026-01-05T14:00:00Z",
  },
];

const DEMO_INSTRUMENTS: InstrumentRecord[] = [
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
];

const BUILTIN_MAPPINGS: StoredImportMapping[] = [
  {
    mappingId: "generic-executions-iso",
    name: "Generic Executions (ISO / Comma)",
    description: "Comma-delimited ISO executions",
    sourceFormat: "csv",
    rowMode: "execution",
    mappingSchemaVersion: 1,
    mappingJson: stringifyMappingProfile(
      createBuiltinStarterProfile("generic-executions-iso"),
    ),
    isBuiltIn: true,
    createdAtUtc: null,
    updatedAtUtc: null,
  },
  {
    mappingId: "generic-executions-eu",
    name: "Generic Executions (European Semicolon / Comma Decimal)",
    description: "Semicolon EU executions",
    sourceFormat: "csv",
    rowMode: "execution",
    mappingSchemaVersion: 1,
    mappingJson: stringifyMappingProfile(
      createBuiltinStarterProfile("generic-executions-eu"),
    ),
    isBuiltIn: true,
    createdAtUtc: null,
    updatedAtUtc: null,
  },
  {
    mappingId: "generic-completed-trades",
    name: "Generic Completed Trades (Converted to Executions)",
    description: "Completed round-trip trades",
    sourceFormat: "csv",
    rowMode: "completedTrade",
    mappingSchemaVersion: 1,
    mappingJson: stringifyMappingProfile(
      createBuiltinStarterProfile("generic-completed-trades"),
    ),
    isBuiltIn: true,
    createdAtUtc: null,
    updatedAtUtc: null,
  },
];

const IMPORTED_TRADE_DETAIL: Trade = {
  tradeId: "DEMO-A:SYN-IDX:1",
  accountId: "DEMO-A",
  contract: "SYN-IDX",
  instrument: "SYN-IDX",
  currency: "USD",
  contractMultiplier: "5",
  side: "long",
  status: "closed",
  openedAt: "2026-01-05T14:30:00Z",
  closedAt: "2026-01-05T14:35:00Z",
  entryQuantity: "2",
  exitQuantity: "2",
  openQuantity: "0",
  maxQuantity: "2",
  averageEntryPrice: "4200",
  openAverageEntryPrice: null,
  averageExitPrice: "4204.5",
  entryNotional: "42000",
  exitNotional: "42045",
  realizedGrossPnl: "45",
  realizedCommission: { state: "known", value: "2.6" },
  realizedFee: { state: "unknown" },
  realizedCost: { state: "unknown" },
  realizedNetPnl: { state: "unknown" },
  openCommission: { state: "known", value: "0" },
  openFee: { state: "known", value: "0" },
  openCost: { state: "known", value: "0" },
  initialRisk: null,
  rMultiple: { state: "notCalculable" },
  hasMissingFee: true,
  hasMissingCost: true,
  legs: [
    {
      fillId: "EU-100",
      orderId: null,
      sequence: null,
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
      fillId: "EU-101",
      orderId: null,
      sequence: null,
      timestampUtc: "2026-01-05T14:35:00Z",
      side: "sell",
      role: "close",
      quantity: "2",
      fillQuantity: "2",
      price: "4204.5",
      notionalValue: "42045",
      matchedEntryPrice: "4200",
      positionQuantityAfter: "0",
      positionAverageEntryPriceAfter: null,
      commission: "1.3",
      fee: null,
      allocatedCommission: { state: "known", value: "1.3" },
      allocatedFee: { state: "unknown" },
      allocatedCost: { state: "unknown" },
      matchedEntryCost: { state: "known", value: "1.86" },
      realizedGrossPnl: "45",
      realizedCost: { state: "unknown" },
      realizedNetPnl: { state: "unknown" },
    },
  ],
};

function toTradeLogEntry(trade: Trade): TradeLogEntry {
  const { legs, ...rest } = trade;
  const openingLeg = legs[0];
  return {
    ...rest,
    openingFillId: openingLeg.fillId,
    tradeIdentity: tradeIdentityFromTrade(trade)!,
    executionCount: legs.length,
  };
}

function makeCsvFile(name: string, content: string): File {
  const bytes = new TextEncoder().encode(content);
  const file = new File([bytes], name, { type: "text/csv" });
  Object.defineProperty(file, "arrayBuffer", {
    value: () =>
      Promise.resolve(
        bytes.buffer.slice(bytes.byteOffset, bytes.byteOffset + bytes.byteLength),
      ),
  });
  return file;
}

describe("CSV mapping helpers", () => {
  it("parses, serializes, switches row modes, suggests unique custom IDs, and auto-matches headers", () => {
    const starter = createBuiltinStarterProfile("generic-executions-iso");
    const roundTripped = parseMappingProfileJson(
      stringifyMappingProfile(starter),
    );
    expect(roundTripped.error).toBeNull();
    expect(roundTripped.profile).toEqual(starter);

    expect(
      suggestCustomMappingId(
        "generic-executions-iso",
        new Set(["custom-executions-iso"]),
      ),
    ).toBe("custom-executions-iso-2");

    const completed = switchProfileRowMode(starter, "completedTrade");
    expect(completed.rowMode).toBe("completedTrade");
    if (completed.rowMode === "completedTrade") {
      expect(completed.columns.entryPrice).toEqual({ header: "entry_price" });
    }

    // Separate trade_date + trade_time should map to separate date and time columns.
    const matched = autoMatchColumnsFromHeaders(
      starter,
      [
        "ExecRef",
        "TradeDate",
        "TradeTime",
        "Symbol",
        "Action",
        "Qty",
        "FillPrice",
        "Comm",
        "ExchFee",
      ],
      [],
    );
    expect(matched.rowMode).toBe("execution");
    if (matched.rowMode === "execution") {
      expect(matched.columns.fillId).toEqual({ header: "ExecRef" });
      expect(matched.columns.timestamp).toBeNull();
      expect(matched.columns.date).toEqual({ header: "TradeDate" });
      expect(matched.columns.time).toEqual({ header: "TradeTime" });
      expect(matched.columns.contract).toEqual({ header: "Symbol" });
      expect(matched.columns.side).toEqual({ header: "Action" });
      expect(matched.columns.quantity).toEqual({ header: "Qty" });
      expect(matched.columns.price).toEqual({ header: "FillPrice" });
      expect(matched.columns.commission).toEqual({ header: "Comm" });
      expect(matched.columns.fee).toEqual({ header: "ExchFee" });
    }

    expect(columnRefToOptionValue({ header: "a:b" })).toBe("header:a:b");
    expect(optionValueToColumnRef("header:a:b")).toEqual({ header: "a:b" });
    expect(columnRefToOptionValue({ index: 3 })).toBe("index:3");
    expect(optionValueToColumnRef("index:3")).toEqual({ index: 3 });

    expect(formatByteSize(512)).toBe("512 B");
    expect(formatByteSize(2048)).toBe("2.0 KB");
    expect(formatByteSize(10 * 1024 * 1024)).toBe("10.00 MB");
  });
});

describe("Phase 11 CSV Import UI End-to-End", () => {
  beforeEach(() => {
    invokeMock.mockReset();
  });

  afterEach(() => {
    delete (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__;
  });

  it("completes the full UI flow: file selection, column inspection, visual mapping & save, preview with errors/duplicates, discard unconfirmed, confirm to Trade Log, and undo in Import History", async () => {
    (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__ = {};

    const savedMappings: StoredImportMapping[] = [...BUILTIN_MAPPINGS];
    let savedCustomProfile: CsvMappingProfile | null = null;
    let batches: ImportBatchRecord[] = [];
    let tradesInDb: Trade[] = [];
    let confirmCalls = 0;

    const batchId = "imp-000001-aabbccddeeff";
    const srcShaClean = "1".repeat(64);
    const dbFp0 = "a".repeat(64);
    const dbFp1 = "b".repeat(64);
    const dbFp2 = "c".repeat(64);
    const decClean = "2".repeat(64);

    invokeMock.mockImplementation(
      (cmd: string, args?: Record<string, unknown>) => {
        if (cmd === "v1_get_journal_info") {
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 3,
            data: {
              schemaVersion: 3,
              journalMode: "wal",
              foreignKeysEnabled: true,
              accountCount: DEMO_ACCOUNTS.length,
              instrumentCount: DEMO_INSTRUMENTS.length,
              fillCount: tradesInDb.length * 2,
              tradeCount: tradesInDb.length,
              openPositionCount: 0,
            },
          });
        }
        if (cmd === "v1_list_accounts") {
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 3,
            data: DEMO_ACCOUNTS,
          });
        }
        if (cmd === "v1_list_instruments") {
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 3,
            data: DEMO_INSTRUMENTS,
          });
        }
        if (cmd === "v1_list_import_mappings") {
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 3,
            data: [...savedMappings],
          });
        }
        if (cmd === "v1_save_import_mapping") {
          const input = args?.input as { mappingJson: string };
          const parsed = parseMappingProfileJson(input.mappingJson).profile!;
          savedCustomProfile = parsed;
          const record: StoredImportMapping = {
            mappingId: parsed.mappingId,
            name: parsed.name,
            description: parsed.description,
            sourceFormat: "csv",
            rowMode: parsed.rowMode,
            mappingSchemaVersion: 1,
            mappingJson: stringifyMappingProfile(parsed),
            isBuiltIn: false,
            createdAtUtc: "2026-01-05T14:20:00Z",
            updatedAtUtc: "2026-01-05T14:20:00Z",
          };
          const idx = savedMappings.findIndex(
            (m) => m.mappingId === record.mappingId,
          );
          if (idx >= 0) {
            savedMappings[idx] = record;
          } else {
            savedMappings.push(record);
          }
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 3,
            data: record,
          });
        }
        if (cmd === "v1_inspect_csv_source") {
          const req = args?.request as CsvInspectRequest;
          const delimiter = req.options?.csv?.delimiter ?? ",";
          if (delimiter === ",") {
            return Promise.resolve({
              apiVersion: IPC_API_VERSION,
              schemaVersion: 3,
              data: {
                sourceLabel: req.source.label,
                fileSizeBytes: 240,
                maxFileBytes: DEFAULT_MAX_CSV_BYTES,
                delimiter: ",",
                hasHeader: true,
                headerLineNumber: 1,
                headers: [
                  "ExecRef;TradeDate;TradeTime;Symbol;Action;Qty;FillPrice;Comm;ExchFee",
                ],
                duplicateHeaders: [],
                columnCount: 1,
                sampleRows: [
                  {
                    lineNumber: 2,
                    values: [
                      "EU-100;05.01.2026;14:30:00;SYN-IDX;BUY;2;4200,00;1,30;0,56",
                    ],
                  },
                ],
                sampleIssues: [],
                detectedDelimiterHint: ";",
              },
            });
          }
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 3,
            data: {
              sourceLabel: req.source.label,
              fileSizeBytes: 240,
              maxFileBytes: DEFAULT_MAX_CSV_BYTES,
              delimiter: ";",
              hasHeader: true,
              headerLineNumber: 1,
              headers: [
                "ExecRef",
                "TradeDate",
                "TradeTime",
                "Symbol",
                "Action",
                "Qty",
                "FillPrice",
                "Comm",
                "ExchFee",
              ],
              duplicateHeaders: [],
              columnCount: 9,
              sampleRows: [
                {
                  lineNumber: 2,
                  values: [
                    "EU-100",
                    "05.01.2026",
                    "14:30:00",
                    "SYN-IDX",
                    "BUY",
                    "2",
                    "4200,00",
                    "1,30",
                    "0,56",
                  ],
                },
              ],
              sampleIssues: [],
              detectedDelimiterHint: null,
            },
          });
        }
        if (cmd === "v1_preview_csv_import") {
          const req = args?.request as CsvImportPreviewRequest;
          const isDirty = req.source.label.includes("with-errors");
          const result: ImportPreviewResult = isDirty
            ? {
                importerId: "csv",
                mappingId: "custom-synth-eu",
                mappingName: "Synthetic EU Broker",
                rowMode: "execution",
                sourceLabel: req.source.label,
                sourceSha256: "9".repeat(64),
                databaseStateFingerprint: dbFp0,
                decisionFingerprint: "8".repeat(64),
                fileSizeBytes: 260,
                maxFileBytes: DEFAULT_MAX_CSV_BYTES,
                headers: [
                  "ExecRef",
                  "TradeDate",
                  "TradeTime",
                  "Symbol",
                  "Action",
                  "Qty",
                  "FillPrice",
                  "Comm",
                  "ExchFee",
                ],
                warnings: [
                  "Optional column 'orderId' was omitted; values treated as null.",
                ],
                readyToImport: false,
                summary: {
                  totalDataRows: 4,
                  newRows: 2,
                  duplicateRows: 1,
                  partialDuplicateRows: 0,
                  invalidRows: 1,
                  needsUserInputRows: 0,
                  totalGeneratedExecutions: 3,
                  newExecutions: 2,
                  duplicateInDatabaseExecutions: 0,
                  duplicateInFileExecutions: 1,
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
                    duplicateInFileExecutions: 1,
                    contracts: ["SYN-IDX"],
                  },
                ],
                questions: [],
                rows: [
                  {
                    lineNumber: 2,
                    status: "new",
                    executions: [
                      {
                        sourceLineNumber: 2,
                        origin: "execution",
                        fillId: "EU-100",
                        orderId: null,
                        sequence: null,
                        timestampUtc: "2026-01-05T14:30:00Z",
                        accountId: "DEMO-A",
                        contract: "SYN-IDX",
                        side: "buy",
                        quantity: "2",
                        price: "4200",
                        commission: "1.3",
                        fee: "0.56",
                        duplicateStatus: { state: "new" },
                      },
                    ],
                    issues: [],
                    questionIds: [],
                  },
                  {
                    lineNumber: 3,
                    status: "duplicate",
                    executions: [
                      {
                        sourceLineNumber: 3,
                        origin: "execution",
                        fillId: "EU-100",
                        orderId: null,
                        sequence: null,
                        timestampUtc: "2026-01-05T14:30:00Z",
                        accountId: "DEMO-A",
                        contract: "SYN-IDX",
                        side: "buy",
                        quantity: "2",
                        price: "4200",
                        commission: "1.3",
                        fee: "0.56",
                        duplicateStatus: {
                          state: "duplicateInFile",
                          firstLineNumber: 2,
                        },
                      },
                    ],
                    issues: [],
                    questionIds: [],
                  },
                  {
                    lineNumber: 4,
                    status: "new",
                    executions: [
                      {
                        sourceLineNumber: 4,
                        origin: "execution",
                        fillId: "EU-101",
                        orderId: null,
                        sequence: null,
                        timestampUtc: "2026-01-05T14:35:00Z",
                        accountId: "DEMO-A",
                        contract: "SYN-IDX",
                        side: "sell",
                        quantity: "2",
                        price: "4204.5",
                        commission: "1.3",
                        fee: null,
                        duplicateStatus: { state: "new" },
                      },
                    ],
                    issues: [],
                    questionIds: [],
                  },
                  {
                    lineNumber: 5,
                    status: "invalid",
                    executions: [],
                    issues: [
                      {
                        lineNumber: 5,
                        field: "quantity",
                        rawValue: "-1",
                        message: "quantity must be greater than zero",
                      },
                    ],
                    questionIds: [],
                  },
                ],
                candidateFills: [],
                simulation: {
                  state: "calculated",
                  affectedAccounts: ["DEMO-A"],
                  existingFillCount: 0,
                  newFillCount: 2,
                  output: {
                    positions: [],
                    trades: [IMPORTED_TRADE_DETAIL],
                    currencySummaries: [],
                    accountCurrencySummaries: [
                      {
                        accountId: "DEMO-A",
                        currency: "USD",
                        closedTradeCount: 1,
                        openTradeCount: 0,
                        missingCostTradeCount: 1,
                        realizedGrossPnl: "45",
                        realizedCommission: { state: "known", value: "2.6" },
                        realizedFee: { state: "unknown" },
                        realizedCost: { state: "unknown" },
                        realizedNetPnl: { state: "unknown" },
                        openCommission: { state: "known", value: "0" },
                        openFee: { state: "known", value: "0" },
                        openCost: { state: "known", value: "0" },
                        rCalculatedTradeCount: 0,
                        totalR: { state: "notCalculable" },
                      },
                    ],
                  },
                },
              }
            : {
                importerId: "csv",
                mappingId: "custom-synth-eu",
                mappingName: "Synthetic EU Broker",
                rowMode: "execution",
                sourceLabel: req.source.label,
                sourceSha256: srcShaClean,
                databaseStateFingerprint: dbFp0,
                decisionFingerprint: decClean,
                fileSizeBytes: 210,
                maxFileBytes: DEFAULT_MAX_CSV_BYTES,
                headers: [
                  "ExecRef",
                  "TradeDate",
                  "TradeTime",
                  "Symbol",
                  "Action",
                  "Qty",
                  "FillPrice",
                  "Comm",
                  "ExchFee",
                ],
                warnings: [],
                readyToImport: true,
                summary: {
                  totalDataRows: 3,
                  newRows: 2,
                  duplicateRows: 1,
                  partialDuplicateRows: 0,
                  invalidRows: 0,
                  needsUserInputRows: 0,
                  totalGeneratedExecutions: 3,
                  newExecutions: 2,
                  duplicateInDatabaseExecutions: 0,
                  duplicateInFileExecutions: 1,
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
                    duplicateInFileExecutions: 1,
                    contracts: ["SYN-IDX"],
                  },
                ],
                questions: [],
                rows: [
                  {
                    lineNumber: 2,
                    status: "new",
                    executions: [
                      {
                        sourceLineNumber: 2,
                        origin: "execution",
                        fillId: "EU-100",
                        orderId: null,
                        sequence: null,
                        timestampUtc: "2026-01-05T14:30:00Z",
                        accountId: "DEMO-A",
                        contract: "SYN-IDX",
                        side: "buy",
                        quantity: "2",
                        price: "4200",
                        commission: "1.3",
                        fee: "0.56",
                        duplicateStatus: { state: "new" },
                      },
                    ],
                    issues: [],
                    questionIds: [],
                  },
                  {
                    lineNumber: 3,
                    status: "duplicate",
                    executions: [
                      {
                        sourceLineNumber: 3,
                        origin: "execution",
                        fillId: "EU-100",
                        orderId: null,
                        sequence: null,
                        timestampUtc: "2026-01-05T14:30:00Z",
                        accountId: "DEMO-A",
                        contract: "SYN-IDX",
                        side: "buy",
                        quantity: "2",
                        price: "4200",
                        commission: "1.3",
                        fee: "0.56",
                        duplicateStatus: {
                          state: "duplicateInFile",
                          firstLineNumber: 2,
                        },
                      },
                    ],
                    issues: [],
                    questionIds: [],
                  },
                  {
                    lineNumber: 4,
                    status: "new",
                    executions: [
                      {
                        sourceLineNumber: 4,
                        origin: "execution",
                        fillId: "EU-101",
                        orderId: null,
                        sequence: null,
                        timestampUtc: "2026-01-05T14:35:00Z",
                        accountId: "DEMO-A",
                        contract: "SYN-IDX",
                        side: "sell",
                        quantity: "2",
                        price: "4204.5",
                        commission: "1.3",
                        fee: null,
                        duplicateStatus: { state: "new" },
                      },
                    ],
                    issues: [],
                    questionIds: [],
                  },
                ],
                candidateFills: [],
                simulation: {
                  state: "calculated",
                  affectedAccounts: ["DEMO-A"],
                  existingFillCount: 0,
                  newFillCount: 2,
                  output: {
                    positions: [],
                    trades: [IMPORTED_TRADE_DETAIL],
                    currencySummaries: [],
                    accountCurrencySummaries: [
                      {
                        accountId: "DEMO-A",
                        currency: "USD",
                        closedTradeCount: 1,
                        openTradeCount: 0,
                        missingCostTradeCount: 1,
                        realizedGrossPnl: "45",
                        realizedCommission: { state: "known", value: "2.6" },
                        realizedFee: { state: "unknown" },
                        realizedCost: { state: "unknown" },
                        realizedNetPnl: { state: "unknown" },
                        openCommission: { state: "known", value: "0" },
                        openFee: { state: "known", value: "0" },
                        openCost: { state: "known", value: "0" },
                        rCalculatedTradeCount: 0,
                        totalR: { state: "notCalculable" },
                      },
                    ],
                  },
                },
              };
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 3,
            data: result,
          });
        }
        if (cmd === "v1_confirm_csv_import") {
          confirmCalls += 1;
          const req = args?.request as CsvImportConfirmRequest;
          expect(req.expectation).toEqual({
            expectedDatabaseStateFingerprint: dbFp0,
            expectedSourceSha256: srcShaClean,
            expectedDecisionFingerprint: decClean,
          });
          const committedBatch: ImportBatchRecord = {
            batchId,
            importerId: "csv",
            mappingId: "custom-synth-eu",
            mappingName: "Synthetic EU Broker",
            rowMode: "execution",
            sourceLabel: req.source.label,
            sourceSha256: srcShaClean,
            fileSizeBytes: 210,
            totalDataRows: 3,
            importedExecutions: 2,
            duplicateInDatabaseExecutions: 0,
            duplicateInFileExecutions: 1,
            status: "committed",
            importedAtUtc: "2026-01-05T14:40:00Z",
            undoneAtUtc: null,
            accounts: [{ accountId: "DEMO-A", importedExecutions: 2 }],
          };
          batches = [committedBatch];
          tradesInDb = [IMPORTED_TRADE_DETAIL];
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 3,
            data: {
              status: "committed",
              batch: committedBatch,
              importedExecutions: 2,
              duplicateInDatabaseExecutions: 0,
              duplicateInFileExecutions: 1,
              affectedAccounts: ["DEMO-A"],
              calculation: {
                positions: [],
                trades: [IMPORTED_TRADE_DETAIL],
                currencySummaries: [],
                accountCurrencySummaries: [],
              },
              databaseStateFingerprint: dbFp1,
            },
          });
        }
        if (cmd === "v1_list_import_batches") {
          const includeUndone = Boolean(args?.includeUndone);
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 3,
            data: includeUndone
              ? batches
              : batches.filter((b) => b.status === "committed"),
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
        if (cmd === "v1_undo_import_batch") {
          expect(args).toEqual({ batchId, expectedWorkspaceEpoch: 1 });
          batches = batches.map((b) =>
            b.batchId === batchId
              ? {
                  ...b,
                  status: "undone" as const,
                  undoneAtUtc: "2026-01-05T14:45:00Z",
                }
              : b,
          );
          tradesInDb = [];
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 3,
            data: {
              batch: batches[0],
              removedExecutions: 2,
              affectedAccounts: ["DEMO-A"],
              calculation: {
                positions: [],
                trades: [],
                currencySummaries: [],
                accountCurrencySummaries: [],
              },
              databaseStateFingerprint: dbFp2,
            },
          });
        }
        if (cmd === "v1_query_trades") {
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 3,
            data: {
              items: tradesInDb.map(toTradeLogEntry),
              page: 1,
              pageSize: 25,
              totalItems: tradesInDb.length,
              totalPages: tradesInDb.length > 0 ? 1 : 0,
              hasPreviousPage: false,
              hasNextPage: false,
              accountIds: Array.from(
                new Set(tradesInDb.map((t) => t.accountId)),
              ),
              instruments: Array.from(
                new Set(tradesInDb.map((t) => t.contract)),
              ),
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
        if (cmd === "v1_get_trade_by_identity") {
          const expected = args?.expectedIdentity as TradeIdentity;
          const found = tradesInDb.find((t) =>
            tradeIdentitiesEqual(tradeIdentityFromTrade(t), expected),
          );
          if (!found) {
            return Promise.reject({
              apiVersion: IPC_API_VERSION,
              code: "TRADE_NOT_FOUND",
              message: "trade not found",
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
          const found = tradesInDb.find((t) =>
            tradeIdentitiesEqual(tradeIdentityFromTrade(t), expected),
          );
          if (!found) {
            return Promise.reject({
              apiVersion: IPC_API_VERSION,
              code: "TRADE_NOT_FOUND",
              message: "trade not found",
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
        if (cmd === "v1_recalculate_trades") {
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 3,
            data: {
              positions: [],
              trades: tradesInDb,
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

    // Startup auto-loads empty trade log, accounts, mappings, and import history.
    expect(
      await screen.findByText("No stored trades match the active filters."),
    ).toBeInTheDocument();

    const csvSection = document.getElementById("csv-import")!;
    const historySection = document.getElementById("import-batches")!;

    // 1. Select a synthetic CSV file with non-standard headers and semicolon delimiter.
    const dirtyFile = makeCsvFile(
      "synthetic-eu-with-errors.csv",
      "ExecRef;TradeDate;TradeTime;Symbol;Action;Qty;FillPrice;Comm;ExchFee\nEU-100;05.01.2026;14:30:00;SYN-IDX;BUY;2;4200,00;1,30;0,56\nEU-100;05.01.2026;14:30:00;SYN-IDX;BUY;2;4200,00;1,30;0,56\nEU-101;05.01.2026;14:35:00;SYN-IDX;SELL;2;4204,50;1,30;\nEU-BAD;05.01.2026;14:36:00;SYN-IDX;BUY;-1;4205,00;0,65;0,28\n",
    );
    await user.upload(within(csvSection).getByLabelText("CSV File"), dirtyFile);

    // Select Target Account DEMO-A.
    await user.selectOptions(
      within(csvSection).getByLabelText("Preview Default Account"),
      "DEMO-A",
    );

    // 2. Open Column Mapping Builder; delimiter hint appears -> switch delimiter & re-inspect.
    await user.click(
      within(csvSection).getByRole("button", {
        name: "Customize Column Mapping",
      }),
    );
    const mappingBuilder = within(csvSection).getByRole("region", {
      name: "Column mapping builder",
    });
    await user.click(
      await within(mappingBuilder).findByRole("button", {
        name: "Switch Delimiter & Re-Inspect",
      }),
    );

    // Sample rows table shows all 9 inspected columns.
    const sampleTable = await within(mappingBuilder).findByRole("table", {
      name: "CSV sample rows",
    });
    expect(within(sampleTable).getByText("ExecRef")).toBeInTheDocument();
    expect(within(sampleTable).getByText("FillPrice")).toBeInTheDocument();

    // Auto-match columns, customize Mapping ID/Name, unmap Account ID to use Target Account, and Save Mapping.
    await user.click(
      within(mappingBuilder).getByRole("button", {
        name: "Auto-Match Columns",
      }),
    );
    const idInput = within(mappingBuilder).getByLabelText("Mapping ID");
    fireEvent.change(idInput, { target: { value: "custom-synth-eu" } });
    const nameInput = within(mappingBuilder).getByLabelText("Mapping Name");
    fireEvent.change(nameInput, { target: { value: "Synthetic EU Broker" } });
    await user.selectOptions(
      within(mappingBuilder).getByLabelText("Column: Account ID"),
      "",
    );
    await user.selectOptions(
      within(mappingBuilder).getByLabelText("Decimal Separator"),
      ",",
    );

    await user.click(
      within(mappingBuilder).getByRole("button", { name: "Save Mapping" }),
    );

    expect(
      await screen.findByText(
        /Saved column mapping 'Synthetic EU Broker' \(custom-synth-eu\)/,
      ),
    ).toBeInTheDocument();
    expect(savedCustomProfile).not.toBeNull();
    const persistedProfile: CsvMappingProfile = savedCustomProfile!;
    expect(persistedProfile.mappingId).toBe("custom-synth-eu");
    expect(persistedProfile.csv.delimiter).toBe(";");
    expect(persistedProfile.numberFormat.decimalSeparator).toBe(",");
    if (persistedProfile.rowMode === "execution") {
      expect(persistedProfile.columns.accountId).toBeNull();
      expect(persistedProfile.columns.date).toEqual({ header: "TradeDate" });
      expect(persistedProfile.columns.time).toEqual({ header: "TradeTime" });
    }

    // 3. Preview CSV with errors & in-file duplicate -> Confirm is disabled; filter tabs work.
    await user.click(
      within(csvSection).getByRole("button", { name: "Preview CSV Import" }),
    );

    const previewRegion = await within(csvSection).findByRole("region", {
      name: "CSV import preview results",
    });
    expect(
      within(previewRegion).getByText(/Optional column 'orderId' was omitted/),
    ).toBeInTheDocument();
    expect(
      within(previewRegion).getByText("quantity must be greater than zero"),
    ).toBeInTheDocument();
    expect(
      within(previewRegion).getByText("Duplicate (line 2)"),
    ).toBeInTheDocument();
    expect(
      within(csvSection).getByRole("button", { name: "Confirm Import" }),
    ).toBeDisabled();

    // Filter to Errors tab, then discard unconfirmed preview.
    await user.click(within(previewRegion).getByRole("tab", { name: /^Errors/ }));
    expect(
      within(previewRegion).queryByRole("table", { name: "Preview executions" }),
    ).not.toBeInTheDocument();
    expect(
      within(previewRegion).getByRole("table", { name: "Preview invalid rows" }),
    ).toBeInTheDocument();

    // Discard unconfirmed preview -> zero confirm calls and database remains untouched.
    await user.click(
      within(csvSection).getByRole("button", { name: "Discard Preview" }),
    );
    expect(
      within(csvSection).queryByRole("region", {
        name: "CSV import preview results",
      }),
    ).not.toBeInTheDocument();
    expect(confirmCalls).toBe(0);
    expect(tradesInDb).toHaveLength(0);

    // 4. Select clean synthetic CSV, preview ready, and confirm import!
    const cleanFile = makeCsvFile(
      "synthetic-eu-clean.csv",
      "ExecRef;TradeDate;TradeTime;Symbol;Action;Qty;FillPrice;Comm;ExchFee\nEU-100;05.01.2026;14:30:00;SYN-IDX;BUY;2;4200,00;1,30;0,56\nEU-100;05.01.2026;14:30:00;SYN-IDX;BUY;2;4200,00;1,30;0,56\nEU-101;05.01.2026;14:35:00;SYN-IDX;SELL;2;4204,50;1,30;\n",
    );
    await user.upload(within(csvSection).getByLabelText("CSV File"), cleanFile);
    await user.click(
      within(csvSection).getByRole("button", { name: "Preview CSV Import" }),
    );

    const confirmBtn = await within(csvSection).findByRole("button", {
      name: "Confirm Import",
    });
    expect(confirmBtn).toBeEnabled();
    await user.click(confirmBtn);

    expect(
      await screen.findByText(/Import confirmed: batch imp-000001-aabbccddeeff/),
    ).toBeInTheDocument();
    expect(confirmCalls).toBe(1);

    // 5. Verify imported trade appears immediately in the Trade Log and opens in Trade Detail.
    const tradeLogSection = document.getElementById("trade-log")!;
    const tradeTable = await within(tradeLogSection).findByRole("table", {
      name: "Stored trades",
    });
    expect(within(tradeTable).getByText("DEMO-A")).toBeInTheDocument();
    expect(within(tradeTable).getByText("45 USD")).toBeInTheDocument();

    await user.click(
      within(tradeTable).getByRole("button", {
        name: "Inspect trade DEMO-A:SYN-IDX:1",
      }),
    );
    const detailSection = await screen.findByRole("region", {
      name: "Trade detail",
    });
    expect(within(detailSection).getByText("EU-100")).toBeInTheDocument();
    expect(within(detailSection).getByText("EU-101")).toBeInTheDocument();

    // 6. Undo the committed batch in Import History -> Trade Log empties & Trade Detail closes.
    expect(within(historySection).getByText(batchId)).toBeInTheDocument();
    expect(
      within(historySection).getByText("DEMO-A (2)"),
    ).toBeInTheDocument();

    await user.click(
      within(historySection).getByRole("button", { name: "Undo Import" }),
    );

    expect(
      await screen.findByText(/Undid batch imp-000001-aabbccddeeff/),
    ).toBeInTheDocument();
    expect(
      await within(tradeLogSection).findByText(
        "No stored trades match the active filters.",
      ),
    ).toBeInTheDocument();
    expect(
      screen.queryByRole("region", { name: "Trade detail" }),
    ).not.toBeInTheDocument();

    // Toggle "Show undone" to verify the undone audit record remains inspectable.
    await user.click(within(historySection).getByLabelText("Show undone"));
    expect(await within(historySection).findByText(batchId)).toBeInTheDocument();
    expect(within(historySection).getByText("undone")).toBeInTheDocument();
    expect(
      within(historySection).getByText(/Undone: 2026-01-05T14:45:00Z/),
    ).toBeInTheDocument();
  }, 15_000);

  it("rejects empty and oversized CSV files, discards stale inspection responses, and supports routing missing accounts to target account", async () => {
    let resolveFirstInspect: ((val: unknown) => void) | null = null;

    invokeMock.mockImplementation((cmd: string) => {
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
            instrumentCount: 1,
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
          data: [DEMO_ACCOUNTS[0]],
        });
      }
      if (cmd === "v1_inspect_csv_source") {
        return new Promise((resolve) => {
          resolveFirstInspect = resolve;
        });
      }
      if (cmd === "v1_preview_csv_import") {
        return Promise.resolve({
          apiVersion: IPC_API_VERSION,
          schemaVersion: 3,
          data: {
            importerId: "csv",
            mappingId: "generic-executions-iso",
            mappingName: "Generic Executions (ISO / Comma)",
            rowMode: "execution",
            sourceLabel: "external-account.csv",
            sourceSha256: "3".repeat(64),
            databaseStateFingerprint: "4".repeat(64),
            decisionFingerprint: "5".repeat(64),
            fileSizeBytes: 110,
            maxFileBytes: DEFAULT_MAX_CSV_BYTES,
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
            readyToImport: false,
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
              missingAccounts: ["EXT-99"],
              missingInstruments: [],
            },
            accountSummaries: [
              {
                accountId: "EXT-99",
                existsInDatabase: false,
                newExecutions: 1,
                duplicateInDatabaseExecutions: 0,
                duplicateInFileExecutions: 0,
                contracts: ["SYN-IDX"],
              },
            ],
            questions: [],
            rows: [],
            candidateFills: [],
            simulation: {
              state: "skipped",
              reason: "missing account",
              missingInstruments: [],
            },
          },
        });
      }
      return Promise.reject(new Error(`unexpected command ${cmd}`));
    });

    const user = userEvent.setup();
    render(<App />);

    // Load DEMO-A account first.
    await user.click(screen.getByRole("button", { name: "Check Rust Backend" }));
    await screen.findByText("Demo Primary", { exact: false });

    // Empty 0-byte CSV file reports [EMPTY_INPUT] immediately without calling IPC.
    const emptyFile = makeCsvFile("empty.csv", "");
    await user.upload(screen.getByLabelText("CSV File"), emptyFile);
    expect(await screen.findByRole("alert")).toHaveTextContent(
      "[EMPTY_INPUT] Selected CSV file is empty (0 bytes).",
    );

    // Oversized CSV file reports [FILE_TOO_LARGE] immediately without reading or invoking IPC.
    const oversized = new File(["x"], "huge.csv", { type: "text/csv" });
    Object.defineProperty(oversized, "size", {
      value: DEFAULT_MAX_CSV_BYTES + 1,
    });
    await user.upload(screen.getByLabelText("CSV File"), oversized);
    expect(await screen.findByRole("alert")).toHaveTextContent(
      "[FILE_TOO_LARGE]",
    );

    // Drop a synthetic CSV file, trigger inspection, then change CSV before inspection finishes.
    const droppedFile = makeCsvFile(
      "external-account.csv",
      "fill_id,timestamp,account_id,contract,side,quantity,price\nF-1,2026-01-05T14:30:00Z,EXT-99,SYN-IDX,buy,1,4200\n",
    );
    const dropzone = screen
      .getByText("Select or drop a synthetic CSV file")
      .closest(".csv-dropzone")!;
    fireEvent.drop(dropzone, { dataTransfer: { files: [droppedFile] } });
    await waitFor(() => {
      expect(
        (screen.getByLabelText("CSV Content") as HTMLTextAreaElement).value,
      ).toContain("EXT-99");
    });

    await user.click(
      screen.getByRole("button", { name: "Inspect CSV Columns" }),
    );
    expect(resolveFirstInspect).not.toBeNull();

    // Editing CSV content cancels the stale inspection response.
    await user.type(screen.getByLabelText("CSV Content"), "\n");
    resolveFirstInspect!({
      apiVersion: IPC_API_VERSION,
      schemaVersion: 3,
      data: {
        sourceLabel: "stale.csv",
        fileSizeBytes: 50,
        maxFileBytes: DEFAULT_MAX_CSV_BYTES,
        delimiter: ",",
        hasHeader: true,
        headerLineNumber: 1,
        headers: ["STALE_HEADER"],
        duplicateHeaders: [],
        columnCount: 1,
        sampleRows: [],
        sampleIssues: [],
        detectedDelimiterHint: null,
      },
    });
    await waitFor(() => {
      expect(screen.queryByText(/STALE_HEADER/)).not.toBeInTheDocument();
    });

    // Select target account DEMO-A, preview shows missing account EXT-99, then one-click
    // "Route All Rows to DEMO-A" unmaps accountId in the visual mapper!
    await user.selectOptions(
      screen.getByLabelText("Preview Default Account"),
      "DEMO-A",
    );
    await user.click(
      screen.getByRole("button", { name: "Preview CSV Import" }),
    );
    await user.click(
      await screen.findByRole("button", { name: "Route All Rows to DEMO-A" }),
    );

    const mappingJson = (
      screen.getByLabelText("Mapping JSON") as HTMLTextAreaElement
    ).value;
    const parsed = parseMappingProfileJson(mappingJson).profile!;
    expect(parsed.columns.accountId).toBeNull();
  });

  it("supports completed-trade visual mapping, headerless index mapping, and deleting saved custom mappings", async () => {
    let savedList: StoredImportMapping[] = [
      ...BUILTIN_MAPPINGS,
      {
        mappingId: "custom-completed-1",
        name: "Saved Completed Mapping",
        description: "Test custom mapping",
        sourceFormat: "csv",
        rowMode: "completedTrade",
        mappingSchemaVersion: 1,
        mappingJson: stringifyMappingProfile({
          ...createBuiltinStarterProfile("generic-completed-trades"),
          mappingId: "custom-completed-1",
          name: "Saved Completed Mapping",
        }),
        isBuiltIn: false,
        createdAtUtc: "2026-01-05T14:00:00Z",
        updatedAtUtc: "2026-01-05T14:00:00Z",
      },
    ];

    invokeMock.mockImplementation(
      (cmd: string, args?: Record<string, unknown>) => {
        if (cmd === "v1_list_import_mappings") {
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 3,
            data: [...savedList],
          });
        }
        if (cmd === "v1_delete_import_mapping") {
          const id = args?.mappingId as string;
          savedList = savedList.filter((m) => m.mappingId !== id);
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

    await user.click(screen.getByRole("button", { name: "Load Mappings" }));
    await user.selectOptions(
      screen.getByLabelText("Import Mapping"),
      "custom-completed-1",
    );

    // Open visual mapper for completed-trade mode, toggle separate commission and verify JSON before switching headerless.
    await user.click(
      screen.getByRole("button", { name: "Customize Column Mapping" }),
    );
    await user.click(screen.getByLabelText("Separate Entry/Exit Commission"));

    const splitCommParsed = parseMappingProfileJson(
      (screen.getByLabelText("Mapping JSON") as HTMLTextAreaElement).value,
    ).profile!;
    expect(splitCommParsed.rowMode).toBe("completedTrade");
    if (splitCommParsed.rowMode === "completedTrade") {
      expect(splitCommParsed.columns.commission).toBeNull();
      expect(splitCommParsed.columns.entryCommission).toEqual({
        header: "entry_commission",
      });
      expect(splitCommParsed.columns.exitCommission).toEqual({
        header: "exit_commission",
      });
    }

    // Switching to headerless mode converts required header refs to 0-based indices
    // and clears unknown optional header refs instead of guessing column numbers.
    await user.click(screen.getByLabelText("CSV has header row"));

    const updatedJson = (
      screen.getByLabelText("Mapping JSON") as HTMLTextAreaElement
    ).value;
    const parsed = parseMappingProfileJson(updatedJson).profile!;
    expect(parsed.rowMode).toBe("completedTrade");
    expect(parsed.csv.hasHeader).toBe(false);
    if (parsed.rowMode === "completedTrade") {
      expect(parsed.columns.commission).toBeNull();
      expect(parsed.columns.entryCommission).toBeNull();
      expect(parsed.columns.exitCommission).toBeNull();
      expect(parsed.columns.entryPrice).toEqual({ index: 7 });
      expect(parsed.columns.exitPrice).toEqual({ index: 8 });
    }

    // Delete the custom saved mapping.
    await user.click(
      screen.getByRole("button", { name: "Delete Saved Mapping" }),
    );
    expect(
      await screen.findByText(
        "Deleted saved column mapping 'custom-completed-1'.",
      ),
    ).toBeInTheDocument();
  });

  it("handles HTML5 drag-and-drop in Tauri desktop runtime with inline bytes inspection and blocks accidental drops outside dropzone", async () => {
    (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__ = {};
    const inspectedRequests: CsvInspectRequest[] = [];

    invokeMock.mockImplementation(
      (cmd: string, args?: Record<string, unknown>) => {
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
        if (cmd === "v1_list_accounts") {
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 3,
            data: [DEMO_ACCOUNTS[0]],
          });
        }
        if (cmd === "v1_list_instruments") {
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 3,
            data: DEMO_INSTRUMENTS,
          });
        }
        if (cmd === "v1_list_import_mappings") {
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 3,
            data: BUILTIN_MAPPINGS,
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
              items: [],
              page: 1,
              pageSize: 25,
              totalItems: 0,
              totalPages: 0,
              hasPreviousPage: false,
              hasNextPage: false,
              accountIds: [],
              instruments: [],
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
        if (cmd === "v1_inspect_csv_source") {
          const req = args?.request as CsvInspectRequest;
          inspectedRequests.push(req);
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 3,
            data: {
              sourceLabel: req.source.label,
              fileSizeBytes: 108,
              maxFileBytes: DEFAULT_MAX_CSV_BYTES,
              delimiter: ",",
              hasHeader: true,
              headerLineNumber: 1,
              headers: [
                "fill_id",
                "timestamp",
                "account_id",
                "contract",
                "side",
                "quantity",
                "price",
              ],
              duplicateHeaders: [],
              columnCount: 7,
              sampleRows: [
                {
                  lineNumber: 2,
                  values: [
                    "DROP-1",
                    "2026-01-05T14:30:00Z",
                    "DEMO-A",
                    "SYN-IDX",
                    "buy",
                    "1",
                    "4200",
                  ],
                },
              ],
              sampleIssues: [],
              detectedDelimiterHint: null,
            },
          });
        }
        return Promise.reject(new Error(`unexpected command ${cmd}`));
      },
    );

    render(<App />);
    await screen.findByText("No stored trades match the active filters.");

    // Dragging/dropping outside the CSV dropzone prevents default browser navigation without loading a file.
    const outsideDragOver = new Event("dragover", { cancelable: true });
    window.dispatchEvent(outsideDragOver);
    expect(outsideDragOver.defaultPrevented).toBe(true);

    // Dropping synthetic.csv on the dropzone loads it and triggers automatic column inspection via inlineBytes.
    const dropzone = screen
      .getByText("Select or drop a synthetic CSV file")
      .closest(".csv-dropzone")!;
    const dragOverDataTransfer = { dropEffect: "" };
    fireEvent.dragEnter(dropzone, { dataTransfer: dragOverDataTransfer });
    fireEvent.dragOver(dropzone, { dataTransfer: dragOverDataTransfer });
    expect(dragOverDataTransfer.dropEffect).toBe("copy");

    const droppedCsv =
      "fill_id,timestamp,account_id,contract,side,quantity,price\nDROP-1,2026-01-05T14:30:00Z,DEMO-A,SYN-IDX,buy,1,4200\n";
    const syntheticFile = makeCsvFile("synthetic.csv", droppedCsv);
    fireEvent.drop(dropzone, { dataTransfer: { files: [syntheticFile] } });

    await waitFor(() => {
      expect(inspectedRequests).toHaveLength(1);
    });
    expect(inspectedRequests[0].source.kind).toBe("inlineBytes");
    expect(inspectedRequests[0].source.label).toBe("synthetic.csv");
    expect(
      await screen.findByText(
        /Detected Columns \(7\): fill_id, timestamp, account_id, contract, side, quantity, price/,
      ),
    ).toBeInTheDocument();
  });

  it("preserves spaces, newlines, commas, and empty state while typing custom timestamp formats and token lists", async () => {
    const user = userEvent.setup();
    render(<App />);

    await user.click(
      screen.getByRole("button", { name: "Customize Column Mapping" }),
    );

    // Clear Timestamp Formats -> stays empty instead of snapping back to rfc3339.
    const tsTextarea = screen.getByLabelText(
      "Timestamp Formats",
    ) as HTMLTextAreaElement;
    await user.clear(tsTextarea);
    expect(tsTextarea.value).toBe("");

    // Type a format containing spaces and a second format separated by a newline.
    await user.type(tsTextarea, "%d-%m-%Y %H:%M:%S{enter}%d-%m-%Y %H:%M");
    expect(tsTextarea.value).toBe("%d-%m-%Y %H:%M:%S\n%d-%m-%Y %H:%M");

    // Append ",PURCHASE" to Buy Side Tokens and ",CHF" to Currency Symbols without commas disappearing.
    const buyTokensInput = screen.getByLabelText(
      "Buy Side Tokens",
    ) as HTMLInputElement;
    await user.click(buyTokensInput);
    await user.type(buyTokensInput, ",PURCHASE");
    expect(buyTokensInput.value).toBe("buy, b, bot, bought, long,PURCHASE");

    const currencyInput = screen.getByLabelText(
      "Currency Symbols",
    ) as HTMLInputElement;
    await user.type(currencyInput, "$, CHF");
    expect(currencyInput.value).toBe("$, CHF");

    // Blur normalizes tidy display and Mapping JSON reflects exact entered formats and tokens.
    await user.tab();
    expect(buyTokensInput.value).toBe("buy, b, bot, bought, long, PURCHASE");

    const parsed = parseMappingProfileJson(
      (screen.getByLabelText("Mapping JSON") as HTMLTextAreaElement).value,
    ).profile!;
    expect(parsed.timestamp.formats).toEqual([
      "%d-%m-%Y %H:%M:%S",
      "%d-%m-%Y %H:%M",
    ]);
    expect(parsed.numberFormat.currencySymbols).toEqual(["$", "CHF"]);
    expect(parsed.rowMode).toBe("execution");
    if (parsed.rowMode === "execution") {
      expect(parsed.sideValues.buy).toContain("PURCHASE");
    }

    // Applying a timestamp preset still updates the buffered textarea immediately.
    await user.selectOptions(
      screen.getByLabelText("Timestamp Format Preset"),
      "European (DD.MM.YYYY HH:MM:SS)",
    );
    expect(tsTextarea.value).toContain("%d.%m.%Y %H:%M:%S");
  });

  it("routes accounts starting from the mapping that produced the preview rather than an abandoned draft", async () => {
    invokeMock.mockImplementation((cmd: string) => {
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
            instrumentCount: 1,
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
          data: [DEMO_ACCOUNTS[0]],
        });
      }
      if (cmd === "v1_list_import_mappings") {
        return Promise.resolve({
          apiVersion: IPC_API_VERSION,
          schemaVersion: 3,
          data: BUILTIN_MAPPINGS,
        });
      }
      if (cmd === "v1_preview_csv_import") {
        return Promise.resolve({
          apiVersion: IPC_API_VERSION,
          schemaVersion: 3,
          data: {
            importerId: "csv",
            mappingId: "generic-executions-iso",
            mappingName: "Generic Executions (ISO / Comma)",
            rowMode: "execution",
            sourceLabel: "synthetic.csv",
            sourceSha256: "3".repeat(64),
            databaseStateFingerprint: "4".repeat(64),
            decisionFingerprint: "5".repeat(64),
            fileSizeBytes: 110,
            maxFileBytes: DEFAULT_MAX_CSV_BYTES,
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
            readyToImport: false,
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
              missingAccounts: ["EXT-99"],
              missingInstruments: [],
            },
            accountSummaries: [
              {
                accountId: "EXT-99",
                existsInDatabase: false,
                newExecutions: 1,
                duplicateInDatabaseExecutions: 0,
                duplicateInFileExecutions: 0,
                contracts: ["SYN-IDX"],
              },
            ],
            questions: [],
            rows: [],
            candidateFills: [],
            simulation: {
              state: "skipped",
              reason: "missing account",
              missingInstruments: [],
            },
          },
        });
      }
      return Promise.reject(new Error(`unexpected command ${cmd}`));
    });

    const user = userEvent.setup();
    render(<App />);

    const csvSection = document.getElementById("csv-import")!;
    await user.click(screen.getByRole("button", { name: "Check Rust Backend" }));
    await screen.findByText("Demo Primary", { exact: false });
    await user.click(
      within(csvSection).getByRole("button", { name: "Load Mappings" }),
    );

    // Customize the price column in the visual mapper, then close it WITHOUT saving.
    await user.click(
      within(csvSection).getByRole("button", {
        name: "Customize Column Mapping",
      }),
    );
    const priceInput = within(csvSection).getByLabelText("Column: Price");
    fireEvent.change(priceInput, { target: { value: "abandoned_price_col" } });
    await user.click(
      within(csvSection).getByRole("button", { name: "Close Column Mapper" }),
    );

    // Preview using the saved mapping (generic-executions-iso) with Target Account DEMO-A.
    await user.selectOptions(
      within(csvSection).getByLabelText("Preview Default Account"),
      "DEMO-A",
    );
    fireEvent.change(within(csvSection).getByLabelText("CSV Content"), {
      target: {
        value:
          "fill_id,timestamp,account_id,contract,side,quantity,price\nF-1,2026-01-05T14:30:00Z,EXT-99,SYN-IDX,buy,1,4200",
      },
    });
    await user.click(
      within(csvSection).getByRole("button", { name: "Preview CSV Import" }),
    );

    // Click Route All Rows to DEMO-A -> MUST start from generic-executions-iso,
    // unmapping ONLY accountId while keeping price = "price" (not abandoned_price_col).
    await user.click(
      await within(csvSection).findByRole("button", {
        name: "Route All Rows to DEMO-A",
      }),
    );
    const afterByIdRoute = parseMappingProfileJson(
      (
        within(csvSection).getByLabelText(
          "Mapping JSON",
        ) as HTMLTextAreaElement
      ).value,
    ).profile!;
    expect(afterByIdRoute.rowMode).toBe("execution");
    if (afterByIdRoute.rowMode === "execution") {
      expect(afterByIdRoute.columns.accountId).toBeNull();
      expect(afterByIdRoute.columns.price).toEqual({ header: "price" });
    }

    // Conversely, when previewing with an active inline mapping, routing preserves
    // the active inline mapping's custom price column and only clears accountId.
    const priceInputInline = within(csvSection).getByLabelText("Column: Price");
    fireEvent.change(priceInputInline, {
      target: { value: "custom_fill_price" },
    });
    const accountInputInline =
      within(csvSection).getByLabelText("Column: Account ID");
    fireEvent.change(accountInputInline, { target: { value: "account_id" } });
    await user.click(
      within(csvSection).getByRole("button", { name: "Preview CSV Import" }),
    );
    await user.click(
      await within(csvSection).findByRole("button", {
        name: "Route All Rows to DEMO-A",
      }),
    );

    const afterInlineRoute = parseMappingProfileJson(
      (
        within(csvSection).getByLabelText(
          "Mapping JSON",
        ) as HTMLTextAreaElement
      ).value,
    ).profile!;
    expect(afterInlineRoute.rowMode).toBe("execution");
    if (afterInlineRoute.rowMode === "execution") {
      expect(afterInlineRoute.columns.accountId).toBeNull();
      expect(afterInlineRoute.columns.price).toEqual({
        header: "custom_fill_price",
      });
    }
  });
});
