import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import App from "./App";
import {
  IPC_API_VERSION,
  MAX_SAFE_SEQUENCE,
  deleteTradeRisk,
  formatCents,
  formatDuplicateStatus,
  formatExecutionOrigin,
  formatIpcError,
  formatMonetaryAmount,
  formatRMultiple,
  recordFill,
  recordFills,
  setTradeRisk,
} from "./ipc";

const invokeMock = vi.fn();

vi.mock("@tauri-apps/api/core", () => ({
  invoke: (...args: unknown[]) => invokeMock(...args),
}));

describe("App", () => {
  beforeEach(() => {
    invokeMock.mockReset();
  });

  it("renders status, local SQLite journal info, and stored accounts over versioned IPC", async () => {
    invokeMock.mockImplementation((cmd: string) => {
      if (cmd === "get_app_status") {
        return Promise.resolve({
          appName: "FillJournal",
          appVersion: "0.1.0",
          ipcTransport: "tauri-ipc",
          ipcApiVersion: IPC_API_VERSION,
          schemaVersion: 1,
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
          schemaVersion: 1,
          data: {
            schemaVersion: 1,
            journalMode: "wal",
            foreignKeysEnabled: true,
            accountCount: 1,
            instrumentCount: 2,
            fillCount: 4,
            tradeCount: 2,
            openPositionCount: 0,
          },
        });
      }
      if (cmd === "v1_list_accounts") {
        return Promise.resolve({
          apiVersion: IPC_API_VERSION,
          schemaVersion: 1,
          data: [
            {
              accountId: "DEMO-A",
              displayName: "Demo Primary",
              accountKind: "demo",
              baseCurrency: "USD",
              broker: "Synthetic Broker",
              isArchived: false,
              notes: null,
              createdAtUtc: "2026-01-05T14:30:00Z",
              updatedAtUtc: "2026-01-05T14:30:00Z",
            },
          ],
        });
      }
      return Promise.reject(new Error(`unexpected command ${cmd}`));
    });

    const user = userEvent.setup();
    render(<App />);

    expect(
      screen.getByRole("heading", { name: "FillJournal" }),
    ).toBeInTheDocument();

    await user.click(
      screen.getByRole("button", { name: "Check Rust Backend" }),
    );

    await waitFor(() => {
      expect(invokeMock).toHaveBeenCalledWith("get_app_status");
      expect(invokeMock).toHaveBeenCalledWith("v1_get_journal_info");
      expect(invokeMock).toHaveBeenCalledWith("v1_list_accounts", {
        includeArchived: false,
      });
    });

    expect(await screen.findByText("tauri-ipc (API v1)")).toBeInTheDocument();
    expect(screen.getByText("v1 (WAL, FK ON)")).toBeInTheDocument();
    expect(screen.getByText("$119.25")).toBeInTheDocument();
    expect(screen.getByText("Demo Primary", { exact: false })).toBeInTheDocument();
  });

  it("creates, archives, deletes, and recalculates trades using Rust backend values verbatim", async () => {
    let archived = false;
    invokeMock.mockImplementation((cmd: string, args?: Record<string, unknown>) => {
      if (cmd === "v1_create_account") {
        return Promise.resolve({
          apiVersion: IPC_API_VERSION,
          schemaVersion: 1,
          data: {
            accountId: "DEMO-A",
            displayName: "Demo Primary",
            accountKind: "demo",
            baseCurrency: "USD",
            broker: null,
            isArchived: false,
            notes: null,
            createdAtUtc: "2026-01-05T14:30:00Z",
            updatedAtUtc: "2026-01-05T14:30:00Z",
          },
        });
      }
      if (cmd === "v1_set_account_archived") {
        archived = Boolean(args?.archived);
        return Promise.resolve({
          apiVersion: IPC_API_VERSION,
          schemaVersion: 1,
          data: {
            accountId: "DEMO-A",
            displayName: "Demo Primary",
            accountKind: "demo",
            baseCurrency: "USD",
            broker: null,
            isArchived: archived,
            notes: null,
            createdAtUtc: "2026-01-05T14:30:00Z",
            updatedAtUtc: "2026-01-05T14:30:00Z",
          },
        });
      }
      if (cmd === "v1_delete_account") {
        return Promise.resolve({
          apiVersion: IPC_API_VERSION,
          schemaVersion: 1,
          data: { deleted: true },
        });
      }
      if (cmd === "v1_get_journal_info") {
        return Promise.resolve({
          apiVersion: IPC_API_VERSION,
          schemaVersion: 1,
          data: {
            schemaVersion: 1,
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
      if (cmd === "v1_list_accounts") {
        const includeArchived = Boolean(args?.includeArchived);
        const list =
          archived && !includeArchived
            ? []
            : [
                {
                  accountId: "DEMO-A",
                  displayName: "Demo Primary",
                  accountKind: "demo",
                  baseCurrency: "USD",
                  broker: null,
                  isArchived: archived,
                  notes: null,
                  createdAtUtc: "2026-01-05T14:30:00Z",
                  updatedAtUtc: "2026-01-05T14:30:00Z",
                },
              ];
        return Promise.resolve({
          apiVersion: IPC_API_VERSION,
          schemaVersion: 1,
          data: list,
        });
      }
      if (cmd === "v1_recalculate_trades") {
        expect(args).toEqual({
          accountId: "DEMO-A",
          expectedWorkspaceEpoch: 1,
        });
        return Promise.resolve({
          apiVersion: IPC_API_VERSION,
          schemaVersion: 1,
          data: {
            positions: [],
            trades: [
              {
                tradeId: "6:DEMO-A:7:SYN-IDX#1",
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
                averageExitPrice: "4204",
                entryNotional: "42000",
                exitNotional: "42040",
                realizedGrossPnl: "40",
                realizedCommission: { state: "known", value: "2" },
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
                legs: [],
              },
            ],
            currencySummaries: [],
            accountCurrencySummaries: [
              {
                accountId: "DEMO-A",
                currency: "USD",
                closedTradeCount: 1,
                openTradeCount: 0,
                missingCostTradeCount: 1,
                realizedGrossPnl: "40",
                realizedCommission: { state: "known", value: "2" },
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
        });
      }
      return Promise.reject(new Error(`unexpected command ${cmd}`));
    });

    const user = userEvent.setup();
    render(<App />);

    await user.type(screen.getByLabelText("Account ID"), "DEMO-A");
    await user.type(screen.getByLabelText("Display Name"), "Demo Primary");
    await user.click(screen.getByRole("button", { name: "Add Account" }));

    await waitFor(() => {
      expect(invokeMock).toHaveBeenCalledWith("v1_create_account", {
        input: {
          accountId: "DEMO-A",
          displayName: "Demo Primary",
          accountKind: "demo",
          baseCurrency: "USD",
          broker: null,
        },
        expectedWorkspaceEpoch: 1,
      });
    });

    await user.selectOptions(
      screen.getByLabelText("Recalculate scope"),
      "DEMO-A",
    );
    await user.click(
      screen.getByRole("button", { name: "Recalculate Trades" }),
    );

    expect(await screen.findByText("SYN-IDX")).toBeInTheDocument();
    expect(screen.getByText("40 USD")).toBeInTheDocument();
    expect(screen.getByText("Unknown")).toBeInTheDocument();
    expect(screen.getByText("Not calculable")).toBeInTheDocument();

    // Archive, reveal archived accounts, and delete.
    await user.click(screen.getByRole("button", { name: "Archive" }));
    await waitFor(() => {
      expect(invokeMock).toHaveBeenCalledWith("v1_set_account_archived", {
        accountId: "DEMO-A",
        archived: true,
        expectedWorkspaceEpoch: 1,
      });
    });

    await user.click(screen.getByLabelText("Show archived"));
    await user.click(await screen.findByRole("button", { name: "Delete" }));
    await waitFor(() => {
      expect(invokeMock).toHaveBeenCalledWith("v1_delete_account", {
        accountId: "DEMO-A",
        expectedWorkspaceEpoch: 1,
      });
    });
  });

  it("displays a structured IPC error payload if an invocation rejects", async () => {
    invokeMock.mockRejectedValueOnce({
      apiVersion: IPC_API_VERSION,
      code: "UNSUPPORTED_NEWER_SCHEMA_VERSION",
      message: "database schema version 99 is newer than supported",
    });

    const user = userEvent.setup();
    render(<App />);

    await user.click(
      screen.getByRole("button", { name: "Check Rust Backend" }),
    );

    expect(await screen.findByRole("alert")).toHaveTextContent(
      "[UNSUPPORTED_NEWER_SCHEMA_VERSION] database schema version 99 is newer than supported",
    );
  });

  it("resets recalculation scope when archiving hides the selected account", async () => {
    let demoAArchived = false;
    invokeMock.mockImplementation(
      (cmd: string, args?: Record<string, unknown>) => {
        if (cmd === "get_app_status") {
          return Promise.resolve({
            appName: "FillJournal",
            appVersion: "0.1.0",
            ipcTransport: "tauri-ipc",
            ipcApiVersion: IPC_API_VERSION,
            schemaVersion: 1,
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
            schemaVersion: 1,
            data: {
              schemaVersion: 1,
              journalMode: "wal",
              foreignKeysEnabled: true,
              accountCount: 2,
              instrumentCount: 0,
              fillCount: 0,
              tradeCount: 0,
              openPositionCount: 0,
            },
          });
        }
        if (cmd === "v1_set_account_archived") {
          if (args?.accountId === "DEMO-A") {
            demoAArchived = Boolean(args.archived);
          }
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 1,
            data: {
              accountId: "DEMO-A",
              displayName: "Demo Primary",
              accountKind: "demo",
              baseCurrency: "USD",
              broker: null,
              isArchived: demoAArchived,
              notes: null,
              createdAtUtc: "2026-01-05T14:30:00Z",
              updatedAtUtc: "2026-01-05T14:30:00Z",
            },
          });
        }
        if (cmd === "v1_list_accounts") {
          const includeArchived = Boolean(args?.includeArchived);
          const all = [
            {
              accountId: "DEMO-A",
              displayName: "Demo Primary",
              accountKind: "demo",
              baseCurrency: "USD",
              broker: null,
              isArchived: demoAArchived,
              notes: null,
              createdAtUtc: "2026-01-05T14:30:00Z",
              updatedAtUtc: "2026-01-05T14:30:00Z",
            },
            {
              accountId: "DEMO-B",
              displayName: "Demo Secondary",
              accountKind: "demo",
              baseCurrency: "USD",
              broker: null,
              isArchived: false,
              notes: null,
              createdAtUtc: "2026-01-05T14:30:00Z",
              updatedAtUtc: "2026-01-05T14:30:00Z",
            },
          ];
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 1,
            data: includeArchived ? all : all.filter((a) => !a.isArchived),
          });
        }
        if (cmd === "v1_recalculate_trades") {
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 1,
            data: {
              positions: [],
              trades: [],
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

    await user.click(
      screen.getByRole("button", { name: "Check Rust Backend" }),
    );
    await screen.findByText("Demo Primary", { exact: false });

    const scopeSelect = screen.getByLabelText(
      "Recalculate scope",
    ) as HTMLSelectElement;
    await user.selectOptions(scopeSelect, "DEMO-A");
    expect(scopeSelect.value).toBe("DEMO-A");

    // Archive DEMO-A while archived accounts remain hidden.
    const archiveButtons = screen.getAllByRole("button", { name: "Archive" });
    await user.click(archiveButtons[0]);

    await waitFor(() => {
      expect(scopeSelect.value).toBe("");
    });

    await user.click(
      screen.getByRole("button", { name: "Recalculate Trades" }),
    );
    await waitFor(() => {
      expect(invokeMock).toHaveBeenCalledWith("v1_recalculate_trades", {
        accountId: null,
        expectedWorkspaceEpoch: 1,
      });
    });

    // Show archived, select archived DEMO-A, then hide archived again -> scope must reset to all.
    invokeMock.mockClear();
    const showArchivedCheckbox = screen.getByLabelText("Show archived");
    await user.click(showArchivedCheckbox);
    await screen.findByText("archived");
    await user.selectOptions(scopeSelect, "DEMO-A");
    expect(scopeSelect.value).toBe("DEMO-A");

    await user.click(showArchivedCheckbox);
    await waitFor(() => {
      expect(scopeSelect.value).toBe("");
    });
    await user.click(
      screen.getByRole("button", { name: "Recalculate Trades" }),
    );
    await waitFor(() => {
      expect(invokeMock).toHaveBeenCalledWith("v1_recalculate_trades", {
        accountId: null,
        expectedWorkspaceEpoch: 1,
      });
    });
  });
});

describe("IPC sequence validation", () => {
  beforeEach(() => {
    invokeMock.mockReset();
  });

  it("rejects execution sequences outside the JavaScript safe integer range before invoking", async () => {
    const baseFill = {
      fillId: "F-SEQ",
      timestampUtc: "2026-01-05T14:30:00Z",
      accountId: "DEMO-A",
      contract: "SYN-IDX",
      side: "buy" as const,
      quantity: "1",
      price: "100",
    };

    await expect(
      recordFill({ ...baseFill, sequence: MAX_SAFE_SEQUENCE + 1 }),
    ).rejects.toMatchObject({
      apiVersion: IPC_API_VERSION,
      code: "VALIDATION_ERROR",
    });
    await expect(
      recordFills([{ ...baseFill, sequence: MAX_SAFE_SEQUENCE + 2 }]),
    ).rejects.toMatchObject({
      apiVersion: IPC_API_VERSION,
      code: "VALIDATION_ERROR",
    });
    expect(invokeMock).not.toHaveBeenCalled();

    invokeMock.mockResolvedValueOnce({
      apiVersion: IPC_API_VERSION,
      schemaVersion: 1,
      data: {
        id: 1,
        ...baseFill,
        orderId: null,
        sequence: MAX_SAFE_SEQUENCE,
        commission: null,
        fee: null,
        createdAtUtc: "2026-01-05T14:30:00Z",
      },
    });
    const res = await recordFill({ ...baseFill, sequence: MAX_SAFE_SEQUENCE });
    expect(res.data.sequence).toBe(MAX_SAFE_SEQUENCE);
    expect(invokeMock).toHaveBeenCalledWith("v1_record_fill", {
      input: { ...baseFill, sequence: MAX_SAFE_SEQUENCE },
      expectedWorkspaceEpoch: 1,
    });
  });

  it("passes canonical trade identities when setting and deleting trade risks", async () => {
    const expectedIdentity = {
      accountId: "ACC-A",
      contract: "SYN-Y",
      openingFillId: "M-3",
      openingSide: "long" as const,
      openingRole: "open" as const,
      openingQuantity: "2",
      currency: "USD",
    };
    invokeMock.mockResolvedValueOnce({
      apiVersion: IPC_API_VERSION,
      schemaVersion: 3,
      data: {
        tradeId: "ACC-A:SYN-Y:1",
        accountId: expectedIdentity.accountId,
        contract: expectedIdentity.contract,
        openingFillId: expectedIdentity.openingFillId,
        tradeIdentity: expectedIdentity,
        currency: "USD",
        initialRisk: "4",
        updatedAtUtc: "2026-01-05T14:30:00Z",
      },
    });
    await setTradeRisk({ expectedIdentity, initialRisk: "4" });
    expect(invokeMock).toHaveBeenCalledWith("v1_set_trade_risk", {
      input: { expectedIdentity, initialRisk: "4" },
      expectedWorkspaceEpoch: 1,
    });

    invokeMock.mockResolvedValueOnce({
      apiVersion: IPC_API_VERSION,
      schemaVersion: 3,
      data: { deleted: true },
    });
    await deleteTradeRisk(expectedIdentity);
    expect(invokeMock).toHaveBeenCalledWith("v1_delete_trade_risk", {
      expectedIdentity,
      expectedWorkspaceEpoch: 1,
    });
  });
});

describe("IPC formatting helpers", () => {
  it("formats cents, monetary amounts, R-multiples, and structured errors without client arithmetic", () => {
    expect(formatCents(11925)).toBe("$119.25");
    expect(formatCents(0)).toBe("$0.00");
    expect(formatCents(-5250)).toBe("-$52.50");

    expect(formatMonetaryAmount({ state: "known", value: "7.6" }, "USD")).toBe(
      "7.6 USD",
    );
    expect(formatMonetaryAmount({ state: "unknown" }, "USD")).toBe("Unknown");

    expect(formatRMultiple({ state: "calculated", value: "2.5" })).toBe("2.5R");
    expect(formatRMultiple({ state: "notCalculable" })).toBe("Not calculable");
    expect(formatRMultiple({ state: "unknown" })).toBe("Unknown");

    expect(
      formatIpcError({
        apiVersion: 1,
        code: "DUPLICATE_ACCOUNT",
        message: "account already exists",
      }),
    ).toBe("[DUPLICATE_ACCOUNT] account already exists");

    expect(formatDuplicateStatus({ state: "new" })).toBe("New");
    expect(formatDuplicateStatus({ state: "existingInDatabase" })).toBe(
      "Duplicate (in database)",
    );
    expect(
      formatDuplicateStatus({ state: "duplicateInFile", firstLineNumber: 2 }),
    ).toBe("Duplicate (line 2)");

    expect(formatExecutionOrigin("execution")).toBe("Execution");
    expect(formatExecutionOrigin("tradeEntry")).toBe("Trade entry");
    expect(formatExecutionOrigin("tradeExit")).toBe("Trade exit");
  });
});

describe("CSV Import Preview UI", () => {
  beforeEach(() => {
    invokeMock.mockReset();
  });

  it("renders invalid line numbers, prompts for ambiguous DST transition, and re-runs read-only preview verbatim from Rust", async () => {
    let previewCalls = 0;

    invokeMock.mockImplementation(
      (cmd: string, args?: Record<string, unknown>) => {
        if (cmd === "v1_list_import_mappings") {
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 2,
            data: [
              {
                mappingId: "generic-executions-iso",
                name: "Generic Executions (ISO / Comma)",
                description: "Synthetic ISO mapping",
                sourceFormat: "csv",
                rowMode: "execution",
                mappingSchemaVersion: 1,
                mappingJson: '{"mappingId":"generic-executions-iso"}',
                isBuiltIn: true,
                createdAtUtc: null,
                updatedAtUtc: null,
              },
            ],
          });
        }
        if (cmd === "v1_preview_csv_import") {
          previewCalls += 1;
          const request = args?.request as {
            options?: { dstResolutions?: Record<string, string> };
          };
          if (previewCalls === 1) {
            return Promise.resolve({
              apiVersion: IPC_API_VERSION,
              schemaVersion: 2,
              data: {
                importerId: "csv",
                mappingId: "generic-executions-iso",
                mappingName: "Generic Executions (ISO / Comma)",
                rowMode: "execution",
                sourceLabel: "synthetic.csv",
                fileSizeBytes: 180,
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
                readyToImport: false,
                summary: {
                  totalDataRows: 2,
                  newRows: 0,
                  duplicateRows: 0,
                  partialDuplicateRows: 0,
                  invalidRows: 1,
                  needsUserInputRows: 1,
                  totalGeneratedExecutions: 0,
                  newExecutions: 0,
                  duplicateInDatabaseExecutions: 0,
                  duplicateInFileExecutions: 0,
                  pendingQuestionCount: 1,
                  missingAccounts: [],
                  missingInstruments: [],
                },
                accountSummaries: [],
                questions: [
                  {
                    kind: "ambiguousDstTransition",
                    questionId: "dst-fold:line-2:timestamp",
                    lineNumber: 2,
                    field: "timestamp",
                    timezone: "America/New_York",
                    rawValue: "2026-11-01 01:30:00",
                    prompt:
                      "Line 2 (timestamp): local time '2026-11-01 01:30:00' in 'America/New_York' occurred twice during a daylight-saving fall-back transition.",
                    options: [
                      {
                        choice: "earlier",
                        label:
                          "Earlier occurrence (EDT -04:00 -> 2026-11-01T05:30:00Z)",
                        offset: "-04:00",
                        abbreviation: "EDT",
                        timestampUtc: "2026-11-01T05:30:00Z",
                      },
                      {
                        choice: "later",
                        label:
                          "Later occurrence (EST -05:00 -> 2026-11-01T06:30:00Z)",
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
                    status: "needsUserInput",
                    executions: [],
                    issues: [],
                    questionIds: ["dst-fold:line-2:timestamp"],
                  },
                  {
                    lineNumber: 3,
                    status: "invalid",
                    executions: [],
                    issues: [
                      {
                        lineNumber: 3,
                        field: "price",
                        rawValue: "not-a-number",
                        message: "invalid decimal 'not-a-number'",
                      },
                    ],
                    questionIds: [],
                  },
                ],
                candidateFills: [],
                simulation: {
                  state: "skipped",
                  reason: "no new candidate executions to simulate",
                  missingInstruments: [],
                },
              },
            });
          }

          expect(request.options?.dstResolutions).toEqual({
            "dst-fold:line-2:timestamp": "later",
          });
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 2,
            data: {
              importerId: "csv",
              mappingId: "generic-executions-iso",
              mappingName: "Generic Executions (ISO / Comma)",
              rowMode: "execution",
              sourceLabel: "synthetic.csv",
              fileSizeBytes: 180,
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
              readyToImport: false,
              summary: {
                totalDataRows: 2,
                newRows: 1,
                duplicateRows: 0,
                partialDuplicateRows: 0,
                invalidRows: 1,
                needsUserInputRows: 0,
                totalGeneratedExecutions: 1,
                newExecutions: 1,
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
                  newExecutions: 1,
                  duplicateInDatabaseExecutions: 0,
                  duplicateInFileExecutions: 0,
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
                      fillId: "F-DST-1",
                      orderId: null,
                      sequence: null,
                      timestampUtc: "2026-11-01T06:30:00Z",
                      accountId: "DEMO-A",
                      contract: "SYN-IDX",
                      side: "buy",
                      quantity: "2",
                      price: "4200.25",
                      commission: "1.30",
                      fee: null,
                      duplicateStatus: { state: "new" },
                    },
                  ],
                  issues: [],
                  questionIds: [],
                },
                {
                  lineNumber: 3,
                  status: "invalid",
                  executions: [],
                  issues: [
                    {
                      lineNumber: 3,
                      field: "price",
                      rawValue: "not-a-number",
                      message: "invalid decimal 'not-a-number'",
                    },
                  ],
                  questionIds: [],
                },
              ],
              candidateFills: [],
              simulation: {
                state: "skipped",
                reason: "no new candidate executions to simulate",
                missingInstruments: [],
              },
            },
          });
        }
        return Promise.reject(new Error(`unexpected command ${cmd}`));
      },
    );

    const user = userEvent.setup();
    render(<App />);

    await user.click(screen.getByRole("button", { name: "Load Mappings" }));
    await waitFor(() => {
      expect(invokeMock).toHaveBeenCalledWith("v1_list_import_mappings");
    });

    await user.type(
      screen.getByLabelText("CSV Content"),
      "fill_id,timestamp,account_id,contract,side,quantity,price",
    );
    await user.click(
      screen.getByRole("button", { name: "Preview CSV Import" }),
    );

    expect(
      await screen.findByText("User Confirmation Required (Timezone / DST)"),
    ).toBeInTheDocument();
    expect(screen.getByText("Line 3")).toBeInTheDocument();
    expect(
      screen.getByText("invalid decimal 'not-a-number'"),
    ).toBeInTheDocument();

    await user.selectOptions(
      screen.getByLabelText("Resolve DST line 2"),
      "later",
    );
    await user.click(
      screen.getByRole("button", { name: "Apply Answers & Re-Preview" }),
    );

    expect(
      await screen.findByText("2026-11-01T06:30:00Z"),
    ).toBeInTheDocument();
    expect(screen.getByText("F-DST-1")).toBeInTheDocument();
    expect(screen.getByText("Unknown")).toBeInTheDocument();
    expect(previewCalls).toBe(2);
    // Ensure preview never invokes any write commands on fills.
    expect(invokeMock).not.toHaveBeenCalledWith(
      "v1_record_fill",
      expect.anything(),
    );
    expect(invokeMock).not.toHaveBeenCalledWith(
      "v1_record_fills",
      expect.anything(),
    );
  });

  it("clears previous timezone answers when CSV content changes so subsequent naive CSV re-prompts", async () => {
    const receivedTimezones: (string | null | undefined)[] = [];

    invokeMock.mockImplementation(
      (cmd: string, args?: Record<string, unknown>) => {
        if (cmd === "v1_preview_csv_import") {
          const request = args?.request as {
            options?: { timezoneOverride?: string | null };
          };
          const tz = request.options?.timezoneOverride ?? null;
          receivedTimezones.push(tz);

          if (!tz) {
            return Promise.resolve({
              apiVersion: IPC_API_VERSION,
              schemaVersion: 2,
              data: {
                importerId: "csv",
                mappingId: "generic-executions-iso",
                mappingName: "Generic Executions (ISO / Comma)",
                rowMode: "execution",
                sourceLabel: "synthetic.csv",
                fileSizeBytes: 90,
                maxFileBytes: 10485760,
                headers: [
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
                  newRows: 0,
                  duplicateRows: 0,
                  partialDuplicateRows: 0,
                  invalidRows: 0,
                  needsUserInputRows: 1,
                  totalGeneratedExecutions: 0,
                  newExecutions: 0,
                  duplicateInDatabaseExecutions: 0,
                  duplicateInFileExecutions: 0,
                  pendingQuestionCount: 1,
                  missingAccounts: [],
                  missingInstruments: [],
                },
                accountSummaries: [],
                questions: [
                  {
                    kind: "missingTimezone",
                    questionId: "timezone:missing",
                    affectedLineNumbers: [2],
                    sampleValues: ["2026-01-05 12:00:00"],
                    prompt: "CSV contains naive timestamps without a timezone offset.",
                    suggestedTimezones: [
                      { value: "UTC", label: "UTC (+00:00)" },
                      {
                        value: "America/New_York",
                        label: "America/New_York (US Eastern)",
                      },
                      {
                        value: "Europe/Helsinki",
                        label: "Europe/Helsinki (Eastern European)",
                      },
                    ],
                  },
                ],
                rows: [
                  {
                    lineNumber: 2,
                    status: "needsUserInput",
                    executions: [],
                    issues: [],
                    questionIds: ["timezone:missing"],
                  },
                ],
                candidateFills: [],
                simulation: {
                  state: "skipped",
                  reason: "no new candidate executions to simulate",
                  missingInstruments: [],
                },
              },
            });
          }

          const resolvedUtc =
            tz === "America/New_York"
              ? "2026-01-05T17:00:00Z"
              : "2026-01-05T10:00:00Z";
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 2,
            data: {
              importerId: "csv",
              mappingId: "generic-executions-iso",
              mappingName: "Generic Executions (ISO / Comma)",
              rowMode: "execution",
              sourceLabel: "synthetic.csv",
              fileSizeBytes: 90,
              maxFileBytes: 10485760,
              headers: [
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
              rows: [
                {
                  lineNumber: 2,
                  status: "new",
                  executions: [
                    {
                      sourceLineNumber: 2,
                      origin: "execution",
                      fillId: "F-TZ",
                      orderId: null,
                      sequence: null,
                      timestampUtc: resolvedUtc,
                      accountId: "DEMO-A",
                      contract: "SYN-IDX",
                      side: "buy",
                      quantity: "1",
                      price: "100",
                      commission: null,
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
                state: "skipped",
                reason: "disabled",
                missingInstruments: [],
              },
            },
          });
        }
        return Promise.reject(new Error(`unexpected command ${cmd}`));
      },
    );

    const user = userEvent.setup();
    render(<App />);

    const csvTextarea = screen.getByLabelText("CSV Content");
    await user.type(
      csvTextarea,
      "timestamp,account_id,contract,side,quantity,price\n2026-01-05 12:00:00,DEMO-A,SYN-IDX,buy,1,100",
    );
    await user.click(
      screen.getByRole("button", { name: "Preview CSV Import" }),
    );

    await screen.findByLabelText("Missing timezone selection");
    await user.selectOptions(
      screen.getByLabelText("Missing timezone selection"),
      "America/New_York",
    );
    await user.click(
      screen.getByRole("button", { name: "Apply Answers & Re-Preview" }),
    );
    expect(await screen.findByText("2026-01-05T17:00:00Z")).toBeInTheDocument();

    // Replace CSV content -> previous timezone answer MUST be cleared so the new CSV prompts again!
    await user.clear(csvTextarea);
    await user.type(
      csvTextarea,
      "timestamp,account_id,contract,side,quantity,price\n2026-01-05 12:00:00,DEMO-B,SYN-IDX,sell,1,101",
    );
    expect(screen.queryByText("2026-01-05T17:00:00Z")).not.toBeInTheDocument();

    await user.click(
      screen.getByRole("button", { name: "Preview CSV Import" }),
    );
    await screen.findByLabelText("Missing timezone selection");
    await user.selectOptions(
      screen.getByLabelText("Missing timezone selection"),
      "Europe/Helsinki",
    );
    await user.click(
      screen.getByRole("button", { name: "Apply Answers & Re-Preview" }),
    );

    expect(await screen.findByText("2026-01-05T10:00:00Z")).toBeInTheDocument();
    expect(receivedTimezones).toEqual([
      null,
      "America/New_York",
      null,
      "Europe/Helsinki",
    ]);
  });

  it("allows custom IANA timezone or numeric UTC offset entry such as Asia/Kolkata or +05:30", async () => {
    const receivedTimezones: (string | null)[] = [];

    invokeMock.mockImplementation(
      (cmd: string, args?: Record<string, unknown>) => {
        if (cmd === "v1_preview_csv_import") {
          const request = args?.request as {
            options?: { timezoneOverride?: string | null };
          };
          const tz = request.options?.timezoneOverride ?? null;
          receivedTimezones.push(tz);

          if (!tz) {
            return Promise.resolve({
              apiVersion: IPC_API_VERSION,
              schemaVersion: 2,
              data: {
                importerId: "csv",
                mappingId: "generic-executions-iso",
                mappingName: "Generic Executions (ISO / Comma)",
                rowMode: "execution",
                sourceLabel: "synthetic.csv",
                fileSizeBytes: 85,
                maxFileBytes: 10485760,
                headers: [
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
                  newRows: 0,
                  duplicateRows: 0,
                  partialDuplicateRows: 0,
                  invalidRows: 0,
                  needsUserInputRows: 1,
                  totalGeneratedExecutions: 0,
                  newExecutions: 0,
                  duplicateInDatabaseExecutions: 0,
                  duplicateInFileExecutions: 0,
                  pendingQuestionCount: 1,
                  missingAccounts: [],
                  missingInstruments: [],
                },
                accountSummaries: [],
                questions: [
                  {
                    kind: "missingTimezone",
                    questionId: "timezone:missing",
                    affectedLineNumbers: [2],
                    sampleValues: ["2026-01-05 09:30:00"],
                    prompt: "Enter any IANA timezone or UTC offset.",
                    suggestedTimezones: [
                      { value: "UTC", label: "UTC (+00:00)" },
                    ],
                  },
                ],
                rows: [
                  {
                    lineNumber: 2,
                    status: "needsUserInput",
                    executions: [],
                    issues: [],
                    questionIds: ["timezone:missing"],
                  },
                ],
                candidateFills: [],
                simulation: {
                  state: "skipped",
                  reason: "no fills",
                  missingInstruments: [],
                },
              },
            });
          }

          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 2,
            data: {
              importerId: "csv",
              mappingId: "generic-executions-iso",
              mappingName: "Generic Executions (ISO / Comma)",
              rowMode: "execution",
              sourceLabel: "synthetic.csv",
              fileSizeBytes: 85,
              maxFileBytes: 10485760,
              headers: [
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
              rows: [
                {
                  lineNumber: 2,
                  status: "new",
                  executions: [
                    {
                      sourceLineNumber: 2,
                      origin: "execution",
                      fillId: "F-IST",
                      orderId: null,
                      sequence: null,
                      timestampUtc: "2026-01-05T04:00:00Z",
                      accountId: "DEMO-A",
                      contract: "SYN-IDX",
                      side: "buy",
                      quantity: "1",
                      price: "100",
                      commission: null,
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
                state: "skipped",
                reason: "disabled",
                missingInstruments: [],
              },
            },
          });
        }
        return Promise.reject(new Error(`unexpected command ${cmd}`));
      },
    );

    const user = userEvent.setup();
    render(<App />);

    await user.type(
      screen.getByLabelText("CSV Content"),
      "timestamp,account_id,contract,side,quantity,price\n2026-01-05 09:30:00,DEMO-A,SYN-IDX,buy,1,100",
    );
    await user.click(
      screen.getByRole("button", { name: "Preview CSV Import" }),
    );

    const customTzInput = await screen.findByLabelText(
      "Custom timezone or UTC offset",
    );
    await user.type(customTzInput, "Asia/Kolkata");
    await user.click(
      screen.getByRole("button", { name: "Apply Answers & Re-Preview" }),
    );

    expect(await screen.findByText("2026-01-05T04:00:00Z")).toBeInTheDocument();

    // Also verify entering a numeric UTC offset (+05:30) directly.
    const csvTextarea = screen.getByLabelText("CSV Content");
    await user.clear(csvTextarea);
    await user.type(
      csvTextarea,
      "timestamp,account_id,contract,side,quantity,price\n2026-01-05 09:30:00,DEMO-A,SYN-IDX,buy,1,100",
    );
    await user.click(
      screen.getByRole("button", { name: "Preview CSV Import" }),
    );
    const customOffsetInput = await screen.findByLabelText(
      "Custom timezone or UTC offset",
    );
    await user.type(customOffsetInput, "+05:30");
    await user.click(
      screen.getByRole("button", { name: "Apply Answers & Re-Preview" }),
    );
    expect(await screen.findByText("2026-01-05T04:00:00Z")).toBeInTheDocument();
    expect(receivedTimezones).toEqual([null, "Asia/Kolkata", null, "+05:30"]);
  });

  it("invalidates stale preview results when default account or mapping selection changes", async () => {
    invokeMock.mockImplementation(
      (cmd: string, args?: Record<string, unknown>) => {
        if (cmd === "get_app_status") {
          return Promise.resolve({
            appName: "FillJournal",
            appVersion: "0.1.0",
            ipcTransport: "tauri-ipc",
            ipcApiVersion: IPC_API_VERSION,
            schemaVersion: 2,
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
            schemaVersion: 2,
            data: {
              schemaVersion: 2,
              journalMode: "wal",
              foreignKeysEnabled: true,
              accountCount: 2,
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
            schemaVersion: 2,
            data: [
              {
                accountId: "DEMO-A",
                displayName: "Demo Primary",
                accountKind: "demo",
                baseCurrency: "USD",
                broker: null,
                isArchived: false,
                notes: null,
                createdAtUtc: "2026-01-05T14:30:00Z",
                updatedAtUtc: "2026-01-05T14:30:00Z",
              },
              {
                accountId: "DEMO-B",
                displayName: "Demo Secondary",
                accountKind: "paper",
                baseCurrency: "USD",
                broker: null,
                isArchived: false,
                notes: null,
                createdAtUtc: "2026-01-05T14:30:00Z",
                updatedAtUtc: "2026-01-05T14:30:00Z",
              },
            ],
          });
        }
        if (cmd === "v1_preview_csv_import") {
          const request = args?.request as {
            options?: { defaultAccountId?: string | null };
          };
          const acc = request.options?.defaultAccountId ?? "DEMO-A";
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 2,
            data: {
              importerId: "csv",
              mappingId: "generic-executions-iso",
              mappingName: "Generic Executions (ISO / Comma)",
              rowMode: "execution",
              sourceLabel: "synthetic.csv",
              fileSizeBytes: 80,
              maxFileBytes: 10485760,
              headers: ["timestamp", "contract", "side", "quantity", "price"],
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
              accountSummaries: [
                {
                  accountId: acc,
                  existsInDatabase: true,
                  newExecutions: 1,
                  duplicateInDatabaseExecutions: 0,
                  duplicateInFileExecutions: 0,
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
                      fillId: `F-${acc}`,
                      orderId: null,
                      sequence: null,
                      timestampUtc: "2026-01-05T12:00:00Z",
                      accountId: acc,
                      contract: "SYN-IDX",
                      side: "buy",
                      quantity: "1",
                      price: "100",
                      commission: null,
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
                state: "skipped",
                reason: "disabled",
                missingInstruments: [],
              },
            },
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
    await screen.findByText("Demo Secondary", { exact: false });

    await user.selectOptions(
      screen.getByLabelText("Preview Default Account"),
      "DEMO-A",
    );
    await user.type(
      screen.getByLabelText("CSV Content"),
      "timestamp,contract,side,quantity,price\n2026-01-05T12:00:00Z,SYN-IDX,buy,1,100",
    );
    await user.click(
      screen.getByRole("button", { name: "Preview CSV Import" }),
    );
    expect(await screen.findByText("F-DEMO-A")).toBeInTheDocument();

    // Switching default account to DEMO-B immediately clears stale DEMO-A preview results.
    await user.selectOptions(
      screen.getByLabelText("Preview Default Account"),
      "DEMO-B",
    );
    expect(screen.queryByText("F-DEMO-A")).not.toBeInTheDocument();
    expect(
      screen.queryByText("Ready (read-only preview)"),
    ).not.toBeInTheDocument();

    // Re-previewing for DEMO-B displays DEMO-B; changing mapping clears it again.
    await user.click(
      screen.getByRole("button", { name: "Preview CSV Import" }),
    );
    expect(await screen.findByText("F-DEMO-B")).toBeInTheDocument();

    await user.selectOptions(
      screen.getByLabelText("Import Mapping"),
      "generic-executions-eu",
    );
    expect(screen.queryByText("F-DEMO-B")).not.toBeInTheDocument();
  });

  it("discards obsolete in-flight preview response when default account or input changes before completion", async () => {
    let resolveDelayedPreview: ((value: unknown) => void) | null = null;

    invokeMock.mockImplementation((cmd: string) => {
      if (cmd === "get_app_status") {
        return Promise.resolve({
          appName: "FillJournal",
          appVersion: "0.1.0",
          ipcTransport: "tauri-ipc",
          ipcApiVersion: IPC_API_VERSION,
          schemaVersion: 2,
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
          schemaVersion: 2,
          data: {
            schemaVersion: 2,
            journalMode: "wal",
            foreignKeysEnabled: true,
            accountCount: 2,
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
          schemaVersion: 2,
          data: [
            {
              accountId: "DEMO-A",
              displayName: "Demo Primary",
              accountKind: "demo",
              baseCurrency: "USD",
              broker: null,
              isArchived: false,
              notes: null,
              createdAtUtc: "2026-01-05T14:30:00Z",
              updatedAtUtc: "2026-01-05T14:30:00Z",
            },
            {
              accountId: "DEMO-B",
              displayName: "Demo Secondary",
              accountKind: "paper",
              baseCurrency: "USD",
              broker: null,
              isArchived: false,
              notes: null,
              createdAtUtc: "2026-01-05T14:30:00Z",
              updatedAtUtc: "2026-01-05T14:30:00Z",
            },
          ],
        });
      }
      if (cmd === "v1_preview_csv_import") {
        return new Promise((resolve) => {
          resolveDelayedPreview = resolve;
        });
      }
      return Promise.reject(new Error(`unexpected command ${cmd}`));
    });

    const user = userEvent.setup();
    render(<App />);

    await user.click(
      screen.getByRole("button", { name: "Check Rust Backend" }),
    );
    await screen.findByText("Demo Secondary", { exact: false });

    const defaultAccountSelect = screen.getByLabelText(
      "Preview Default Account",
    ) as HTMLSelectElement;
    await user.selectOptions(defaultAccountSelect, "DEMO-A");
    await user.type(
      screen.getByLabelText("CSV Content"),
      "timestamp,contract,side,quantity,price\n2026-01-05T12:00:00Z,SYN-IDX,buy,1,100",
    );

    // Start preview for DEMO-A (stays in flight until manually resolved).
    await user.click(
      screen.getByRole("button", { name: "Preview CSV Import" }),
    );
    expect(resolveDelayedPreview).not.toBeNull();

    // Before DEMO-A's preview resolves, switch to DEMO-B.
    await user.selectOptions(defaultAccountSelect, "DEMO-B");
    expect(defaultAccountSelect.value).toBe("DEMO-B");

    // Now resolve the obsolete DEMO-A preview response.
    resolveDelayedPreview!({
      apiVersion: IPC_API_VERSION,
      schemaVersion: 2,
      data: {
        importerId: "csv",
        mappingId: "generic-executions-iso",
        mappingName: "Generic Executions (ISO / Comma)",
        rowMode: "execution",
        sourceLabel: "synthetic.csv",
        fileSizeBytes: 80,
        maxFileBytes: 10485760,
        headers: ["timestamp", "contract", "side", "quantity", "price"],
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
        accountSummaries: [
          {
            accountId: "DEMO-A",
            existsInDatabase: true,
            newExecutions: 1,
            duplicateInDatabaseExecutions: 0,
            duplicateInFileExecutions: 0,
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
                fillId: "F-STALE-DEMO-A",
                orderId: null,
                sequence: null,
                timestampUtc: "2026-01-05T12:00:00Z",
                accountId: "DEMO-A",
                contract: "SYN-IDX",
                side: "buy",
                quantity: "1",
                price: "100",
                commission: null,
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
          state: "skipped",
          reason: "disabled",
          missingInstruments: [],
        },
      },
    });

    // Flush microtasks and confirm the obsolete DEMO-A response was discarded.
    await new Promise((resolve) => setTimeout(resolve, 20));
    expect(defaultAccountSelect.value).toBe("DEMO-B");
    expect(screen.queryByText("F-STALE-DEMO-A")).not.toBeInTheDocument();
    expect(
      screen.queryByText("Ready (read-only preview)"),
    ).not.toBeInTheDocument();
  });

  it("loads newly selected CSV under the new mapping when mapping changes before file loading resolves", async () => {
    const previewRequests: Array<{
      kind: string;
      decodedContent: string;
      label: string;
      mappingId?: string;
    }> = [];

    invokeMock.mockImplementation(
      (cmd: string, args?: Record<string, unknown>) => {
        if (cmd === "v1_preview_csv_import") {
          const req = args?.request as {
            source:
              | { kind: "inlineText"; label: string; content: string }
              | { kind: "inlineBytes"; label: string; bytesBase64: string };
            mapping: { kind: string; mappingId?: string };
          };
          const decodedContent =
            req.source.kind === "inlineBytes"
              ? new TextDecoder("utf-8", { fatal: true }).decode(
                  Uint8Array.from(atob(req.source.bytesBase64), (c) =>
                    c.charCodeAt(0),
                  ),
                )
              : req.source.content;
          previewRequests.push({
            kind: req.source.kind,
            decodedContent,
            label: req.source.label,
            mappingId: req.mapping.mappingId,
          });
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 2,
            data: {
              importerId: "csv",
              mappingId: req.mapping.mappingId ?? "generic-executions-eu",
              mappingName: "Generic Executions (EU / Semicolon)",
              rowMode: "execution",
              sourceLabel: req.source.label,
              fileSizeBytes: decodedContent.length,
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
              rows: [
                {
                  lineNumber: 2,
                  status: "new",
                  executions: [
                    {
                      sourceLineNumber: 2,
                      origin: "execution",
                      fillId: "EU-SECOND-FILE",
                      orderId: null,
                      sequence: null,
                      timestampUtc: "2026-01-05T14:30:00Z",
                      accountId: "DEMO-A",
                      contract: "SYN-IDX",
                      side: "buy",
                      quantity: "2.5",
                      price: "4200.25",
                      commission: null,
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
                state: "skipped",
                reason: "disabled",
                missingInstruments: [],
              },
            },
          });
        }
        return Promise.reject(new Error(`unexpected command ${cmd}`));
      },
    );

    const user = userEvent.setup();
    render(<App />);

    // Seed existing CSV #1 content in the textarea.
    const csvTextarea = screen.getByLabelText(
      "CSV Content",
    ) as HTMLTextAreaElement;
    await user.type(
      csvTextarea,
      "fill_id,timestamp,account_id,contract,side,quantity,price\nFIRST-CSV,2026-01-01T10:00:00Z,DEMO-A,SYN-IDX,buy,1,100",
    );

    // Prepare a second CSV file whose arrayBuffer() promise resolves asynchronously.
    let resolveSecondFileBuffer: ((value: ArrayBuffer) => void) | null = null;
    const secondCsvContent =
      "fill_id;timestamp;account_id;contract;side;quantity;price\nEU-SECOND-FILE;05.01.2026 16:30:00;DEMO-A;SYN-IDX;buy;2,5;4200,25";
    const secondFileBytes = new TextEncoder().encode(secondCsvContent);
    const secondFile = new File([secondFileBytes], "second-eu.csv", {
      type: "text/csv",
    });
    Object.defineProperty(secondFile, "arrayBuffer", {
      value: () =>
        new Promise<ArrayBuffer>((resolve) => {
          resolveSecondFileBuffer = resolve;
        }),
    });

    // Select the second CSV file; arrayBuffer() stays pending.
    const fileInput = screen.getByLabelText("CSV File") as HTMLInputElement;
    await user.upload(fileInput, secondFile);
    expect(resolveSecondFileBuffer).not.toBeNull();
    // Previous CSV must not remain available for preview while the new file loads.
    expect(csvTextarea.value).toBe("");
    expect(
      screen.getByRole("button", { name: "Loading CSV..." }),
    ).toBeDisabled();

    // Change mapping while second-eu.csv is still reading.
    const mappingSelect = screen.getByLabelText(
      "Import Mapping",
    ) as HTMLSelectElement;
    await user.selectOptions(mappingSelect, "generic-executions-eu");
    expect(mappingSelect.value).toBe("generic-executions-eu");

    // Now resolve arrayBuffer() for second-eu.csv.
    resolveSecondFileBuffer!(
      secondFileBytes.buffer.slice(
        secondFileBytes.byteOffset,
        secondFileBytes.byteOffset + secondFileBytes.byteLength,
      ),
    );

    await waitFor(() => {
      expect(csvTextarea.value).toBe(secondCsvContent);
    });
    expect(mappingSelect.value).toBe("generic-executions-eu");

    const previewButton = screen.getByRole("button", {
      name: "Preview CSV Import",
    });
    expect(previewButton).toBeEnabled();
    await user.click(previewButton);

    expect(await screen.findByText("EU-SECOND-FILE")).toBeInTheDocument();
    expect(previewRequests).toHaveLength(1);
    expect(previewRequests[0]).toEqual({
      kind: "inlineBytes",
      decodedContent: secondCsvContent,
      label: "second-eu.csv",
      mappingId: "generic-executions-eu",
    });
  });

  it("preserves raw invalid UTF-8 bytes without U+FFFD replacement so Rust reports affected line numbers", async () => {
    let capturedBytes: Uint8Array | null = null;

    invokeMock.mockImplementation(
      (cmd: string, args?: Record<string, unknown>) => {
        if (cmd === "v1_preview_csv_import") {
          const req = args?.request as {
            source:
              | { kind: "inlineText"; label: string; content: string }
              | { kind: "inlineBytes"; label: string; bytesBase64: string };
          };
          expect(req.source.kind).toBe("inlineBytes");
          if (req.source.kind === "inlineBytes") {
            capturedBytes = Uint8Array.from(atob(req.source.bytesBase64), (c) =>
              c.charCodeAt(0),
            );
          }
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 2,
            data: {
              importerId: "csv",
              mappingId: "generic-executions-iso",
              mappingName: "Generic Executions (ISO / Comma)",
              rowMode: "execution",
              sourceLabel: req.source.label,
              fileSizeBytes: capturedBytes?.length ?? 0,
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
              readyToImport: false,
              summary: {
                totalDataRows: 2,
                newRows: 0,
                duplicateRows: 0,
                partialDuplicateRows: 0,
                invalidRows: 2,
                needsUserInputRows: 0,
                totalGeneratedExecutions: 0,
                newExecutions: 0,
                duplicateInDatabaseExecutions: 0,
                duplicateInFileExecutions: 0,
                pendingQuestionCount: 0,
                missingAccounts: [],
                missingInstruments: [],
              },
              accountSummaries: [],
              questions: [],
              rows: [
                {
                  lineNumber: 2,
                  status: "invalid",
                  executions: [],
                  issues: [
                    {
                      lineNumber: 2,
                      field: "row",
                      rawValue: null,
                      message: "column 1 contains invalid UTF-8",
                    },
                  ],
                  questionIds: [],
                },
                {
                  lineNumber: 3,
                  status: "invalid",
                  executions: [],
                  issues: [
                    {
                      lineNumber: 3,
                      field: "row",
                      rawValue: null,
                      message: "column 1 contains invalid UTF-8",
                    },
                  ],
                  questionIds: [],
                },
              ],
              candidateFills: [],
              simulation: {
                state: "skipped",
                reason: "no new candidate executions to simulate",
                missingInstruments: [],
              },
            },
          });
        }
        return Promise.reject(new Error(`unexpected command ${cmd}`));
      },
    );

    const user = userEvent.setup();
    render(<App />);

    const encoder = new TextEncoder();
    const header = encoder.encode(
      "fill_id,timestamp,account_id,contract,side,quantity,price\n",
    );
    const tail = encoder.encode(
      ",2026-01-05T12:00:00Z,DEMO-A,SYN-IDX,buy,1,100\n",
    );
    const rawBytes = new Uint8Array(
      header.length + 2 + tail.length + 2 + tail.length,
    );
    let offset = 0;
    rawBytes.set(header, offset);
    offset += header.length;
    rawBytes.set([0x41, 0xff], offset);
    offset += 2;
    rawBytes.set(tail, offset);
    offset += tail.length;
    rawBytes.set([0x41, 0xfe], offset);
    offset += 2;
    rawBytes.set(tail, offset);

    const badUtf8File = new File([rawBytes], "bad-utf8.csv", {
      type: "text/csv",
    });
    Object.defineProperty(badUtf8File, "arrayBuffer", {
      value: () => Promise.resolve(rawBytes.buffer.slice(0)),
    });

    const fileInput = screen.getByLabelText("CSV File") as HTMLInputElement;
    await user.upload(fileInput, badUtf8File);

    // Must not silently replace invalid bytes with U+FFFD in the textarea.
    const csvTextarea = screen.getByLabelText(
      "CSV Content",
    ) as HTMLTextAreaElement;
    expect(
      await screen.findByText(/Selected file contains invalid UTF-8 bytes/i),
    ).toBeInTheDocument();
    expect(csvTextarea.value).not.toContain("\uFFFD");

    await user.click(
      screen.getByRole("button", { name: "Preview CSV Import" }),
    );

    expect(await screen.findByText("Line 2")).toBeInTheDocument();
    expect(screen.getByText("Line 3")).toBeInTheDocument();
    // Confirm the exact distinct invalid bytes 0x41 0xFF and 0x41 0xFE were preserved to Rust.
    expect(capturedBytes).not.toBeNull();
    expect(Array.from(capturedBytes!)).toEqual(Array.from(rawBytes));
  });

  it("treats clearing a DST selection back to the placeholder as unanswered instead of sending an empty choice", async () => {
    const receivedDstMaps: Record<string, string>[] = [];

    invokeMock.mockImplementation(
      (cmd: string, args?: Record<string, unknown>) => {
        if (cmd === "v1_preview_csv_import") {
          const request = args?.request as {
            options?: { dstResolutions?: Record<string, string> };
          };
          const dst = { ...(request.options?.dstResolutions ?? {}) };
          receivedDstMaps.push(dst);

          // Simulate Rust serde rejection if any empty string DST choice were ever sent.
          for (const val of Object.values(dst)) {
            if (val === "") {
              return Promise.reject(
                new Error("invalid DstResolutionChoice: empty string"),
              );
            }
          }

          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 2,
            data: {
              importerId: "csv",
              mappingId: "generic-executions-iso",
              mappingName: "Generic Executions (ISO / Comma)",
              rowMode: "execution",
              sourceLabel: "dst-clear.csv",
              fileSizeBytes: 95,
              maxFileBytes: 10485760,
              headers: [
                "timestamp",
                "timezone",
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
                newRows: 0,
                duplicateRows: 0,
                partialDuplicateRows: 0,
                invalidRows: 0,
                needsUserInputRows: 1,
                totalGeneratedExecutions: 0,
                newExecutions: 0,
                duplicateInDatabaseExecutions: 0,
                duplicateInFileExecutions: 0,
                pendingQuestionCount: 1,
                missingAccounts: [],
                missingInstruments: [],
              },
              accountSummaries: [],
              questions: [
                {
                  kind: "ambiguousDstTransition",
                  questionId: "dst-fold:line-2:timestamp",
                  lineNumber: 2,
                  field: "timestamp",
                  rawValue: "2026-11-01 01:30:00",
                  timezone: "America/Chicago",
                  prompt:
                    "Line 2 timestamp '2026-11-01 01:30:00' occurs twice during fall-back DST transition in America/Chicago.",
                  options: [
                    {
                      choice: "earlier",
                      label: "Earlier occurrence (CDT -05:00 -> 2026-11-01T06:30:00Z)",
                      offset: "-05:00",
                      abbreviation: "CDT",
                      timestampUtc: "2026-11-01T06:30:00Z",
                    },
                    {
                      choice: "later",
                      label: "Later occurrence (CST -06:00 -> 2026-11-01T07:30:00Z)",
                      offset: "-06:00",
                      abbreviation: "CST",
                      timestampUtc: "2026-11-01T07:30:00Z",
                    },
                  ],
                },
              ],
              rows: [
                {
                  lineNumber: 2,
                  status: "needsUserInput",
                  executions: [],
                  issues: [],
                  questionIds: ["dst-fold:line-2:timestamp"],
                },
              ],
              candidateFills: [],
              simulation: {
                state: "skipped",
                reason: "no new candidate executions to simulate",
                missingInstruments: [],
              },
            },
          });
        }
        return Promise.reject(new Error(`unexpected command ${cmd}`));
      },
    );

    const user = userEvent.setup();
    render(<App />);

    const csvTextarea = screen.getByLabelText("CSV Content");
    await user.type(
      csvTextarea,
      "timestamp,timezone,account_id,contract,side,quantity,price\n2026-11-01 01:30:00,America/Chicago,DEMO-A,SYN-IDX,buy,1,4200",
    );
    await user.click(
      screen.getByRole("button", { name: "Preview CSV Import" }),
    );

    const dstSelect = (await screen.findByLabelText(
      "Resolve DST line 2",
    )) as HTMLSelectElement;
    // Choose a DST answer, then return back to the empty placeholder and re-preview.
    await user.selectOptions(dstSelect, "later");
    expect(dstSelect.value).toBe("later");
    await user.selectOptions(dstSelect, "");
    expect(dstSelect.value).toBe("");

    await user.click(
      screen.getByRole("button", { name: "Apply Answers & Re-Preview" }),
    );

    expect(
      await screen.findByLabelText("Resolve DST line 2"),
    ).toBeInTheDocument();
    expect(
      screen.queryByText(/invalid DstResolutionChoice/i),
    ).not.toBeInTheDocument();
    expect(receivedDstMaps).toEqual([{}, {}]);
  });
});

describe("CSV Import Confirmation & Undo UI", () => {
  beforeEach(() => {
    invokeMock.mockReset();
  });

  it("confirms a ready CSV preview with exact fingerprints, displays Rust calculation verbatim, and undoes the batch", async () => {
    const dbFp0 = "a".repeat(64);
    const dbFp1 = "b".repeat(64);
    const dbFp2 = "c".repeat(64);
    const srcHash = "1".repeat(64);
    const decHash = "2".repeat(64);
    const batchId = "imp-000001-111111111111";

    let batchStatus: "committed" | "undone" = "committed";

    invokeMock.mockImplementation(
      (cmd: string, args?: Record<string, unknown>) => {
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
              sourceSha256: srcHash,
              databaseStateFingerprint: dbFp0,
              decisionFingerprint: decHash,
              fileSizeBytes: 140,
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
              simulation: {
                state: "skipped",
                reason: "test stub",
                missingInstruments: [],
              },
            },
          });
        }
        if (cmd === "v1_confirm_csv_import") {
          const req = args?.request as {
            expectation?: {
              expectedDatabaseStateFingerprint: string;
              expectedSourceSha256: string;
              expectedDecisionFingerprint: string;
            };
          };
          expect(req.expectation).toEqual({
            expectedDatabaseStateFingerprint: dbFp0,
            expectedSourceSha256: srcHash,
            expectedDecisionFingerprint: decHash,
          });
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 3,
            data: {
              status: "committed",
              batch: {
                batchId,
                importerId: "csv",
                mappingId: "generic-executions-iso",
                mappingName: "Generic Executions (ISO / Comma)",
                rowMode: "execution",
                sourceLabel: "synthetic.csv",
                sourceSha256: srcHash,
                fileSizeBytes: 140,
                totalDataRows: 2,
                importedExecutions: 2,
                duplicateInDatabaseExecutions: 0,
                duplicateInFileExecutions: 0,
                status: "committed",
                importedAtUtc: "2026-01-05T14:35:00Z",
                undoneAtUtc: null,
                accounts: [{ accountId: "DEMO-A", importedExecutions: 2 }],
              },
              importedExecutions: 2,
              duplicateInDatabaseExecutions: 0,
              duplicateInFileExecutions: 0,
              affectedAccounts: ["DEMO-A"],
              calculation: {
                positions: [],
                trades: [
                  {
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
                    averageExitPrice: "4204",
                    entryNotional: "42000",
                    exitNotional: "42040",
                    realizedGrossPnl: "40",
                    realizedCommission: { state: "known", value: "2" },
                    realizedFee: { state: "known", value: "1" },
                    realizedCost: { state: "known", value: "3" },
                    realizedNetPnl: { state: "known", value: "37" },
                    openCommission: { state: "known", value: "0" },
                    openFee: { state: "known", value: "0" },
                    openCost: { state: "known", value: "0" },
                    initialRisk: null,
                    rMultiple: { state: "notCalculable" },
                    hasMissingFee: false,
                    hasMissingCost: false,
                    legs: [],
                  },
                ],
                currencySummaries: [],
                accountCurrencySummaries: [
                  {
                    accountId: "DEMO-A",
                    currency: "USD",
                    closedTradeCount: 1,
                    openTradeCount: 0,
                    missingCostTradeCount: 0,
                    realizedGrossPnl: "40",
                    realizedCommission: { state: "known", value: "2" },
                    realizedFee: { state: "known", value: "1" },
                    realizedCost: { state: "known", value: "3" },
                    realizedNetPnl: { state: "known", value: "37" },
                    openCommission: { state: "known", value: "0" },
                    openFee: { state: "known", value: "0" },
                    openCost: { state: "known", value: "0" },
                    rCalculatedTradeCount: 0,
                    totalR: { state: "notCalculable" },
                  },
                ],
              },
              databaseStateFingerprint: dbFp1,
            },
          });
        }
        if (cmd === "v1_undo_import_batch") {
          expect(args).toEqual({ batchId, expectedWorkspaceEpoch: 1 });
          batchStatus = "undone";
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
                sourceSha256: srcHash,
                fileSizeBytes: 140,
                totalDataRows: 2,
                importedExecutions: 2,
                duplicateInDatabaseExecutions: 0,
                duplicateInFileExecutions: 0,
                status: "undone",
                importedAtUtc: "2026-01-05T14:35:00Z",
                undoneAtUtc: "2026-01-05T14:36:00Z",
                accounts: [{ accountId: "DEMO-A", importedExecutions: 2 }],
              },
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
        if (cmd === "v1_list_import_batches") {
          const includeUndone = Boolean(args?.includeUndone);
          const all = [
            {
              batchId,
              importerId: "csv",
              mappingId: "generic-executions-iso",
              mappingName: "Generic Executions (ISO / Comma)",
              rowMode: "execution",
              sourceLabel: "synthetic.csv",
              sourceSha256: srcHash,
              fileSizeBytes: 140,
              totalDataRows: 2,
              importedExecutions: 2,
              duplicateInDatabaseExecutions: 0,
              duplicateInFileExecutions: 0,
              status: batchStatus,
              importedAtUtc: "2026-01-05T14:35:00Z",
              undoneAtUtc:
                batchStatus === "undone" ? "2026-01-05T14:36:00Z" : null,
              accounts: [{ accountId: "DEMO-A", importedExecutions: 2 }],
            },
          ];
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 3,
            data: includeUndone
              ? all
              : all.filter((b) => b.status === "committed"),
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
              fillCount: batchStatus === "committed" ? 2 : 0,
              tradeCount: batchStatus === "committed" ? 1 : 0,
              openPositionCount: 0,
            },
          });
        }
        if (cmd === "v1_recalculate_trades") {
          expect(args).toEqual({
            accountId: null,
            expectedWorkspaceEpoch: 1,
          });
          if (batchStatus === "committed") {
            return Promise.resolve({
              apiVersion: IPC_API_VERSION,
              schemaVersion: 3,
              data: {
                positions: [],
                trades: [
                  {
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
                    averageExitPrice: "4204",
                    entryNotional: "42000",
                    exitNotional: "42040",
                    realizedGrossPnl: "40",
                    realizedCommission: { state: "known", value: "2" },
                    realizedFee: { state: "known", value: "1" },
                    realizedCost: { state: "known", value: "3" },
                    realizedNetPnl: { state: "known", value: "37" },
                    openCommission: { state: "known", value: "0" },
                    openFee: { state: "known", value: "0" },
                    openCost: { state: "known", value: "0" },
                    initialRisk: null,
                    rMultiple: { state: "notCalculable" },
                    hasMissingFee: false,
                    hasMissingCost: false,
                    legs: [],
                  },
                ],
                currencySummaries: [],
                accountCurrencySummaries: [
                  {
                    accountId: "DEMO-A",
                    currency: "USD",
                    closedTradeCount: 1,
                    openTradeCount: 0,
                    missingCostTradeCount: 0,
                    realizedGrossPnl: "40",
                    realizedCommission: { state: "known", value: "2" },
                    realizedFee: { state: "known", value: "1" },
                    realizedCost: { state: "known", value: "3" },
                    realizedNetPnl: { state: "known", value: "37" },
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
        if (cmd === "v1_list_accounts") {
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 3,
            data: [
              {
                accountId: "DEMO-A",
                displayName: "Demo Primary",
                accountKind: "demo",
                baseCurrency: "USD",
                broker: null,
                isArchived: false,
                notes: null,
                createdAtUtc: "2026-01-05T14:00:00Z",
                updatedAtUtc: "2026-01-05T14:00:00Z",
              },
            ],
          });
        }
        return Promise.reject(new Error(`unexpected command ${cmd}`));
      },
    );

    const user = userEvent.setup();
    render(<App />);

    await user.type(
      screen.getByLabelText("CSV Content"),
      "fill_id,timestamp,account_id,contract,side,quantity,price\nF-1,2026-01-05T14:30:00Z,DEMO-A,SYN-IDX,buy,2,4200",
    );
    await user.click(
      screen.getByRole("button", { name: "Preview CSV Import" }),
    );

    const confirmBtn = await screen.findByRole("button", {
      name: "Confirm Import",
    });
    expect(confirmBtn).toBeEnabled();
    await user.click(confirmBtn);

    expect(
      await screen.findByText(/Import confirmed: batch imp-000001-111111111111/),
    ).toBeInTheDocument();
    expect(screen.getByText("37 USD")).toBeInTheDocument();
    expect(screen.getByText(batchId)).toBeInTheDocument();

    // Undo the committed batch and confirm calculation state is restored to empty.
    await user.click(screen.getByRole("button", { name: "Undo Import" }));
    expect(
      await screen.findByText(/Undid batch imp-000001-111111111111/),
    ).toBeInTheDocument();
    expect(screen.getByText("No recalculated trades yet.")).toBeInTheDocument();

    // Toggle "Show undone" to view the undone batch audit record.
    await user.click(screen.getByLabelText("Show undone"));
    expect(await screen.findByText(batchId)).toBeInTheDocument();
    expect(screen.getByText("undone")).toBeInTheDocument();
  });

  it("displays DATABASE_STATE_CHANGED when the database mutates between preview and confirmation", async () => {
    invokeMock.mockImplementation((cmd: string) => {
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
            sourceSha256: "1".repeat(64),
            databaseStateFingerprint: "a".repeat(64),
            decisionFingerprint: "2".repeat(64),
            fileSizeBytes: 100,
            maxFileBytes: 10485760,
            headers: [],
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
            simulation: {
              state: "skipped",
              reason: "test stub",
              missingInstruments: [],
            },
          },
        });
      }
      if (cmd === "v1_confirm_csv_import") {
        return Promise.reject({
          apiVersion: IPC_API_VERSION,
          code: "DATABASE_STATE_CHANGED",
          message: "database changed between preview and confirmation",
        });
      }
      return Promise.reject(new Error(`unexpected command ${cmd}`));
    });

    const user = userEvent.setup();
    render(<App />);

    await user.type(
      screen.getByLabelText("CSV Content"),
      "fill_id,timestamp,account_id,contract,side,quantity,price\nF-1,2026-01-05T14:30:00Z,DEMO-A,SYN-IDX,buy,1,4200",
    );
    await user.click(
      screen.getByRole("button", { name: "Preview CSV Import" }),
    );
    await user.click(
      await screen.findByRole("button", { name: "Confirm Import" }),
    );

    expect(await screen.findByRole("alert")).toHaveTextContent(
      "[DATABASE_STATE_CHANGED] database changed between preview and confirmation",
    );
  });

  it("displays full selected-scope Rust calculation across multi-account imports and undo", async () => {
    const makeTrade = (
      accountId: string,
      contract: string,
      gross: string,
      net: string,
    ) => ({
      tradeId: `${accountId}:${contract}:1`,
      accountId,
      contract,
      instrument: contract,
      currency: "USD",
      contractMultiplier: "5",
      side: "long" as const,
      status: "closed" as const,
      openedAt: "2026-01-05T14:30:00Z",
      closedAt: "2026-01-05T14:35:00Z",
      entryQuantity: "1",
      exitQuantity: "1",
      openQuantity: "0",
      maxQuantity: "1",
      averageEntryPrice: "4200",
      openAverageEntryPrice: null,
      averageExitPrice: "4204",
      entryNotional: "21000",
      exitNotional: "21020",
      realizedGrossPnl: gross,
      realizedCommission: { state: "known" as const, value: "1" },
      realizedFee: { state: "known" as const, value: "0.5" },
      realizedCost: { state: "known" as const, value: "1.5" },
      realizedNetPnl: { state: "known" as const, value: net },
      openCommission: { state: "known" as const, value: "0" },
      openFee: { state: "known" as const, value: "0" },
      openCost: { state: "known" as const, value: "0" },
      initialRisk: null,
      rMultiple: { state: "notCalculable" as const },
      hasMissingFee: false,
      hasMissingCost: false,
      legs: [],
    });

    const makeSummary = (accountId: string, gross: string, net: string) => ({
      accountId,
      currency: "USD",
      closedTradeCount: 1,
      openTradeCount: 0,
      missingCostTradeCount: 0,
      realizedGrossPnl: gross,
      realizedCommission: { state: "known" as const, value: "1" },
      realizedFee: { state: "known" as const, value: "0.5" },
      realizedCost: { state: "known" as const, value: "1.5" },
      realizedNetPnl: { state: "known" as const, value: net },
      openCommission: { state: "known" as const, value: "0" },
      openFee: { state: "known" as const, value: "0" },
      openCost: { state: "known" as const, value: "0" },
      rCalculatedTradeCount: 0,
      totalR: { state: "notCalculable" as const },
    });

    const tradeA = makeTrade("DEMO-A", "SYN-IDX", "20", "18.5");
    const summaryA = makeSummary("DEMO-A", "20", "18.5");
    const tradeB = makeTrade("DEMO-B", "SYN-MET", "50", "48.5");
    const summaryB = makeSummary("DEMO-B", "50", "48.5");

    let hasBatchA = false;
    let hasBatchB = false;
    let previewSeq = 0;
    const recalcScopes: Array<string | null> = [];

    invokeMock.mockImplementation(
      (cmd: string, args?: Record<string, unknown>) => {
        if (cmd === "v1_preview_csv_import") {
          previewSeq += 1;
          const isSecond = previewSeq >= 2;
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 3,
            data: {
              importerId: "csv",
              mappingId: "generic-completed-trades",
              mappingName: "Generic Completed Trades",
              rowMode: "completedTrade",
              sourceLabel: isSecond ? "demo_b.csv" : "demo_a.csv",
              sourceSha256: (isSecond ? "2" : "1").repeat(64),
              databaseStateFingerprint: (isSecond ? "b" : "a").repeat(64),
              decisionFingerprint: (isSecond ? "d" : "c").repeat(64),
              fileSizeBytes: 120,
              maxFileBytes: 10485760,
              headers: [],
              warnings: [],
              readyToImport: true,
              summary: {
                totalDataRows: 1,
                newRows: 1,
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
              accountSummaries: [],
              questions: [],
              rows: [],
              candidateFills: [],
              simulation: {
                state: "skipped",
                reason: "test stub",
                missingInstruments: [],
              },
            },
          });
        }
        if (cmd === "v1_confirm_csv_import") {
          if (!hasBatchA) {
            hasBatchA = true;
            return Promise.resolve({
              apiVersion: IPC_API_VERSION,
              schemaVersion: 3,
              data: {
                status: "committed",
                batch: {
                  batchId: "imp-000001-111111111111",
                  importerId: "csv",
                  mappingId: "generic-completed-trades",
                  mappingName: "Generic Completed Trades",
                  rowMode: "completedTrade",
                  sourceLabel: "demo_a.csv",
                  sourceSha256: "1".repeat(64),
                  fileSizeBytes: 120,
                  totalDataRows: 1,
                  importedExecutions: 2,
                  duplicateInDatabaseExecutions: 0,
                  duplicateInFileExecutions: 0,
                  status: "committed",
                  importedAtUtc: "2026-01-05T14:35:00Z",
                  undoneAtUtc: null,
                  accounts: [{ accountId: "DEMO-A", importedExecutions: 2 }],
                },
                importedExecutions: 2,
                duplicateInDatabaseExecutions: 0,
                duplicateInFileExecutions: 0,
                affectedAccounts: ["DEMO-A"],
                // Affected-accounts-only result for DEMO-A
                calculation: {
                  positions: [],
                  trades: [tradeA],
                  currencySummaries: [],
                  accountCurrencySummaries: [summaryA],
                },
                databaseStateFingerprint: "b".repeat(64),
              },
            });
          }
          hasBatchB = true;
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 3,
            data: {
              status: "committed",
              batch: {
                batchId: "imp-000002-222222222222",
                importerId: "csv",
                mappingId: "generic-completed-trades",
                mappingName: "Generic Completed Trades",
                rowMode: "completedTrade",
                sourceLabel: "demo_b.csv",
                sourceSha256: "2".repeat(64),
                fileSizeBytes: 120,
                totalDataRows: 1,
                importedExecutions: 2,
                duplicateInDatabaseExecutions: 0,
                duplicateInFileExecutions: 0,
                status: "committed",
                importedAtUtc: "2026-01-05T14:40:00Z",
                undoneAtUtc: null,
                accounts: [{ accountId: "DEMO-B", importedExecutions: 2 }],
              },
              importedExecutions: 2,
              duplicateInDatabaseExecutions: 0,
              duplicateInFileExecutions: 0,
              affectedAccounts: ["DEMO-B"],
              // Backend confirm returns ONLY DEMO-B's affected-account slice (1 trade)
              calculation: {
                positions: [],
                trades: [tradeB],
                currencySummaries: [],
                accountCurrencySummaries: [summaryB],
              },
              databaseStateFingerprint: "c".repeat(64),
            },
          });
        }
        if (cmd === "v1_undo_import_batch") {
          expect(args).toEqual({
            batchId: "imp-000002-222222222222",
            expectedWorkspaceEpoch: 1,
          });
          hasBatchB = false;
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 3,
            data: {
              batch: {
                batchId: "imp-000002-222222222222",
                importerId: "csv",
                mappingId: "generic-completed-trades",
                mappingName: "Generic Completed Trades",
                rowMode: "completedTrade",
                sourceLabel: "demo_b.csv",
                sourceSha256: "2".repeat(64),
                fileSizeBytes: 120,
                totalDataRows: 1,
                importedExecutions: 2,
                duplicateInDatabaseExecutions: 0,
                duplicateInFileExecutions: 0,
                status: "undone",
                importedAtUtc: "2026-01-05T14:40:00Z",
                undoneAtUtc: "2026-01-05T14:45:00Z",
                accounts: [{ accountId: "DEMO-B", importedExecutions: 2 }],
              },
              removedExecutions: 2,
              affectedAccounts: ["DEMO-B"],
              // Backend undo returns ONLY DEMO-B's affected-account slice (0 trades)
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
        if (cmd === "v1_recalculate_trades") {
          const scope = (args?.accountId as string | null) ?? null;
          recalcScopes.push(scope);
          const allTrades = [
            ...(hasBatchA ? [tradeA] : []),
            ...(hasBatchB ? [tradeB] : []),
          ];
          const allSummaries = [
            ...(hasBatchA ? [summaryA] : []),
            ...(hasBatchB ? [summaryB] : []),
          ];
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 3,
            data: {
              positions: [],
              trades:
                scope === null
                  ? allTrades
                  : allTrades.filter((t) => t.accountId === scope),
              currencySummaries: [],
              accountCurrencySummaries:
                scope === null
                  ? allSummaries
                  : allSummaries.filter((s) => s.accountId === scope),
            },
          });
        }
        if (cmd === "v1_list_accounts") {
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 3,
            data: [
              {
                accountId: "DEMO-A",
                displayName: "Demo Primary",
                accountKind: "demo",
                baseCurrency: "USD",
                broker: null,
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
            ],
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
              accountCount: 2,
              instrumentCount: 2,
              fillCount: (hasBatchA ? 2 : 0) + (hasBatchB ? 2 : 0),
              tradeCount: (hasBatchA ? 1 : 0) + (hasBatchB ? 1 : 0),
              openPositionCount: 0,
            },
          });
        }
        if (cmd === "v1_list_import_batches") {
          const batches = [];
          if (hasBatchB) {
            batches.push({
              batchId: "imp-000002-222222222222",
              importerId: "csv",
              mappingId: "generic-completed-trades",
              mappingName: "Generic Completed Trades",
              rowMode: "completedTrade",
              sourceLabel: "demo_b.csv",
              sourceSha256: "2".repeat(64),
              fileSizeBytes: 120,
              totalDataRows: 1,
              importedExecutions: 2,
              duplicateInDatabaseExecutions: 0,
              duplicateInFileExecutions: 0,
              status: "committed",
              importedAtUtc: "2026-01-05T14:40:00Z",
              undoneAtUtc: null,
              accounts: [{ accountId: "DEMO-B", importedExecutions: 2 }],
            });
          }
          if (hasBatchA) {
            batches.push({
              batchId: "imp-000001-111111111111",
              importerId: "csv",
              mappingId: "generic-completed-trades",
              mappingName: "Generic Completed Trades",
              rowMode: "completedTrade",
              sourceLabel: "demo_a.csv",
              sourceSha256: "1".repeat(64),
              fileSizeBytes: 120,
              totalDataRows: 1,
              importedExecutions: 2,
              duplicateInDatabaseExecutions: 0,
              duplicateInFileExecutions: 0,
              status: "committed",
              importedAtUtc: "2026-01-05T14:35:00Z",
              undoneAtUtc: null,
              accounts: [{ accountId: "DEMO-A", importedExecutions: 2 }],
            });
          }
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 3,
            data: batches,
          });
        }
        return Promise.reject(new Error(`unexpected command ${cmd}`));
      },
    );

    const user = userEvent.setup();
    render(<App />);

    // Scope defaults to All accounts ("").
    const scopeSelect = screen.getByLabelText(
      "Recalculate scope",
    ) as HTMLSelectElement;
    expect(scopeSelect.value).toBe("");

    // 1. Import batch 1 for DEMO-A.
    await user.type(
      screen.getByLabelText("CSV Content"),
      "trade_id,account_id,contract\nT1,DEMO-A,SYN-IDX",
    );
    await user.click(
      screen.getByRole("button", { name: "Preview CSV Import" }),
    );
    await user.click(
      await screen.findByRole("button", { name: "Confirm Import" }),
    );
    expect(await screen.findByText("SYN-IDX")).toBeInTheDocument();
    expect(screen.getByText("18.5 USD")).toBeInTheDocument();

    // 2. Import batch 2 for DEMO-B while All accounts is selected -> BOTH trades must display!
    const csvBox = screen.getByLabelText("CSV Content");
    await user.clear(csvBox);
    await user.type(csvBox, "trade_id,account_id,contract\nT2,DEMO-B,SYN-MET");
    await user.click(
      screen.getByRole("button", { name: "Preview CSV Import" }),
    );
    await user.click(
      await screen.findByRole("button", { name: "Confirm Import" }),
    );
    expect(await screen.findByText("SYN-MET")).toBeInTheDocument();
    expect(screen.getByText("SYN-IDX")).toBeInTheDocument();
    expect(screen.getByText("18.5 USD")).toBeInTheDocument();
    expect(screen.getByText("48.5 USD")).toBeInTheDocument();

    // 3. Undo batch 2 (newest first in list) -> DEMO-A's original trade MUST remain displayed!
    const undoButtons = screen.getAllByRole("button", { name: "Undo Import" });
    await user.click(undoButtons[0]);
    expect(
      await screen.findByText(/Undid batch imp-000002-222222222222/),
    ).toBeInTheDocument();
    expect(screen.getByText("SYN-IDX")).toBeInTheDocument();
    expect(screen.getByText("18.5 USD")).toBeInTheDocument();
    expect(screen.queryByText("SYN-MET")).not.toBeInTheDocument();
    expect(
      screen.queryByText("No recalculated trades yet."),
    ).not.toBeInTheDocument();

    // 4. Select single-account scope DEMO-A and import DEMO-B -> UI keeps DEMO-A scope only!
    await user.selectOptions(scopeSelect, "DEMO-A");
    expect(scopeSelect.value).toBe("DEMO-A");
    await user.clear(csvBox);
    await user.type(csvBox, "trade_id,account_id,contract\nT2,DEMO-B,SYN-MET");
    await user.click(
      screen.getByRole("button", { name: "Preview CSV Import" }),
    );
    await user.click(
      await screen.findByRole("button", { name: "Confirm Import" }),
    );
    expect(
      await screen.findByText(/Import confirmed: batch imp-000002-222222222222/),
    ).toBeInTheDocument();
    expect(screen.getByText("SYN-IDX")).toBeInTheDocument();
    expect(screen.queryByText("SYN-MET")).not.toBeInTheDocument();

    expect(recalcScopes).toEqual([null, null, null, "DEMO-A"]);
  });
});
