import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import App from "./App";
import {
  BackupInspection,
  BackupRecord,
  CsvExportResult,
  DEFAULT_MAX_BACKUP_BYTES,
  IPC_API_VERSION,
  JournalInfo,
  RestoreBackupResult,
  TagRecord,
  TradeLogEntry,
  formatBackupReason,
} from "./ipc";

const invokeMock = vi.fn();

vi.mock("@tauri-apps/api/core", () => ({
  invoke: (...args: unknown[]) => invokeMock(...args),
}));

const EMPTY_INFO: JournalInfo = {
  schemaVersion: 4,
  journalMode: "wal",
  foreignKeysEnabled: true,
  accountCount: 0,
  instrumentCount: 0,
  fillCount: 0,
  tradeCount: 0,
  openPositionCount: 0,
};

const POPULATED_INFO: JournalInfo = {
  schemaVersion: 4,
  journalMode: "wal",
  foreignKeysEnabled: true,
  accountCount: 1,
  instrumentCount: 1,
  fillCount: 2,
  tradeCount: 1,
  openPositionCount: 0,
};

const SAMPLE_BACKUP: BackupRecord = {
  backupId: "filljournal-backup-v4-20260105T150000Z-0001.sqlite3",
  reason: { kind: "manual" },
  schemaVersion: 4,
  createdAtUtc: "2026-01-05T15:00:00Z",
  sizeBytes: 32768,
  sha256:
    "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
  databaseStateFingerprint:
    "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
  accountCount: 1,
  instrumentCount: 1,
  fillCount: 2,
  tradeCount: 1,
  openPositionCount: 0,
  tagCount: 1,
  noteCount: 1,
};

const AUTO_PRE_RESTORE_BACKUP: BackupRecord = {
  backupId: "filljournal-auto-pre-restore-v4-20260105T150500Z-0001.sqlite3",
  reason: { kind: "preRestore" },
  schemaVersion: 4,
  createdAtUtc: "2026-01-05T15:05:00Z",
  sizeBytes: 24576,
  sha256:
    "cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc",
  databaseStateFingerprint:
    "dddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddd",
  accountCount: 0,
  instrumentCount: 0,
  fillCount: 0,
  tradeCount: 0,
  openPositionCount: 0,
  tagCount: 0,
  noteCount: 0,
};

const RESTORED_TRADE: TradeLogEntry = {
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
  openingFillId: "F-1",
  tradeIdentity: {
    accountId: "DEMO-A",
    contract: "SYN-IDX",
    openingFillId: "F-1",
    openingSide: "long",
    openingRole: "open",
    openingQuantity: "2",
    currency: "USD",
  },
  entryQuantity: "2",
  exitQuantity: "2",
  openQuantity: "0",
  maxQuantity: "2",
  averageEntryPrice: "4200.25",
  openAverageEntryPrice: null,
  averageExitPrice: "4204.25",
  entryNotional: "42002.5",
  exitNotional: "42042.5",
  realizedGrossPnl: "40",
  realizedCommission: { state: "known", value: "2.5" },
  realizedFee: { state: "known", value: "1" },
  realizedCost: { state: "known", value: "3.5" },
  realizedNetPnl: { state: "known", value: "36.5" },
  openCommission: { state: "known", value: "0" },
  openFee: { state: "known", value: "0" },
  openCost: { state: "known", value: "0" },
  initialRisk: "18.25",
  rMultiple: { state: "calculated", value: "2" },
  hasMissingFee: false,
  hasMissingCost: false,
  executionCount: 2,
  tags: [{ tagId: 1, name: "Breakout" }],
  hasNote: true,
};

const RESTORED_TAGS: TagRecord[] = [
  {
    tagId: 1,
    name: "Breakout",
    tradeCount: 1,
    createdAtUtc: "2026-01-05T14:41:00Z",
    updatedAtUtc: "2026-01-05T14:41:00Z",
  },
];

function wrap<T>(data: T) {
  return Promise.resolve({
    apiVersion: IPC_API_VERSION,
    schemaVersion: 4,
    data,
  });
}

