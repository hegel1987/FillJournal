import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import App from "./App";
import {
  IPC_API_VERSION,
  MAX_SAFE_SEQUENCE,
  deleteTradeRisk,
  formatCents,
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
        expect(args).toEqual({ accountId: "DEMO-A" });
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
      });
    });

    await user.click(screen.getByLabelText("Show archived"));
    await user.click(await screen.findByRole("button", { name: "Delete" }));
    await waitFor(() => {
      expect(invokeMock).toHaveBeenCalledWith("v1_delete_account", {
        accountId: "DEMO-A",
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
      recordFills([{ ...baseFill, sequence: 9007199254740993 }]),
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
    });
  });

  it("passes stable opening-fill anchors when setting and deleting trade risks", async () => {
    const anchor = {
      accountId: "ACC-A",
      contract: "SYN-Y",
      openingFillId: "M-3",
    };
    invokeMock.mockResolvedValueOnce({
      apiVersion: IPC_API_VERSION,
      schemaVersion: 1,
      data: {
        tradeId: "ACC-A:SYN-Y:1",
        ...anchor,
        currency: "USD",
        initialRisk: "4",
        updatedAtUtc: "2026-01-05T14:30:00Z",
      },
    });
    await setTradeRisk({ ...anchor, currency: "USD", initialRisk: "4" });
    expect(invokeMock).toHaveBeenCalledWith("v1_set_trade_risk", {
      input: { ...anchor, currency: "USD", initialRisk: "4" },
    });

    invokeMock.mockResolvedValueOnce({
      apiVersion: IPC_API_VERSION,
      schemaVersion: 1,
      data: { deleted: true },
    });
    await deleteTradeRisk(anchor);
    expect(invokeMock).toHaveBeenCalledWith("v1_delete_trade_risk", {
      anchor,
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
  });
});