describe("Phase 14 Backup, Restore, and Safe CSV Export UI", () => {
  beforeEach(() => {
    invokeMock.mockReset();
    delete (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__;
  });

  afterEach(() => {
    vi.restoreAllMocks();
    delete (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__;
  });

  it("formats backup reasons clearly without exposing filesystem paths", () => {
    expect(DEFAULT_MAX_BACKUP_BYTES).toBe(100 * 1024 * 1024);
    expect(formatBackupReason({ kind: "manual" })).toBe("Manual backup");
    expect(formatBackupReason({ kind: "preRestore" })).toBe(
      "Auto (before restore)",
    );
    expect(
      formatBackupReason({
        kind: "preSchemaUpgrade",
        fromVersion: 3,
        toVersion: 4,
      }),
    ).toBe("Auto (before upgrade v3 -> v4)");
  });

  it("creates and downloads a WAL backup copy and displays schema version and counts verbatim", async () => {
    const createObjectUrlMock = vi.fn(() => "blob:synthetic-backup");
    const revokeObjectUrlMock = vi.fn();
    const anchorClickSpy = vi
      .spyOn(HTMLAnchorElement.prototype, "click")
      .mockImplementation(() => {});
    vi.stubGlobal("URL", {
      ...URL,
      createObjectURL: createObjectUrlMock,
      revokeObjectURL: revokeObjectUrlMock,
    });

    const managedBackups: BackupRecord[] = [];
    invokeMock.mockImplementation((cmd: string, args?: Record<string, unknown>) => {
      if (cmd === "v1_create_backup") {
        expect(args).toEqual({
          request: { includeBytes: true },
          expectedWorkspaceEpoch: 1,
        });
        managedBackups.splice(0, managedBackups.length, SAMPLE_BACKUP);
        return wrap({
          backup: SAMPLE_BACKUP,
          bytesBase64: btoa("SQLite format 3\0synthetic-backup-bytes"),
        });
      }
      if (cmd === "v1_list_backups") {
        return wrap([...managedBackups]);
      }
      throw new Error(`Unexpected command: ${cmd}`);
    });

    render(<App />);
    const section = screen.getByRole("region", {
      name: "Backup, restore, and export",
    });

    fireEvent.click(
      within(section).getByRole("button", { name: "Create & Download Copy" }),
    );

    await waitFor(() => {
      expect(
        within(section).getByText(SAMPLE_BACKUP.backupId),
      ).toBeInTheDocument();
    });
    expect(within(section).getByText("Manual backup")).toBeInTheDocument();
    expect(within(section).getByText("v4")).toBeInTheDocument();
    expect(
      within(section).getByText(/1 acct, 2 fills, 1 trades, 1 tags, 1 notes/),
    ).toBeInTheDocument();
    expect(createObjectUrlMock).toHaveBeenCalledTimes(1);
    expect(anchorClickSpy).toHaveBeenCalledTimes(1);
    expect(revokeObjectUrlMock).toHaveBeenCalledWith("blob:synthetic-backup");
  });

  it("inspects an uploaded backup via inlineBytes (never filePath), restores into an empty profile, and refreshes trade log and tags", async () => {
    (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__ = {};
    let restored = false;

    const inspection: BackupInspection = {
      sourceLabel: "portable.sqlite3",
      schemaVersion: 4,
      currentSchemaVersion: 4,
      willUpgradeSchema: false,
      sizeBytes: 32768,
      sha256: SAMPLE_BACKUP.sha256,
      databaseStateFingerprint: SAMPLE_BACKUP.databaseStateFingerprint,
      accountCount: 1,
      instrumentCount: 1,
      fillCount: 2,
      tradeCount: 1,
      openPositionCount: 0,
      tagCount: 1,
      noteCount: 1,
      importBatchCount: 1,
    };

    const restoreResult: RestoreBackupResult = {
      restoredFromSchemaVersion: 4,
      activeSchemaVersion: 4,
      upgradedDuringRestore: false,
      restoredBackupSha256: SAMPLE_BACKUP.sha256,
      preRestoreBackup: AUTO_PRE_RESTORE_BACKUP,
      journalInfo: POPULATED_INFO,
      databaseStateFingerprint: SAMPLE_BACKUP.databaseStateFingerprint,
    };

    invokeMock.mockImplementation((cmd: string, args?: Record<string, unknown>) => {
      if (cmd === "v1_get_journal_info") {
        return wrap(restored ? POPULATED_INFO : EMPTY_INFO);
      }
      if (cmd === "v1_list_accounts") {
        return wrap(
          restored
            ? [
                {
                  accountId: "DEMO-A",
                  displayName: "Demo Alpha",
                  accountKind: "demo",
                  baseCurrency: "USD",
                  broker: "Synthetic Broker",
                  isArchived: false,
                  notes: null,
                  createdAtUtc: "2026-01-05T10:00:00Z",
                  updatedAtUtc: "2026-01-05T10:00:00Z",
                },
              ]
            : [],
        );
      }
      if (cmd === "v1_list_instruments") {
        return wrap([]);
      }
      if (cmd === "v1_list_import_mappings") {
        return wrap([]);
      }
      if (cmd === "v1_list_import_batches") {
        return wrap([]);
      }
      if (cmd === "v1_list_tags") {
        return wrap(restored ? RESTORED_TAGS : []);
      }
      if (cmd === "v1_list_backups") {
        return wrap(restored ? [AUTO_PRE_RESTORE_BACKUP] : []);
      }
      if (cmd === "v1_query_trades") {
        return wrap({
          items: restored ? [RESTORED_TRADE] : [],
          page: 1,
          pageSize: 25,
          totalItems: restored ? 1 : 0,
          totalPages: restored ? 1 : 0,
          hasPreviousPage: false,
          hasNextPage: false,
          accountIds: restored ? ["DEMO-A"] : [],
          instruments: restored ? ["SYN-IDX"] : [],
        });
      }
      if (cmd === "v1_query_report") {
        return wrap({
          separateSimulationAccounts: true,
          isEmpty: !restored,
          totalTradeCount: restored ? 1 : 0,
          liveTradeCount: 0,
          simulationTradeCount: restored ? 1 : 0,
          missingCostTradeCount: 0,
          missingFeeTradeCount: 0,
          currencies: restored ? ["USD"] : [],
          sections: [],
        });
      }
      if (cmd === "v1_inspect_backup") {
        const req = args?.request as { source: Record<string, unknown> };
        expect(req.source.kind).toBe("inlineBytes");
        expect(req.source).not.toHaveProperty("path");
        expect(req.source.label).toBe("portable.sqlite3");
        return wrap(inspection);
      }
      if (cmd === "v1_restore_backup") {
        const req = args?.request as {
          source: Record<string, unknown>;
          options?: { expectedSha256?: string };
        };
        expect(req.source.kind).toBe("inlineBytes");
        expect(req.source).not.toHaveProperty("path");
        expect(req.options?.expectedSha256).toBe(SAMPLE_BACKUP.sha256);
        restored = true;
        return wrap(restoreResult);
      }
      throw new Error(`Unexpected command: ${cmd}`);
    });

    render(<App />);
    await waitFor(() => {
      expect(screen.getByText("0 trades")).toBeInTheDocument();
    });

    const section = screen.getByRole("region", {
      name: "Backup, restore, and export",
    });
    const fileInput = within(section).getByLabelText("Backup SQLite file");
    const syntheticBackupFile = new File(
      [new Uint8Array([0x53, 0x51, 0x4c, 0x69, 0x74, 0x65])],
      "portable.sqlite3",
      { type: "application/vnd.sqlite3" },
    );

    fireEvent.change(fileInput, { target: { files: [syntheticBackupFile] } });

    await waitFor(() => {
      expect(
        within(section).getByText("Verified Backup Ready to Restore"),
      ).toBeInTheDocument();
    });
    expect(
      within(section).getByText(/1 tags, 1 notes/),
    ).toBeInTheDocument();

    fireEvent.click(
      within(section).getByRole("button", { name: "Restore Verified Backup" }),
    );

    await waitFor(() => {
      expect(
        within(section).getByText(/Automatic pre-restore backup saved as/),
      ).toBeInTheDocument();
    });
    expect(screen.getByText("1 trades")).toBeInTheDocument();
    expect(within(section).getByText("Auto (before restore)")).toBeInTheDocument();
    const tradeLog = screen.getByRole("region", { name: "Trade log" });
    const tradeTable = within(tradeLog).getByRole("table");
    expect(within(tradeTable).getByText("Breakout")).toBeInTheDocument();
    expect(within(tradeTable).getByText("Note")).toBeInTheDocument();
  });

  it("rejects oversized or empty backup files upfront and surfaces Rust rejection errors for corrupted files", async () => {
    invokeMock.mockImplementation((cmd: string) => {
      if (cmd === "v1_inspect_backup") {
        return Promise.reject({
          apiVersion: IPC_API_VERSION,
          code: "INVALID_BACKUP_FILE",
          message:
            "invalid or corrupted backup file: file does not have a valid SQLite 3 header magic signature",
        });
      }
      throw new Error(`Unexpected command: ${cmd}`);
    });

    render(<App />);
    const section = screen.getByRole("region", {
      name: "Backup, restore, and export",
    });
    const fileInput = within(section).getByLabelText("Backup SQLite file");

    // 1. Oversized file rejected before IPC invocation.
    const oversizedFile = new File(["x"], "huge.sqlite3");
    Object.defineProperty(oversizedFile, "size", {
      value: DEFAULT_MAX_BACKUP_BYTES + 1,
    });
    fireEvent.change(fileInput, { target: { files: [oversizedFile] } });
    await waitFor(() => {
      expect(within(section).getByRole("alert")).toHaveTextContent(
        "[BACKUP_FILE_TOO_LARGE]",
      );
    });
    expect(invokeMock).not.toHaveBeenCalled();

    // 2. Empty file rejected before IPC invocation.
    const emptyFile = new File([], "empty.sqlite3");
    fireEvent.change(fileInput, { target: { files: [emptyFile] } });
    await waitFor(() => {
      expect(within(section).getByRole("alert")).toHaveTextContent(
        "[INVALID_BACKUP_FILE]",
      );
    });
    expect(invokeMock).not.toHaveBeenCalled();

    // 3. Corrupted / wrong-type file rejected by Rust without enabling restore.
    const badFile = new File(["not-a-sqlite-db"], "wrong.csv", {
      type: "text/csv",
    });
    fireEvent.change(fileInput, { target: { files: [badFile] } });
    await waitFor(() => {
      expect(within(section).getByRole("alert")).toHaveTextContent(
        "[INVALID_BACKUP_FILE]",
      );
    });
    expect(
      within(section).queryByRole("button", {
        name: "Restore Verified Backup",
      }),
    ).not.toBeInTheDocument();
  });

  it("exports formula-safe CSV via Rust IPC using active Trade Log filters and triggers browser download", async () => {
    const createObjectUrlMock = vi.fn(() => "blob:synthetic-export-csv");
    const revokeObjectUrlMock = vi.fn();
    const anchorClickSpy = vi
      .spyOn(HTMLAnchorElement.prototype, "click")
      .mockImplementation(() => {});
    vi.stubGlobal("URL", {
      ...URL,
      createObjectURL: createObjectUrlMock,
      revokeObjectURL: revokeObjectUrlMock,
    });

    const csvResult: CsvExportResult = {
      dataset: "trades",
      suggestedFileName: "filljournal-trades-v4-20260105T151000Z.csv",
      schemaVersion: 4,
      rowCount: 1,
      sanitizedCellCount: 2,
      sizeBytes: 512,
      sha256:
        "eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee",
      csvContent:
        "trade_id,tags,note\nDEMO-A:SYN-IDX:1,'=FormulaTag,'+cmd|'/C calc'!A0\n",
    };

    invokeMock.mockImplementation((cmd: string, args?: Record<string, unknown>) => {
      if (cmd === "v1_export_csv") {
        expect(args?.query).toMatchObject({
          dataset: "trades",
          sortBy: "openedAt",
          sortDirection: "desc",
        });
        expect(args).not.toHaveProperty("path");
        return wrap(csvResult);
      }
      throw new Error(`Unexpected command: ${cmd}`);
    });

    render(<App />);
    const section = screen.getByRole("region", {
      name: "Backup, restore, and export",
    });

    fireEvent.click(
      within(section).getByRole("button", { name: "Export Safe CSV" }),
    );

    await waitFor(() => {
      expect(
        within(section).getByText(csvResult.suggestedFileName),
      ).toBeInTheDocument();
    });
    expect(
      within(section).getByText(/2 formula cell\(s\) neutralized/),
    ).toBeInTheDocument();
    expect(createObjectUrlMock).toHaveBeenCalledTimes(1);
    expect(anchorClickSpy).toHaveBeenCalledTimes(1);
    expect(revokeObjectUrlMock).toHaveBeenCalledWith(
      "blob:synthetic-export-csv",
    );
  });

  it("isolates backup-directory listing errors during startup and post-restore refresh without blocking journal views", async () => {
    (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__ = {};
    let restored = false;

    const inspection: BackupInspection = {
      sourceLabel: "portable.sqlite3",
      schemaVersion: 4,
      currentSchemaVersion: 4,
      willUpgradeSchema: false,
      sizeBytes: 32768,
      sha256: SAMPLE_BACKUP.sha256,
      databaseStateFingerprint: SAMPLE_BACKUP.databaseStateFingerprint,
      accountCount: 1,
      instrumentCount: 1,
      fillCount: 2,
      tradeCount: 1,
      openPositionCount: 0,
      tagCount: 1,
      noteCount: 1,
      importBatchCount: 1,
    };

    const restoreResult: RestoreBackupResult = {
      restoredFromSchemaVersion: 4,
      activeSchemaVersion: 4,
      upgradedDuringRestore: false,
      restoredBackupSha256: SAMPLE_BACKUP.sha256,
      preRestoreBackup: AUTO_PRE_RESTORE_BACKUP,
      journalInfo: POPULATED_INFO,
      databaseStateFingerprint: SAMPLE_BACKUP.databaseStateFingerprint,
    };

    invokeMock.mockImplementation((cmd: string) => {
      if (cmd === "v1_list_backups") {
        return Promise.reject({
          apiVersion: IPC_API_VERSION,
          code: "IO_ERROR",
          message: restored
            ? "Backup directory unavailable after restore"
            : "Backup directory unavailable at startup",
        });
      }
      if (cmd === "v1_get_journal_info") {
        return wrap(restored ? POPULATED_INFO : EMPTY_INFO);
      }
      if (cmd === "v1_list_accounts") {
        return wrap(
          restored
            ? [
                {
                  accountId: "DEMO-A",
                  displayName: "Demo Alpha",
                  accountKind: "demo",
                  baseCurrency: "USD",
                  broker: "Synthetic Broker",
                  isArchived: false,
                  notes: null,
                  createdAtUtc: "2026-01-05T10:00:00Z",
                  updatedAtUtc: "2026-01-05T10:00:00Z",
                },
              ]
            : [],
        );
      }
      if (cmd === "v1_list_instruments") {
        return wrap([]);
      }
      if (cmd === "v1_list_import_mappings") {
        return wrap([]);
      }
      if (cmd === "v1_list_import_batches") {
        return wrap([]);
      }
      if (cmd === "v1_list_tags") {
        return wrap(restored ? RESTORED_TAGS : []);
      }
      if (cmd === "v1_query_trades") {
        return wrap({
          items: restored ? [RESTORED_TRADE] : [],
          page: 1,
          pageSize: 25,
          totalItems: restored ? 1 : 0,
          totalPages: restored ? 1 : 0,
          hasPreviousPage: false,
          hasNextPage: false,
          accountIds: restored ? ["DEMO-A"] : [],
          instruments: restored ? ["SYN-IDX"] : [],
        });
      }
      if (cmd === "v1_query_report") {
        return wrap({
          separateSimulationAccounts: true,
          isEmpty: !restored,
          totalTradeCount: restored ? 1 : 0,
          liveTradeCount: 0,
          simulationTradeCount: restored ? 1 : 0,
          missingCostTradeCount: 0,
          missingFeeTradeCount: 0,
          currencies: restored ? ["USD"] : [],
          sections: [],
        });
      }
      if (cmd === "v1_inspect_backup") {
        return wrap(inspection);
      }
      if (cmd === "v1_restore_backup") {
        restored = true;
        return wrap(restoreResult);
      }
      throw new Error(`Unexpected command: ${cmd}`);
    });

    render(<App />);

    const section = screen.getByRole("region", {
      name: "Backup, restore, and export",
    });

    // Startup: essential journal views still load despite v1_list_backups failing,
    // and the listing error is shown separately inside the backup section only.
    await waitFor(() => {
      expect(screen.getByText("0 trades")).toBeInTheDocument();
      expect(within(section).getByRole("alert")).toHaveTextContent(
        "[IO_ERROR] Backup directory unavailable at startup",
      );
    });
    expect(screen.getAllByRole("alert")).toHaveLength(1);

    // Post-restore refresh: restoring a verified backup still refreshes journal info,
    // accounts, trade log, and tags even when v1_list_backups fails afterwards,
    // while surfacing the listing error separately in the backup section.
    const fileInput = within(section).getByLabelText("Backup SQLite file");
    const syntheticBackupFile = new File(
      [new Uint8Array([0x53, 0x51, 0x4c, 0x69, 0x74, 0x65])],
      "portable.sqlite3",
      { type: "application/vnd.sqlite3" },
    );
    fireEvent.change(fileInput, { target: { files: [syntheticBackupFile] } });

    await waitFor(() => {
      expect(
        within(section).getByText("Verified Backup Ready to Restore"),
      ).toBeInTheDocument();
    });

    fireEvent.click(
      within(section).getByRole("button", { name: "Restore Verified Backup" }),
    );

    await waitFor(() => {
      expect(
        within(section).getByText(/Automatic pre-restore backup saved as/),
      ).toBeInTheDocument();
      expect(within(section).getByRole("alert")).toHaveTextContent(
        "[IO_ERROR] Backup directory unavailable after restore",
      );
    });

    expect(screen.getByText("1 trades")).toBeInTheDocument();
    const tradeLog = screen.getByRole("region", { name: "Trade log" });
    const tradeTable = within(tradeLog).getByRole("table");
    expect(within(tradeTable).getByText("Breakout")).toBeInTheDocument();
    expect(within(tradeTable).getByText("Note")).toBeInTheDocument();
    expect(screen.getAllByRole("alert")).toHaveLength(1);
  });
});
