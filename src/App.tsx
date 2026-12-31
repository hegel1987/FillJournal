import { ChangeEvent, useCallback, useEffect, useRef, useState } from "react";
import { AccountManagementSection } from "./components/AccountManagementSection";
import { BackupRestoreExportSection } from "./components/BackupRestoreExportSection";
import { CsvImportSection } from "./components/CsvImportSection";
import { DemoModeBanner } from "./components/DemoModeBanner";
import { ImportHistorySection } from "./components/ImportHistorySection";
import { InstrumentManagementSection } from "./components/InstrumentManagementSection";
import { ReportsSection } from "./components/ReportsSection";
import { TagManagementSection } from "./components/TagManagementSection";
import { TradeDetailView } from "./components/TradeDetailView";
import { TradeLogView, TradeLogViewProps } from "./components/TradeLogView";
import {
  createBuiltinStarterProfile,
  parseMappingProfileJson,
  stringifyMappingProfile,
} from "./csvMapping";
import {
  AccountRecord,
  AppStatus,
  BackupInspection,
  BackupRecord,
  BackupSource,
  CalculationOutput,
  CreateAccountInput,
  CreateInstrumentInput,
  CreateTagInput,
  CsvExportDataset,
  CsvExportResult,
  CsvFormatConfig,
  CsvImportPreviewRequest,
  CsvInspectResult,
  DEFAULT_MAX_BACKUP_BYTES,
  DEFAULT_MAX_CSV_BYTES,
  DEFAULT_TRADE_LOG_PAGE_SIZE,
  DemoModeStatus,
  DstResolutionChoice,
  INITIAL_WORKSPACE_EPOCH,
  ImportBatchRecord,
  ImportPreviewResult,
  InstrumentRecord,
  IpcErrorPayload,
  JournalInfo,
  RenameTagInput,
  SetTradeNoteInput,
  StoredImportMapping,
  StoredTradeRisk,
  TagRecord,
  Trade,
  TradeAnnotations,
  TradeIdentity,
  TradeLogPage,
  TradeLogQuery,
  TradeReport,
  TradeReportQuery,
  TradeRiskInput,
  TradeTagMutationInput,
  UpdateAccountInput,
  UpdateInstrumentInput,
  WorkspaceMode,
  attachTradeTag,
  confirmCsvImport,
  createAccount,
  createBackup,
  createInstrument,
  createTag,
  deleteAccount,
  deleteImportMapping,
  deleteInstrument,
  deleteInvalidatedTradeRisk,
  deleteTag,
  deleteTradeNote,
  deleteTradeRisk,
  detachTradeTag,
  downloadBackup,
  enterDemoMode,
  exitDemoMode,
  exportCsv,
  fetchAppStatus,
  formatCents,
  formatIpcError,
  formatMonetaryAmount,
  formatRMultiple,
  getDemoStatus,
  getJournalInfo,
  getTradeAnnotations,
  getTradeByIdentity,
  hasTauriRuntime,
  inspectBackup,
  inspectCsvSource,
  listAccounts,
  listBackups,
  listImportBatches,
  listImportMappings,
  listInstruments,
  listTags,
  listTradeRisks,
  previewCsvImport,
  queryReport,
  queryTrades,
  recalculateTrades,
  removeDemoData,
  renameTag,
  resetDemoMode,
  restoreBackup,
  saveImportMapping,
  setAccountArchived,
  setTradeNote,
  setTradeRisk,
  tradeIdentitiesEqual,
  tradeIdentityFromTrade,
  tradeIdentityKey,
  undoImportBatch,
  updateAccount,
  updateInstrument,
} from "./ipc";

type TradeLogFilterState = TradeLogViewProps["query"];

const INITIAL_TRADE_LOG_QUERY: TradeLogFilterState = {
  accountId: "",
  instrument: "",
  status: "",
  dateFrom: "",
  dateTo: "",
  tagIds: [],
  tagMatchMode: "all",
  sortBy: "openedAt",
  sortDirection: "desc",
  page: 1,
  pageSize: DEFAULT_TRADE_LOG_PAGE_SIZE,
};

function toIpcTradeLogQuery(state: TradeLogFilterState): TradeLogQuery {
  return {
    accountId: state.accountId || null,
    instrument: state.instrument || null,
    status: state.status || null,
    dateFrom: state.dateFrom || null,
    dateTo: state.dateTo || null,
    ...(state.tagIds.length > 0
      ? { tagIds: state.tagIds, tagMatchMode: state.tagMatchMode }
      : {}),
    sortBy: state.sortBy,
    sortDirection: state.sortDirection,
    page: state.page,
    pageSize: state.pageSize,
  };
}

function toIpcTradeReportQuery(
  state: TradeLogFilterState,
  separateSimulationAccounts: boolean,
): TradeReportQuery {
  return {
    accountId: state.accountId || null,
    instrument: state.instrument || null,
    status: state.status || null,
    dateFrom: state.dateFrom || null,
    dateTo: state.dateTo || null,
    ...(state.tagIds.length > 0
      ? { tagIds: state.tagIds, tagMatchMode: state.tagMatchMode }
      : {}),
    separateSimulationAccounts,
  };
}

function tradeLogQueryKey(state: TradeLogFilterState): string {
  const sortedTags = [...state.tagIds].sort((a, b) => a - b);
  return JSON.stringify({
    accountId: state.accountId,
    instrument: state.instrument,
    status: state.status,
    dateFrom: state.dateFrom,
    dateTo: state.dateTo,
    tagIds: sortedTags,
    tagMatchMode: sortedTags.length > 0 ? state.tagMatchMode : "all",
    sortBy: state.sortBy,
    sortDirection: state.sortDirection,
    page: state.page,
    pageSize: state.pageSize,
  });
}

function tradeReportQueryKey(
  state: TradeLogFilterState,
  separateSimulationAccounts: boolean,
): string {
  const sortedTags = [...state.tagIds].sort((a, b) => a - b);
  return JSON.stringify({
    accountId: state.accountId,
    instrument: state.instrument,
    status: state.status,
    dateFrom: state.dateFrom,
    dateTo: state.dateTo,
    tagIds: sortedTags,
    tagMatchMode: sortedTags.length > 0 ? state.tagMatchMode : "all",
    separateSimulationAccounts,
  });
}

function isTradeIdentityInvalidError(err: unknown): boolean {
  if (typeof err !== "object" || err === null || !("code" in err)) {
    return false;
  }
  const code = (err as IpcErrorPayload).code;
  return code === "TRADE_NOT_FOUND" || code === "TRADE_IDENTITY_MISMATCH";
}

function isInstrumentCurrencyConflictError(err: unknown): boolean {
  return (
    typeof err === "object" &&
    err !== null &&
    "code" in err &&
    (err as IpcErrorPayload).code === "INSTRUMENT_CURRENCY_CONFLICT"
  );
}

function bytesToBase64(bytes: Uint8Array): string {
  const chunkSize = 0x8000;
  let binary = "";
  for (let offset = 0; offset < bytes.length; offset += chunkSize) {
    const chunk = bytes.subarray(offset, offset + chunkSize);
    binary += String.fromCharCode(...chunk);
  }
  return btoa(binary);
}

function base64ToBytes(base64: string): Uint8Array<ArrayBuffer> {
  const binary = atob(base64);
  const buffer = new ArrayBuffer(binary.length);
  const out = new Uint8Array(buffer);
  for (let i = 0; i < binary.length; i += 1) {
    out[i] = binary.charCodeAt(i);
  }
  return out;
}

function triggerBlobDownload(fileName: string, blob: Blob) {
  if (
    typeof URL === "undefined" ||
    typeof URL.createObjectURL !== "function"
  ) {
    return;
  }
  const objectUrl = URL.createObjectURL(blob);
  const anchor = document.createElement("a");
  anchor.href = objectUrl;
  anchor.download = fileName;
  anchor.rel = "noopener";
  anchor.className = "sr-only-download-link";
  document.body.appendChild(anchor);
  anchor.click();
  anchor.remove();
  if (typeof URL.revokeObjectURL === "function") {
    URL.revokeObjectURL(objectUrl);
  }
}

async function readFileBytes(file: File): Promise<Uint8Array> {
  if (typeof file.arrayBuffer === "function") {
    return new Uint8Array(await file.arrayBuffer());
  }
  return new Promise<Uint8Array>((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => {
      if (reader.result instanceof ArrayBuffer) {
        resolve(new Uint8Array(reader.result));
      } else {
        reject(new Error("failed to read CSV file bytes"));
      }
    };
    reader.onerror = () => {
      reject(reader.error ?? new Error("failed to read CSV file bytes"));
    };
    reader.readAsArrayBuffer(file);
  });
}

export default function App() {
  const [status, setStatus] = useState<AppStatus | null>(null);
  const [journalInfo, setJournalInfo] = useState<JournalInfo | null>(null);
  const [accounts, setAccounts] = useState<AccountRecord[]>([]);
  const [instruments, setInstruments] = useState<InstrumentRecord[]>([]);
  const [includeArchived, setIncludeArchived] = useState(false);
  const [selectedAccountId, setSelectedAccountId] = useState<string>("");
  const [calculation, setCalculation] = useState<CalculationOutput | null>(
    null,
  );
  const [error, setError] = useState<string | null>(null);
  const [loading, setLoading] = useState(false);

  // Trade log & detail state (all filtering, exact decimal sorting, pagination,
  // P&L, costs, and R calculations come strictly from the Rust backend)
  const [tradeLogQuery, setTradeLogQuery] = useState<TradeLogFilterState>(
    INITIAL_TRADE_LOG_QUERY,
  );
  const [tradeLogPage, setTradeLogPage] = useState<TradeLogPage | null>(null);
  const [tradeLogError, setTradeLogError] = useState<string | null>(null);
  const [tradeLogLoading, setTradeLogLoading] = useState(false);

  // Reports state (all summary metrics, groupings, realized curves, and chart
  // scaling coordinates come strictly from the Rust backend)
  const [separateSimulationAccounts, setSeparateSimulationAccounts] =
    useState(true);
  const [tradeReport, setTradeReport] = useState<TradeReport | null>(null);
  const [loadedReportKey, setLoadedReportKey] = useState<string | null>(null);
  const [reportError, setReportError] = useState<string | null>(null);
  const [reportLoading, setReportLoading] = useState(false);
  const reportGenRef = useRef(0);
  const reportLoadedRef = useRef(false);
  const loadedReportKeyRef = useRef<string | null>(null);
  const separateSimulationRef = useRef(true);
  const [selectedTradeIdentity, setSelectedTradeIdentity] =
    useState<TradeIdentity | null>(null);
  const [selectedTrade, setSelectedTrade] = useState<Trade | null>(null);
  const [selectedTradeAnnotations, setSelectedTradeAnnotations] =
    useState<TradeAnnotations | null>(null);
  const [tradeDetailLoading, setTradeDetailLoading] = useState(false);
  const [annotationsLoading, setAnnotationsLoading] = useState(false);
  const [savingRisk, setSavingRisk] = useState(false);
  const [mutatingAnnotationCounts, setMutatingAnnotationCounts] = useState<
    Record<string, number>
  >({});
  const [tags, setTags] = useState<TagRecord[]>([]);
  const [invalidatedTradeRisks, setInvalidatedTradeRisks] = useState<
    StoredTradeRisk[]
  >([]);
  const [invalidatedRisksLoaded, setInvalidatedRisksLoaded] = useState(false);
  const [removingInvalidatedRiskKey, setRemovingInvalidatedRiskKey] = useState<
    string | null
  >(null);
  const tradeLogGenRef = useRef(0);
  const tradeDetailGenRef = useRef(0);
  const tradeLogLoadedRef = useRef(false);
  const tagsLoadedRef = useRef(false);
  const invalidatedRisksLoadedRef = useRef(false);
  const tradeLogQueryRef = useRef<TradeLogFilterState>(INITIAL_TRADE_LOG_QUERY);
  const selectedTradeIdentityRef = useRef<TradeIdentity | null>(null);
  const calculationRef = useRef<CalculationOutput | null>(null);

  // CSV import preview state (strictly read-only; all parsing, counts,
  // duplicate detection, timezone/DST checks, and simulations happen in Rust)
  const [importMappings, setImportMappings] = useState<StoredImportMapping[]>(
    [],
  );
  const [selectedMappingId, setSelectedMappingId] = useState<string>(
    "generic-executions-iso",
  );
  const [useInlineMappingJson, setUseInlineMappingJson] = useState(false);
  const [mappingJsonDraft, setMappingJsonDraft] = useState("");
  const [csvLabel, setCsvLabel] = useState("synthetic.csv");
  const [csvContent, setCsvContent] = useState("");
  const [csvRawBytesBase64, setCsvRawBytesBase64] = useState<string | null>(
    null,
  );
  const [csvByteLength, setCsvByteLength] = useState<number | null>(null);
  const [csvHasInvalidUtf8, setCsvHasInvalidUtf8] = useState(false);
  const [csvInspectResult, setCsvInspectResult] =
    useState<CsvInspectResult | null>(null);
  const [csvInspectLoading, setCsvInspectLoading] = useState(false);
  const [previewDefaultAccountId, setPreviewDefaultAccountId] = useState("");
  const [previewDefaultContract, setPreviewDefaultContract] = useState("");
  const [timezoneOverride, setTimezoneOverride] = useState("");
  const [abbreviationResolutions, setAbbreviationResolutions] = useState<
    Record<string, string>
  >({});
  const [dstResolutions, setDstResolutions] = useState<
    Record<string, DstResolutionChoice>
  >({});
  const [csvPreview, setCsvPreview] = useState<ImportPreviewResult | null>(
    null,
  );
  const [csvPreviewRequest, setCsvPreviewRequest] =
    useState<CsvImportPreviewRequest | null>(null);
  const [previewLoading, setPreviewLoading] = useState(false);
  const [confirmLoading, setConfirmLoading] = useState(false);
  const [csvFileLoading, setCsvFileLoading] = useState(false);
  const [importNotice, setImportNotice] = useState<string | null>(null);
  const [importBatches, setImportBatches] = useState<ImportBatchRecord[]>([]);
  const [includeUndoneBatches, setIncludeUndoneBatches] = useState(false);
  const [undoingBatchId, setUndoingBatchId] = useState<string | null>(null);
  const previewRequestGenRef = useRef(0);
  const inspectRequestGenRef = useRef(0);
  const csvLoadGenRef = useRef(0);

  // Backup, restore, and safe CSV export state (all backup snapshots,
  // integrity/schema verification, automatic pre-restore backups, and
  // formula-neutralized CSV generation run strictly in Rust)
  const [backups, setBackups] = useState<BackupRecord[]>([]);
  const [backupInspection, setBackupInspection] =
    useState<BackupInspection | null>(null);
  const [pendingBackupSource, setPendingBackupSource] =
    useState<BackupSource | null>(null);
  const [backupBusy, setBackupBusy] = useState(false);
  const [restoreBusy, setRestoreBusy] = useState(false);
  const [exportBusy, setExportBusy] = useState(false);
  const [csvExportDataset, setCsvExportDataset] =
    useState<CsvExportDataset>("trades");
  const [lastCsvExport, setLastCsvExport] = useState<CsvExportResult | null>(
    null,
  );
  const [backupNotice, setBackupNotice] = useState<string | null>(null);
  const [backupError, setBackupError] = useState<string | null>(null);
  const backupInspectGenRef = useRef(0);

  // Separate Demo Mode state (isolated demo SQLite database & demo backups;
  // removing demo data never deletes or modifies the user's own journal)
  const [demoStatus, setDemoStatus] = useState<DemoModeStatus | null>(null);
  const [demoBusy, setDemoBusy] = useState(false);
  const [demoNotice, setDemoNotice] = useState<string | null>(null);
  const [demoError, setDemoError] = useState<string | null>(null);
  const [workspaceEpoch, setWorkspaceEpoch] = useState(0);
  const workspaceGenRef = useRef(0);
  const activeWorkspaceEpochRef = useRef<number>(INITIAL_WORKSPACE_EPOCH);
  const workspaceEpochKnownRef = useRef(false);
  const demoBusyRef = useRef(false);
  const includeArchivedRef = useRef(false);
  const includeUndoneBatchesRef = useRef(false);
  const accountsListGenRef = useRef(0);
  const instrumentsListGenRef = useRef(0);
  const importMappingsGenRef = useRef(0);
  const importBatchesGenRef = useRef(0);
  const tagsListGenRef = useRef(0);
  const invalidatedRisksGenRef = useRef(0);

  tradeLogQueryRef.current = tradeLogQuery;
  separateSimulationRef.current = separateSimulationAccounts;
  selectedTradeIdentityRef.current = selectedTradeIdentity;
  calculationRef.current = calculation;
  includeArchivedRef.current = includeArchived;
  includeUndoneBatchesRef.current = includeUndoneBatches;

  const syncAuthoritativeWorkspaceEpoch = useCallback(
    (response?: { workspaceEpoch?: number }) => {
      if (typeof response?.workspaceEpoch === "number") {
        activeWorkspaceEpochRef.current = response.workspaceEpoch;
        workspaceEpochKnownRef.current = true;
      }
    },
    [],
  );

  const isResponseStaleForWorkspace = useCallback(
    (
      startWorkspaceGen: number,
      response?: { workspaceEpoch?: number },
    ): boolean => {
      if (workspaceGenRef.current !== startWorkspaceGen) {
        return true;
      }
      if (typeof response?.workspaceEpoch === "number") {
        if (!workspaceEpochKnownRef.current) {
          activeWorkspaceEpochRef.current = response.workspaceEpoch;
          workspaceEpochKnownRef.current = true;
          return false;
        }
        if (response.workspaceEpoch !== activeWorkspaceEpochRef.current) {
          return true;
        }
      }
      return false;
    },
    [],
  );

  const selectedTradeIdentityKey = selectedTradeIdentity
    ? tradeIdentityKey(selectedTradeIdentity)
    : null;
  const mutatingSelectedAnnotations =
    selectedTradeIdentityKey !== null &&
    (mutatingAnnotationCounts[selectedTradeIdentityKey] ?? 0) > 0;
  const anyAnnotationMutating = Object.keys(mutatingAnnotationCounts).length > 0;

  const beginAnnotationMutation = useCallback((identityKey: string) => {
    setMutatingAnnotationCounts((prev) => ({
      ...prev,
      [identityKey]: (prev[identityKey] ?? 0) + 1,
    }));
  }, []);

  const endAnnotationMutation = useCallback((identityKey: string) => {
    setMutatingAnnotationCounts((prev) => {
      const nextCount = (prev[identityKey] ?? 0) - 1;
      if (nextCount <= 0) {
        if (!(identityKey in prev)) {
          return prev;
        }
        const next = { ...prev };
        delete next[identityKey];
        return next;
      }
      return { ...prev, [identityKey]: nextCount };
    });
  }, []);

  const effectiveSelectedAccountId = accounts.some(
    (account) => account.accountId === selectedAccountId,
  )
    ? selectedAccountId
    : "";

  const invalidateInFlightPreview = useCallback(
    (clearPreviewResult: boolean) => {
      previewRequestGenRef.current += 1;
      setPreviewLoading(false);
      if (clearPreviewResult) {
        setCsvPreview(null);
        setCsvPreviewRequest(null);
      }
    },
    [],
  );

  const applyAccountsList = useCallback(
    (nextAccounts: AccountRecord[]) => {
      setAccounts(nextAccounts);
      setSelectedAccountId((current) =>
        nextAccounts.some((account) => account.accountId === current)
          ? current
          : "",
      );
      setPreviewDefaultAccountId((current) => {
        if (
          current &&
          !nextAccounts.some((account) => account.accountId === current)
        ) {
          invalidateInFlightPreview(true);
          return "";
        }
        return current;
      });
    },
    [invalidateInFlightPreview],
  );

  const fetchTradeLog = useCallback(
    async (
      nextQuery: TradeLogFilterState,
      options?: { suppressError?: boolean },
    ): Promise<boolean> => {
      const startWorkspaceGen = workspaceGenRef.current;
      const requestGen = ++tradeLogGenRef.current;
      const expectedQueryKey = tradeLogQueryKey(nextQuery);
      setTradeLogLoading(true);
      setTradeLogError(null);
      if (!options?.suppressError) {
        setError(null);
      }

      try {
        const res = await queryTrades(toIpcTradeLogQuery(nextQuery));
        if (
          isResponseStaleForWorkspace(startWorkspaceGen, res) ||
          tradeLogGenRef.current !== requestGen ||
          tradeLogQueryKey(tradeLogQueryRef.current) !== expectedQueryKey
        ) {
          return false;
        }
        if (res.data.totalPages > 0 && nextQuery.page > res.data.totalPages) {
          const clampedQuery: TradeLogFilterState = {
            ...nextQuery,
            page: res.data.totalPages,
          };
          const clampedQueryKey = tradeLogQueryKey(clampedQuery);
          tradeLogQueryRef.current = clampedQuery;
          setTradeLogQuery(clampedQuery);
          const clampedRes = await queryTrades(
            toIpcTradeLogQuery(clampedQuery),
          );
          if (
            isResponseStaleForWorkspace(startWorkspaceGen, clampedRes) ||
            tradeLogGenRef.current !== requestGen ||
            tradeLogQueryKey(tradeLogQueryRef.current) !== clampedQueryKey
          ) {
            return false;
          }
          tradeLogLoadedRef.current = true;
          setTradeLogError(null);
          setTradeLogPage(clampedRes.data);
          return true;
        }
        tradeLogLoadedRef.current = true;
        setTradeLogError(null);
        setTradeLogPage(res.data);
        return true;
      } catch (err) {
        if (
          workspaceGenRef.current !== startWorkspaceGen ||
          tradeLogGenRef.current !== requestGen ||
          tradeLogQueryKey(tradeLogQueryRef.current) !== expectedQueryKey
        ) {
          return false;
        }
        const formatted = formatIpcError(err);
        // Clear previous rows and pagination so stale results are never shown
        // under rejected or invalid filter values.
        setTradeLogPage(null);
        setTradeLogError(formatted);
        if (!options?.suppressError) {
          setError(formatted);
        }
        return false;
      } finally {
        if (
          workspaceGenRef.current === startWorkspaceGen &&
          tradeLogGenRef.current === requestGen
        ) {
          setTradeLogLoading(false);
        }
      }
    },
    [isResponseStaleForWorkspace],
  );

  const fetchReport = useCallback(
    async (
      nextQuery: TradeLogFilterState,
      separateSimulation = separateSimulationRef.current,
      options?: { suppressError?: boolean },
    ): Promise<boolean> => {
      const startWorkspaceGen = workspaceGenRef.current;
      const requestGen = ++reportGenRef.current;
      const expectedReportKey = tradeReportQueryKey(
        nextQuery,
        separateSimulation,
      );
      reportLoadedRef.current = true;
      if (loadedReportKeyRef.current !== expectedReportKey) {
        setTradeReport(null);
        setLoadedReportKey(null);
        loadedReportKeyRef.current = null;
      }
      setReportLoading(true);
      setReportError(null);
      if (!options?.suppressError) {
        setError(null);
      }

      try {
        const res = await queryReport(
          toIpcTradeReportQuery(nextQuery, separateSimulation),
        );
        if (
          isResponseStaleForWorkspace(startWorkspaceGen, res) ||
          reportGenRef.current !== requestGen ||
          tradeReportQueryKey(
            tradeLogQueryRef.current,
            separateSimulationRef.current,
          ) !== expectedReportKey
        ) {
          return false;
        }
        setReportError(null);
        setTradeReport(res.data);
        setLoadedReportKey(expectedReportKey);
        loadedReportKeyRef.current = expectedReportKey;
        return true;
      } catch (err) {
        if (
          workspaceGenRef.current !== startWorkspaceGen ||
          reportGenRef.current !== requestGen ||
          tradeReportQueryKey(
            tradeLogQueryRef.current,
            separateSimulationRef.current,
          ) !== expectedReportKey
        ) {
          return false;
        }
        const formatted = formatIpcError(err);
        setTradeReport(null);
        setLoadedReportKey(null);
        loadedReportKeyRef.current = null;
        setReportError(formatted);
        if (!options?.suppressError) {
          setError(formatted);
        }
        return false;
      } finally {
        if (
          workspaceGenRef.current === startWorkspaceGen &&
          reportGenRef.current === requestGen
        ) {
          setReportLoading(false);
        }
      }
    },
    [isResponseStaleForWorkspace],
  );

  const loadTradeDetail = useCallback(
    async (
      expectedIdentity: TradeIdentity,
      options?: { silentInvalidation?: boolean },
    ) => {
      if (demoBusyRef.current) {
        return;
      }
      const startWorkspaceGen = workspaceGenRef.current;
      const requestGen = ++tradeDetailGenRef.current;
      const targetKey = tradeIdentityKey(expectedIdentity);
      const currentKey = selectedTradeIdentityRef.current
        ? tradeIdentityKey(selectedTradeIdentityRef.current)
        : null;
      if (currentKey !== targetKey) {
        setSelectedTrade(null);
        setSelectedTradeAnnotations(null);
      }
      setSelectedTradeIdentity(expectedIdentity);
      selectedTradeIdentityRef.current = expectedIdentity;
      setTradeDetailLoading(true);
      setAnnotationsLoading(true);
      if (!options?.silentInvalidation) {
        setError(null);
      }

      try {
        const [tradeRes, annotationsRes] = await Promise.all([
          getTradeByIdentity(expectedIdentity),
          getTradeAnnotations(expectedIdentity),
        ]);
        if (
          tradeDetailGenRef.current !== requestGen ||
          isResponseStaleForWorkspace(startWorkspaceGen, tradeRes) ||
          isResponseStaleForWorkspace(startWorkspaceGen, annotationsRes)
        ) {
          return;
        }
        const actualIdentity = tradeIdentityFromTrade(tradeRes.data);
        if (
          !tradeIdentitiesEqual(actualIdentity, expectedIdentity) ||
          !tradeIdentitiesEqual(
            annotationsRes.data.tradeIdentity,
            expectedIdentity,
          )
        ) {
          setSelectedTradeIdentity(null);
          selectedTradeIdentityRef.current = null;
          setSelectedTrade(null);
          setSelectedTradeAnnotations(null);
          if (!options?.silentInvalidation) {
            setError(
              `[TRADE_IDENTITY_MISMATCH] Trade opened by '${expectedIdentity.openingFillId}' changed materially; detail closed and unsaved draft discarded.`,
            );
          }
          return;
        }
        setSelectedTrade(tradeRes.data);
        setSelectedTradeAnnotations(annotationsRes.data);
      } catch (err) {
        if (
          workspaceGenRef.current !== startWorkspaceGen ||
          tradeDetailGenRef.current !== requestGen
        ) {
          return;
        }
        if (isTradeIdentityInvalidError(err)) {
          setSelectedTradeIdentity(null);
          selectedTradeIdentityRef.current = null;
          setSelectedTrade(null);
          setSelectedTradeAnnotations(null);
          if (!options?.silentInvalidation) {
            setError(formatIpcError(err));
          }
          return;
        }
        setSelectedTrade(null);
        setSelectedTradeAnnotations(null);
        setError(formatIpcError(err));
      } finally {
        if (
          workspaceGenRef.current === startWorkspaceGen &&
          tradeDetailGenRef.current === requestGen
        ) {
          setTradeDetailLoading(false);
          setAnnotationsLoading(false);
        }
      }
    },
    [isResponseStaleForWorkspace],
  );

  const refreshTags = useCallback(async () => {
    const startWorkspaceGen = workspaceGenRef.current;
    const tagsGen = ++tagsListGenRef.current;
    const res = await listTags();
    if (
      tagsListGenRef.current !== tagsGen ||
      isResponseStaleForWorkspace(startWorkspaceGen, res)
    ) {
      return null;
    }
    tagsLoadedRef.current = true;
    setTags(res.data);
    return res.data;
  }, [isResponseStaleForWorkspace]);

  const refreshInvalidatedTradeRisks = useCallback(async () => {
    const startWorkspaceGen = workspaceGenRef.current;
    const risksGen = ++invalidatedRisksGenRef.current;
    const res = await listTradeRisks(null);
    if (
      invalidatedRisksGenRef.current !== risksGen ||
      isResponseStaleForWorkspace(startWorkspaceGen, res)
    ) {
      return;
    }
    invalidatedRisksLoadedRef.current = true;
    setInvalidatedRisksLoaded(true);
    setInvalidatedTradeRisks(res.data.filter((risk) => risk.tradeId === null));
  }, [isResponseStaleForWorkspace]);

  const invalidateInFlightInspect = useCallback(
    (clearInspectResult: boolean) => {
      inspectRequestGenRef.current += 1;
      setCsvInspectLoading(false);
      if (clearInspectResult) {
        setCsvInspectResult(null);
      }
    },
    [],
  );

  const applyInstrumentsList = useCallback(
    (nextInstruments: InstrumentRecord[]) => {
      setInstruments(nextInstruments);
      setPreviewDefaultContract((current) => {
        if (
          current &&
          !nextInstruments.some((inst) => inst.symbol === current)
        ) {
          invalidateInFlightPreview(true);
          return "";
        }
        return current;
      });
    },
    [invalidateInFlightPreview],
  );

  // In the real Tauri desktop runtime, automatically load stored accounts,
  // instruments, import mappings, import history, journal metadata, and the
  // first page of the Trade Log on startup.
  useEffect(() => {
    if (!hasTauriRuntime()) {
      return;
    }
    let cancelled = false;
    const startupWorkspaceGen = workspaceGenRef.current;
    const tradeLogGenAtStartup = tradeLogGenRef.current;
    const reportGenAtStartup = reportGenRef.current;
    const isStale = (response?: { workspaceEpoch?: number }) =>
      cancelled || isResponseStaleForWorkspace(startupWorkspaceGen, response);
    (async () => {
      const backupsPromise = listBackups()
        .then((backupsRes) => {
          if (!isStale(backupsRes)) {
            setBackups(backupsRes.data);
            setBackupError(null);
          }
        })
        .catch((err) => {
          if (!isStale()) {
            setBackups([]);
            setBackupError(formatIpcError(err));
          }
        });

      const demoStatusPromise = getDemoStatus()
        .then((demoRes) => {
          if (!isStale(demoRes)) {
            if (!demoBusyRef.current) {
              syncAuthoritativeWorkspaceEpoch(demoRes);
            }
            setDemoStatus(demoRes.data);
          }
        })
        .catch(() => {
          // Leave default user-mode view when demo status query is not mocked/available.
        });

      try {
        const [
          infoRes,
          accountsRes,
          instrumentsRes,
          mappingsRes,
          batchesRes,
          tagsRes,
        ] = await Promise.all([
          getJournalInfo(),
          listAccounts(false),
          listInstruments(),
          listImportMappings(),
          listImportBatches(false),
          listTags(),
        ]);
        if (
          isStale(infoRes) ||
          isStale(accountsRes) ||
          isStale(instrumentsRes) ||
          isStale(mappingsRes) ||
          isStale(batchesRes) ||
          isStale(tagsRes)
        ) {
          return;
        }
        if (!demoBusyRef.current) {
          syncAuthoritativeWorkspaceEpoch(infoRes);
        }
        setJournalInfo(infoRes.data);
        applyAccountsList(accountsRes.data);
        applyInstrumentsList(instrumentsRes.data);
        setImportMappings(mappingsRes.data);
        if (mappingsRes.data.length > 0) {
          const defaultMapping =
            mappingsRes.data.find(
              (m) => m.mappingId === "generic-executions-iso",
            ) ?? mappingsRes.data[0];
          setSelectedMappingId(defaultMapping.mappingId);
          setMappingJsonDraft((prev) =>
            prev ? prev : defaultMapping.mappingJson,
          );
        }
        setImportBatches(batchesRes.data);
        tagsLoadedRef.current = true;
        setTags(tagsRes.data);
      } catch (err) {
        if (!isStale()) {
          setError(formatIpcError(err));
        }
      }
      if (!isStale()) {
        const startupFetches: Array<Promise<unknown>> = [
          backupsPromise,
          demoStatusPromise,
        ];
        if (tradeLogGenRef.current === tradeLogGenAtStartup) {
          startupFetches.push(fetchTradeLog(tradeLogQueryRef.current));
        }
        if (reportGenRef.current === reportGenAtStartup) {
          startupFetches.push(
            fetchReport(
              tradeLogQueryRef.current,
              separateSimulationRef.current,
            ),
          );
        }
        await Promise.all(startupFetches);
      }
    })();
    return () => {
      cancelled = true;
    };
  }, [
    applyAccountsList,
    applyInstrumentsList,
    fetchReport,
    fetchTradeLog,
    isResponseStaleForWorkspace,
    syncAuthoritativeWorkspaceEpoch,
  ]);

  async function refreshJournal(
    showArchived = includeArchivedRef.current,
  ): Promise<AccountRecord[] | null> {
    const startWorkspaceGen = workspaceGenRef.current;
    const accountsGen = ++accountsListGenRef.current;
    const [infoRes, accountsRes] = await Promise.all([
      getJournalInfo(),
      listAccounts(showArchived),
    ]);
    if (
      accountsListGenRef.current !== accountsGen ||
      isResponseStaleForWorkspace(startWorkspaceGen, infoRes) ||
      isResponseStaleForWorkspace(startWorkspaceGen, accountsRes)
    ) {
      return null;
    }
    setJournalInfo(infoRes.data);
    applyAccountsList(accountsRes.data);
    return accountsRes.data;
  }

  async function refreshOpenTradeViews(expectedWorkspaceGen?: number) {
    const startWorkspaceGen = expectedWorkspaceGen ?? workspaceGenRef.current;
    if (workspaceGenRef.current !== startWorkspaceGen) {
      return;
    }
    if (tradeLogLoadedRef.current) {
      await fetchTradeLog(tradeLogQueryRef.current);
      if (workspaceGenRef.current !== startWorkspaceGen) {
        return;
      }
    }
    if (reportLoadedRef.current) {
      await fetchReport(
        tradeLogQueryRef.current,
        separateSimulationRef.current,
      );
      if (workspaceGenRef.current !== startWorkspaceGen) {
        return;
      }
    }
    if (selectedTradeIdentityRef.current) {
      await loadTradeDetail(selectedTradeIdentityRef.current, {
        silentInvalidation: true,
      });
      if (workspaceGenRef.current !== startWorkspaceGen) {
        return;
      }
    }
    if (tagsLoadedRef.current) {
      await refreshTags();
      if (workspaceGenRef.current !== startWorkspaceGen) {
        return;
      }
    }
    if (invalidatedRisksLoadedRef.current) {
      await refreshInvalidatedTradeRisks();
    }
  }

  async function refreshVisibleCalculationViews(
    scopeAccountId: string | null = effectiveSelectedAccountId || null,
    expectedWorkspaceGen?: number,
  ) {
    const startWorkspaceGen = expectedWorkspaceGen ?? workspaceGenRef.current;
    await refreshOpenTradeViews(startWorkspaceGen);
    if (workspaceGenRef.current !== startWorkspaceGen) {
      return;
    }
    if (calculationRef.current !== null) {
      const scopedCalc = await recalculateTrades(
        scopeAccountId,
        activeWorkspaceEpochRef.current,
      );
      if (isResponseStaleForWorkspace(startWorkspaceGen, scopedCalc)) {
        return;
      }
      setCalculation(scopedCalc.data);
    }
  }

  async function handleCheckBackend() {
    if (demoBusyRef.current) {
      return;
    }
    const startWorkspaceGen = workspaceGenRef.current;
    setLoading(true);
    setError(null);

    try {
      const response = await fetchAppStatus();
      if (workspaceGenRef.current !== startWorkspaceGen) {
        return;
      }
      setStatus(response);
      await refreshJournal(includeArchivedRef.current);
    } catch (err) {
      if (workspaceGenRef.current !== startWorkspaceGen) {
        return;
      }
      setStatus(null);
      setError(formatIpcError(err));
    } finally {
      if (workspaceGenRef.current === startWorkspaceGen) {
        setLoading(false);
      }
    }
  }

  async function handleToggleShowArchived(checked: boolean) {
    if (demoBusyRef.current) {
      return;
    }
    const startWorkspaceGen = workspaceGenRef.current;
    const accountsGen = ++accountsListGenRef.current;
    includeArchivedRef.current = checked;
    setIncludeArchived(checked);
    setError(null);
    try {
      const res = await listAccounts(checked);
      if (
        accountsListGenRef.current !== accountsGen ||
        isResponseStaleForWorkspace(startWorkspaceGen, res)
      ) {
        return;
      }
      applyAccountsList(res.data);
    } catch (err) {
      if (
        accountsListGenRef.current !== accountsGen ||
        workspaceGenRef.current !== startWorkspaceGen
      ) {
        return;
      }
      setError(formatIpcError(err));
    }
  }

  async function handleCreateAccount(
    input: CreateAccountInput,
  ): Promise<boolean> {
    if (demoBusyRef.current) {
      return false;
    }
    const startWorkspaceGen = workspaceGenRef.current;
    const expectedEpoch = activeWorkspaceEpochRef.current;
    setLoading(true);
    setError(null);

    try {
      await createAccount(input, expectedEpoch);
      if (workspaceGenRef.current !== startWorkspaceGen) {
        return false;
      }
      await refreshJournal(includeArchivedRef.current);
      return workspaceGenRef.current === startWorkspaceGen;
    } catch (err) {
      if (workspaceGenRef.current !== startWorkspaceGen) {
        return false;
      }
      setError(formatIpcError(err));
      return false;
    } finally {
      if (workspaceGenRef.current === startWorkspaceGen) {
        setLoading(false);
      }
    }
  }

  async function handleUpdateAccount(
    input: UpdateAccountInput,
  ): Promise<boolean> {
    if (demoBusyRef.current) {
      return false;
    }
    const startWorkspaceGen = workspaceGenRef.current;
    const expectedEpoch = activeWorkspaceEpochRef.current;
    setLoading(true);
    setError(null);

    try {
      await updateAccount(input, expectedEpoch);
      if (workspaceGenRef.current !== startWorkspaceGen) {
        return false;
      }
      await refreshJournal(includeArchivedRef.current);
      if (workspaceGenRef.current !== startWorkspaceGen) {
        return false;
      }
      if (reportLoadedRef.current) {
        await fetchReport(
          tradeLogQueryRef.current,
          separateSimulationRef.current,
        );
      }
      return workspaceGenRef.current === startWorkspaceGen;
    } catch (err) {
      if (workspaceGenRef.current !== startWorkspaceGen) {
        return false;
      }
      setError(formatIpcError(err));
      return false;
    } finally {
      if (workspaceGenRef.current === startWorkspaceGen) {
        setLoading(false);
      }
    }
  }

  async function handleToggleArchive(account: AccountRecord) {
    if (demoBusyRef.current) {
      return;
    }
    const startWorkspaceGen = workspaceGenRef.current;
    const expectedEpoch = activeWorkspaceEpochRef.current;
    setLoading(true);
    setError(null);

    try {
      await setAccountArchived(
        account.accountId,
        !account.isArchived,
        expectedEpoch,
      );
      if (workspaceGenRef.current !== startWorkspaceGen) {
        return;
      }
      await refreshJournal(includeArchivedRef.current);
    } catch (err) {
      if (workspaceGenRef.current !== startWorkspaceGen) {
        return;
      }
      setError(formatIpcError(err));
    } finally {
      if (workspaceGenRef.current === startWorkspaceGen) {
        setLoading(false);
      }
    }
  }

  async function handleDeleteAccount(accountId: string) {
    if (demoBusyRef.current) {
      return;
    }
    const startWorkspaceGen = workspaceGenRef.current;
    const expectedEpoch = activeWorkspaceEpochRef.current;
    setLoading(true);
    setError(null);

    try {
      await deleteAccount(accountId, expectedEpoch);
      if (workspaceGenRef.current !== startWorkspaceGen) {
        return;
      }
      if (selectedAccountId === accountId) {
        setSelectedAccountId("");
      }
      if (tradeLogQueryRef.current.accountId === accountId) {
        const nextQuery: TradeLogFilterState = {
          ...tradeLogQueryRef.current,
          accountId: "",
          page: 1,
        };
        tradeLogQueryRef.current = nextQuery;
        setTradeLogQuery(nextQuery);
        if (tradeLogLoadedRef.current) {
          await fetchTradeLog(nextQuery);
        }
        if (workspaceGenRef.current !== startWorkspaceGen) {
          return;
        }
        if (reportLoadedRef.current) {
          await fetchReport(nextQuery, separateSimulationRef.current);
        }
      }
      if (workspaceGenRef.current !== startWorkspaceGen) {
        return;
      }
      await refreshJournal(includeArchivedRef.current);
    } catch (err) {
      if (workspaceGenRef.current !== startWorkspaceGen) {
        return;
      }
      setError(formatIpcError(err));
    } finally {
      if (workspaceGenRef.current === startWorkspaceGen) {
        setLoading(false);
      }
    }
  }

  async function refreshInstruments() {
    const startWorkspaceGen = workspaceGenRef.current;
    const instGen = ++instrumentsListGenRef.current;
    const res = await listInstruments();
    if (
      instrumentsListGenRef.current !== instGen ||
      isResponseStaleForWorkspace(startWorkspaceGen, res)
    ) {
      return;
    }
    applyInstrumentsList(res.data);
  }

  async function handleLoadInstruments() {
    if (demoBusyRef.current) {
      return;
    }
    const startWorkspaceGen = workspaceGenRef.current;
    setLoading(true);
    setError(null);

    try {
      await refreshInstruments();
    } catch (err) {
      if (workspaceGenRef.current !== startWorkspaceGen) {
        return;
      }
      setError(formatIpcError(err));
    } finally {
      if (workspaceGenRef.current === startWorkspaceGen) {
        setLoading(false);
      }
    }
  }

  async function handleLoadInvalidatedTradeRisks() {
    if (demoBusyRef.current) {
      return;
    }
    const startWorkspaceGen = workspaceGenRef.current;
    setLoading(true);
    setError(null);

    try {
      await refreshInvalidatedTradeRisks();
    } catch (err) {
      if (workspaceGenRef.current !== startWorkspaceGen) {
        return;
      }
      setError(formatIpcError(err));
    } finally {
      if (workspaceGenRef.current === startWorkspaceGen) {
        setLoading(false);
      }
    }
  }

  async function handleRemoveInvalidatedTradeRisk(
    expectedIdentity: TradeIdentity,
  ) {
    if (demoBusyRef.current) {
      return;
    }
    const startWorkspaceGen = workspaceGenRef.current;
    const expectedEpoch = activeWorkspaceEpochRef.current;
    const key = tradeIdentityKey(expectedIdentity);
    setRemovingInvalidatedRiskKey(key);
    setError(null);

    try {
      await deleteInvalidatedTradeRisk(expectedIdentity, expectedEpoch);
      if (workspaceGenRef.current !== startWorkspaceGen) {
        return;
      }
      invalidatedRisksLoadedRef.current = true;
      await refreshVisibleCalculationViews(
        effectiveSelectedAccountId || null,
        startWorkspaceGen,
      );
    } catch (err) {
      if (workspaceGenRef.current !== startWorkspaceGen) {
        return;
      }
      setError(formatIpcError(err));
    } finally {
      if (workspaceGenRef.current === startWorkspaceGen) {
        setRemovingInvalidatedRiskKey(null);
      }
    }
  }

  async function handleCreateInstrument(
    input: CreateInstrumentInput,
  ): Promise<boolean> {
    if (demoBusyRef.current) {
      return false;
    }
    const startWorkspaceGen = workspaceGenRef.current;
    const expectedEpoch = activeWorkspaceEpochRef.current;
    const instGen = ++instrumentsListGenRef.current;
    setLoading(true);
    setError(null);

    try {
      await createInstrument(input, expectedEpoch);
      if (workspaceGenRef.current !== startWorkspaceGen) {
        return false;
      }
      const [instRes, infoRes] = await Promise.all([
        listInstruments(),
        getJournalInfo(),
      ]);
      if (
        instrumentsListGenRef.current !== instGen ||
        isResponseStaleForWorkspace(startWorkspaceGen, instRes) ||
        isResponseStaleForWorkspace(startWorkspaceGen, infoRes)
      ) {
        return false;
      }
      applyInstrumentsList(instRes.data);
      setJournalInfo(infoRes.data);
      return true;
    } catch (err) {
      if (workspaceGenRef.current !== startWorkspaceGen) {
        return false;
      }
      setError(formatIpcError(err));
      return false;
    } finally {
      if (workspaceGenRef.current === startWorkspaceGen) {
        setLoading(false);
      }
    }
  }

  async function handleUpdateInstrument(
    input: UpdateInstrumentInput,
  ): Promise<boolean> {
    if (demoBusyRef.current) {
      return false;
    }
    const startWorkspaceGen = workspaceGenRef.current;
    const expectedEpoch = activeWorkspaceEpochRef.current;
    const instGen = ++instrumentsListGenRef.current;
    setLoading(true);
    setError(null);

    try {
      await updateInstrument(input, expectedEpoch);
      if (workspaceGenRef.current !== startWorkspaceGen) {
        return false;
      }
      const [instRes, infoRes] = await Promise.all([
        listInstruments(),
        getJournalInfo(),
      ]);
      if (
        instrumentsListGenRef.current !== instGen ||
        isResponseStaleForWorkspace(startWorkspaceGen, instRes) ||
        isResponseStaleForWorkspace(startWorkspaceGen, infoRes)
      ) {
        return false;
      }
      applyInstrumentsList(instRes.data);
      setJournalInfo(infoRes.data);
      await refreshVisibleCalculationViews(
        effectiveSelectedAccountId || null,
        startWorkspaceGen,
      );
      return workspaceGenRef.current === startWorkspaceGen;
    } catch (err) {
      if (workspaceGenRef.current !== startWorkspaceGen) {
        return false;
      }
      setError(formatIpcError(err));
      if (isInstrumentCurrencyConflictError(err)) {
        try {
          await refreshInvalidatedTradeRisks();
        } catch {
          // Keep the primary INSTRUMENT_CURRENCY_CONFLICT error visible.
        }
      }
      return false;
    } finally {
      if (workspaceGenRef.current === startWorkspaceGen) {
        setLoading(false);
      }
    }
  }

  async function handleDeleteInstrument(symbol: string) {
    if (demoBusyRef.current) {
      return;
    }
    const startWorkspaceGen = workspaceGenRef.current;
    const expectedEpoch = activeWorkspaceEpochRef.current;
    const instGen = ++instrumentsListGenRef.current;
    setLoading(true);
    setError(null);

    try {
      await deleteInstrument(symbol, expectedEpoch);
      if (workspaceGenRef.current !== startWorkspaceGen) {
        return;
      }
      if (previewDefaultContract === symbol) {
        setPreviewDefaultContract("");
        invalidateInFlightPreview(true);
      }
      if (tradeLogQueryRef.current.instrument === symbol) {
        const nextQuery: TradeLogFilterState = {
          ...tradeLogQueryRef.current,
          instrument: "",
          page: 1,
        };
        tradeLogQueryRef.current = nextQuery;
        setTradeLogQuery(nextQuery);
        if (tradeLogLoadedRef.current) {
          await fetchTradeLog(nextQuery);
        }
        if (workspaceGenRef.current !== startWorkspaceGen) {
          return;
        }
        if (reportLoadedRef.current) {
          await fetchReport(nextQuery, separateSimulationRef.current);
        }
      }
      if (workspaceGenRef.current !== startWorkspaceGen) {
        return;
      }
      const [instRes, infoRes] = await Promise.all([
        listInstruments(),
        getJournalInfo(),
      ]);
      if (
        instrumentsListGenRef.current !== instGen ||
        isResponseStaleForWorkspace(startWorkspaceGen, instRes) ||
        isResponseStaleForWorkspace(startWorkspaceGen, infoRes)
      ) {
        return;
      }
      applyInstrumentsList(instRes.data);
      setJournalInfo(infoRes.data);
    } catch (err) {
      if (workspaceGenRef.current !== startWorkspaceGen) {
        return;
      }
      setError(formatIpcError(err));
    } finally {
      if (workspaceGenRef.current === startWorkspaceGen) {
        setLoading(false);
      }
    }
  }

  function handleTradeLogQueryChange(
    patch: Partial<TradeLogFilterState>,
    resetPage = true,
  ) {
    if (demoBusyRef.current) {
      return;
    }
    const nextQuery: TradeLogFilterState = {
      ...tradeLogQueryRef.current,
      ...patch,
      page: resetPage ? 1 : (patch.page ?? tradeLogQueryRef.current.page),
    };
    tradeLogQueryRef.current = nextQuery;
    setTradeLogQuery(nextQuery);
    void fetchTradeLog(nextQuery);
    const filterChanged =
      patch.accountId !== undefined ||
      patch.instrument !== undefined ||
      patch.status !== undefined ||
      patch.dateFrom !== undefined ||
      patch.dateTo !== undefined ||
      patch.tagIds !== undefined ||
      patch.tagMatchMode !== undefined;
    if (filterChanged && (reportLoadedRef.current || reportError !== null)) {
      void fetchReport(nextQuery, separateSimulationRef.current);
    }
  }

  function handleResetTradeLogFilters() {
    if (demoBusyRef.current) {
      return;
    }
    const nextQuery: TradeLogFilterState = {
      ...INITIAL_TRADE_LOG_QUERY,
      sortBy: tradeLogQueryRef.current.sortBy,
      sortDirection: tradeLogQueryRef.current.sortDirection,
      pageSize: tradeLogQueryRef.current.pageSize,
    };
    tradeLogQueryRef.current = nextQuery;
    setTradeLogQuery(nextQuery);
    void fetchTradeLog(nextQuery);
    if (reportLoadedRef.current || reportError !== null) {
      void fetchReport(nextQuery, separateSimulationRef.current);
    }
  }

  function handleToggleSeparateSimulation(separate: boolean) {
    if (demoBusyRef.current) {
      return;
    }
    setSeparateSimulationAccounts(separate);
    separateSimulationRef.current = separate;
    if (reportLoadedRef.current || tradeReport !== null || reportError !== null) {
      void fetchReport(tradeLogQueryRef.current, separate);
    }
  }

  function handleCloseTradeDetail() {
    tradeDetailGenRef.current += 1;
    setSelectedTradeIdentity(null);
    selectedTradeIdentityRef.current = null;
    setSelectedTrade(null);
    setSelectedTradeAnnotations(null);
    setTradeDetailLoading(false);
    setAnnotationsLoading(false);
  }

  async function handleLoadTags() {
    if (demoBusyRef.current) {
      return;
    }
    const startWorkspaceGen = workspaceGenRef.current;
    setLoading(true);
    setError(null);
    try {
      await refreshTags();
    } catch (err) {
      if (workspaceGenRef.current !== startWorkspaceGen) {
        return;
      }
      setError(formatIpcError(err));
    } finally {
      if (workspaceGenRef.current === startWorkspaceGen) {
        setLoading(false);
      }
    }
  }

  async function handleCreateTag(input: CreateTagInput): Promise<boolean> {
    if (demoBusyRef.current) {
      return false;
    }
    const startWorkspaceGen = workspaceGenRef.current;
    const expectedEpoch = activeWorkspaceEpochRef.current;
    setLoading(true);
    setError(null);
    try {
      await createTag(input, expectedEpoch);
      if (workspaceGenRef.current !== startWorkspaceGen) {
        return false;
      }
      await refreshTags();
      return workspaceGenRef.current === startWorkspaceGen;
    } catch (err) {
      if (workspaceGenRef.current !== startWorkspaceGen) {
        return false;
      }
      setError(formatIpcError(err));
      return false;
    } finally {
      if (workspaceGenRef.current === startWorkspaceGen) {
        setLoading(false);
      }
    }
  }

  async function handleRenameTag(input: RenameTagInput): Promise<boolean> {
    if (demoBusyRef.current) {
      return false;
    }
    const startWorkspaceGen = workspaceGenRef.current;
    const expectedEpoch = activeWorkspaceEpochRef.current;
    setLoading(true);
    setError(null);
    try {
      await renameTag(input, expectedEpoch);
      if (workspaceGenRef.current !== startWorkspaceGen) {
        return false;
      }
      await refreshTags();
      if (workspaceGenRef.current !== startWorkspaceGen) {
        return false;
      }
      if (tradeLogLoadedRef.current) {
        await fetchTradeLog(tradeLogQueryRef.current);
      }
      if (workspaceGenRef.current !== startWorkspaceGen) {
        return false;
      }
      if (reportLoadedRef.current) {
        await fetchReport(
          tradeLogQueryRef.current,
          separateSimulationRef.current,
        );
      }
      if (workspaceGenRef.current !== startWorkspaceGen) {
        return false;
      }
      if (selectedTradeIdentityRef.current) {
        await loadTradeDetail(selectedTradeIdentityRef.current, {
          silentInvalidation: true,
        });
      }
      return workspaceGenRef.current === startWorkspaceGen;
    } catch (err) {
      if (workspaceGenRef.current !== startWorkspaceGen) {
        return false;
      }
      setError(formatIpcError(err));
      return false;
    } finally {
      if (workspaceGenRef.current === startWorkspaceGen) {
        setLoading(false);
      }
    }
  }

  async function handleDeleteTag(tagId: number) {
    if (demoBusyRef.current) {
      return;
    }
    const startWorkspaceGen = workspaceGenRef.current;
    const expectedEpoch = activeWorkspaceEpochRef.current;
    setLoading(true);
    setError(null);
    try {
      await deleteTag(tagId, expectedEpoch);
      if (workspaceGenRef.current !== startWorkspaceGen) {
        return;
      }
      await refreshTags();
      if (workspaceGenRef.current !== startWorkspaceGen) {
        return;
      }
      let queryToFetch = tradeLogQueryRef.current;
      if (queryToFetch.tagIds.includes(tagId)) {
        queryToFetch = {
          ...queryToFetch,
          tagIds: queryToFetch.tagIds.filter((id) => id !== tagId),
          page: 1,
        };
        tradeLogQueryRef.current = queryToFetch;
        setTradeLogQuery(queryToFetch);
      }
      if (tradeLogLoadedRef.current) {
        await fetchTradeLog(queryToFetch);
      }
      if (workspaceGenRef.current !== startWorkspaceGen) {
        return;
      }
      if (reportLoadedRef.current) {
        await fetchReport(queryToFetch, separateSimulationRef.current);
      }
      if (workspaceGenRef.current !== startWorkspaceGen) {
        return;
      }
      if (selectedTradeIdentityRef.current) {
        await loadTradeDetail(selectedTradeIdentityRef.current, {
          silentInvalidation: true,
        });
      }
    } catch (err) {
      if (workspaceGenRef.current !== startWorkspaceGen) {
        return;
      }
      setError(formatIpcError(err));
    } finally {
      if (workspaceGenRef.current === startWorkspaceGen) {
        setLoading(false);
      }
    }
  }

  function handleToggleTagFilterFromManagement(tagId: number) {
    if (demoBusyRef.current) {
      return;
    }
    const current = tradeLogQueryRef.current;
    const exists = current.tagIds.includes(tagId);
    const nextTagIds = exists
      ? current.tagIds.filter((id) => id !== tagId)
      : [...current.tagIds, tagId];
    handleTradeLogQueryChange({ tagIds: nextTagIds }, true);
  }

  async function handleAttachTag(input: TradeTagMutationInput) {
    if (demoBusyRef.current) {
      return;
    }
    const startWorkspaceGen = workspaceGenRef.current;
    const expectedEpoch = activeWorkspaceEpochRef.current;
    const targetIdentity = input.expectedIdentity;
    const targetKey = tradeIdentityKey(targetIdentity);
    const detailGenAtStart = tradeDetailGenRef.current;

    if (
      !tradeIdentitiesEqual(selectedTradeIdentityRef.current, targetIdentity)
    ) {
      setError(
        `[TRADE_IDENTITY_MISMATCH] Trade opened by '${targetIdentity.openingFillId}' is no longer selected; tag attach was rejected.`,
      );
      return;
    }

    beginAnnotationMutation(targetKey);
    setError(null);
    try {
      const res = await attachTradeTag(input, expectedEpoch);
      if (isResponseStaleForWorkspace(startWorkspaceGen, res)) {
        return;
      }
      const isStillDisplayedTrade =
        tradeDetailGenRef.current === detailGenAtStart &&
        tradeIdentitiesEqual(selectedTradeIdentityRef.current, targetIdentity);
      if (
        isStillDisplayedTrade &&
        tradeIdentitiesEqual(res.data.tradeIdentity, targetIdentity)
      ) {
        setSelectedTradeAnnotations(res.data);
      }
      if (tagsLoadedRef.current) {
        await refreshTags();
      }
      if (workspaceGenRef.current !== startWorkspaceGen) {
        return;
      }
      if (tradeLogLoadedRef.current) {
        await fetchTradeLog(tradeLogQueryRef.current);
      }
      if (workspaceGenRef.current !== startWorkspaceGen) {
        return;
      }
      if (reportLoadedRef.current) {
        await fetchReport(
          tradeLogQueryRef.current,
          separateSimulationRef.current,
        );
      }
    } catch (err) {
      if (workspaceGenRef.current !== startWorkspaceGen) {
        return;
      }
      const isStillDisplayedTrade =
        tradeDetailGenRef.current === detailGenAtStart &&
        tradeIdentitiesEqual(selectedTradeIdentityRef.current, targetIdentity);
      if (isTradeIdentityInvalidError(err)) {
        if (isStillDisplayedTrade) {
          handleCloseTradeDetail();
        }
        await refreshOpenTradeViews(startWorkspaceGen);
      }
      setError(formatIpcError(err));
    } finally {
      if (workspaceGenRef.current === startWorkspaceGen) {
        endAnnotationMutation(targetKey);
      }
    }
  }

  async function handleDetachTag(input: TradeTagMutationInput) {
    if (demoBusyRef.current) {
      return;
    }
    const startWorkspaceGen = workspaceGenRef.current;
    const expectedEpoch = activeWorkspaceEpochRef.current;
    const targetIdentity = input.expectedIdentity;
    const targetKey = tradeIdentityKey(targetIdentity);
    const detailGenAtStart = tradeDetailGenRef.current;

    if (
      !tradeIdentitiesEqual(selectedTradeIdentityRef.current, targetIdentity)
    ) {
      setError(
        `[TRADE_IDENTITY_MISMATCH] Trade opened by '${targetIdentity.openingFillId}' is no longer selected; tag removal was rejected.`,
      );
      return;
    }

    beginAnnotationMutation(targetKey);
    setError(null);
    try {
      const res = await detachTradeTag(input, expectedEpoch);
      if (isResponseStaleForWorkspace(startWorkspaceGen, res)) {
        return;
      }
      const isStillDisplayedTrade =
        tradeDetailGenRef.current === detailGenAtStart &&
        tradeIdentitiesEqual(selectedTradeIdentityRef.current, targetIdentity);
      if (
        isStillDisplayedTrade &&
        tradeIdentitiesEqual(res.data.tradeIdentity, targetIdentity)
      ) {
        setSelectedTradeAnnotations(res.data);
      }
      if (tagsLoadedRef.current) {
        await refreshTags();
      }
      if (workspaceGenRef.current !== startWorkspaceGen) {
        return;
      }
      if (tradeLogLoadedRef.current) {
        await fetchTradeLog(tradeLogQueryRef.current);
      }
      if (workspaceGenRef.current !== startWorkspaceGen) {
        return;
      }
      if (reportLoadedRef.current) {
        await fetchReport(
          tradeLogQueryRef.current,
          separateSimulationRef.current,
        );
      }
    } catch (err) {
      if (workspaceGenRef.current !== startWorkspaceGen) {
        return;
      }
      const isStillDisplayedTrade =
        tradeDetailGenRef.current === detailGenAtStart &&
        tradeIdentitiesEqual(selectedTradeIdentityRef.current, targetIdentity);
      if (isTradeIdentityInvalidError(err)) {
        if (isStillDisplayedTrade) {
          handleCloseTradeDetail();
        }
        await refreshOpenTradeViews(startWorkspaceGen);
      }
      setError(formatIpcError(err));
    } finally {
      if (workspaceGenRef.current === startWorkspaceGen) {
        endAnnotationMutation(targetKey);
      }
    }
  }

  async function handleSaveNote(input: SetTradeNoteInput) {
    if (demoBusyRef.current) {
      return;
    }
    const startWorkspaceGen = workspaceGenRef.current;
    const expectedEpoch = activeWorkspaceEpochRef.current;
    const targetIdentity = input.expectedIdentity;
    const targetKey = tradeIdentityKey(targetIdentity);
    const detailGenAtStart = tradeDetailGenRef.current;

    if (
      !tradeIdentitiesEqual(selectedTradeIdentityRef.current, targetIdentity)
    ) {
      setError(
        `[TRADE_IDENTITY_MISMATCH] Trade opened by '${targetIdentity.openingFillId}' is no longer selected; note save was rejected.`,
      );
      return;
    }

    beginAnnotationMutation(targetKey);
    setError(null);
    try {
      const res = await setTradeNote(input, expectedEpoch);
      if (isResponseStaleForWorkspace(startWorkspaceGen, res)) {
        return;
      }
      const noteMatchesTarget =
        res.data.accountId === targetIdentity.accountId &&
        res.data.contract === targetIdentity.contract &&
        res.data.openingFillId === targetIdentity.openingFillId;
      const isStillDisplayedTrade =
        tradeDetailGenRef.current === detailGenAtStart &&
        tradeIdentitiesEqual(selectedTradeIdentityRef.current, targetIdentity);
      if (isStillDisplayedTrade && noteMatchesTarget) {
        setSelectedTradeAnnotations((prev) => {
          if (
            prev !== null &&
            !tradeIdentitiesEqual(prev.tradeIdentity, targetIdentity)
          ) {
            return prev;
          }
          return {
            tradeIdentity: targetIdentity,
            tags: prev?.tags ?? [],
            note: res.data,
          };
        });
      }
      if (tradeLogLoadedRef.current) {
        await fetchTradeLog(tradeLogQueryRef.current);
      }
    } catch (err) {
      if (workspaceGenRef.current !== startWorkspaceGen) {
        return;
      }
      const isStillDisplayedTrade =
        tradeDetailGenRef.current === detailGenAtStart &&
        tradeIdentitiesEqual(selectedTradeIdentityRef.current, targetIdentity);
      if (isTradeIdentityInvalidError(err)) {
        if (isStillDisplayedTrade) {
          handleCloseTradeDetail();
        }
        await refreshOpenTradeViews(startWorkspaceGen);
      }
      setError(formatIpcError(err));
    } finally {
      if (workspaceGenRef.current === startWorkspaceGen) {
        endAnnotationMutation(targetKey);
      }
    }
  }

  async function handleDeleteNote(expectedIdentity: TradeIdentity) {
    if (demoBusyRef.current) {
      return;
    }
    const startWorkspaceGen = workspaceGenRef.current;
    const expectedEpoch = activeWorkspaceEpochRef.current;
    const targetIdentity = expectedIdentity;
    const targetKey = tradeIdentityKey(targetIdentity);
    const detailGenAtStart = tradeDetailGenRef.current;

    if (
      !tradeIdentitiesEqual(selectedTradeIdentityRef.current, targetIdentity)
    ) {
      setError(
        `[TRADE_IDENTITY_MISMATCH] Trade opened by '${targetIdentity.openingFillId}' is no longer selected; note deletion was rejected.`,
      );
      return;
    }

    beginAnnotationMutation(targetKey);
    setError(null);
    try {
      const res = await deleteTradeNote(targetIdentity, expectedEpoch);
      if (isResponseStaleForWorkspace(startWorkspaceGen, res)) {
        return;
      }
      const isStillDisplayedTrade =
        tradeDetailGenRef.current === detailGenAtStart &&
        tradeIdentitiesEqual(selectedTradeIdentityRef.current, targetIdentity);
      if (isStillDisplayedTrade) {
        setSelectedTradeAnnotations((prev) =>
          prev && tradeIdentitiesEqual(prev.tradeIdentity, targetIdentity)
            ? { ...prev, note: null }
            : prev,
        );
      }
      if (tradeLogLoadedRef.current) {
        await fetchTradeLog(tradeLogQueryRef.current);
      }
    } catch (err) {
      if (workspaceGenRef.current !== startWorkspaceGen) {
        return;
      }
      const isStillDisplayedTrade =
        tradeDetailGenRef.current === detailGenAtStart &&
        tradeIdentitiesEqual(selectedTradeIdentityRef.current, targetIdentity);
      if (isTradeIdentityInvalidError(err)) {
        if (isStillDisplayedTrade) {
          handleCloseTradeDetail();
        }
        await refreshOpenTradeViews(startWorkspaceGen);
      }
      setError(formatIpcError(err));
    } finally {
      if (workspaceGenRef.current === startWorkspaceGen) {
        endAnnotationMutation(targetKey);
      }
    }
  }

  async function handleSetTradeRisk(input: TradeRiskInput) {
    if (demoBusyRef.current) {
      return;
    }
    const startWorkspaceGen = workspaceGenRef.current;
    const expectedEpoch = activeWorkspaceEpochRef.current;
    const expectedIdentity = input.expectedIdentity;
    const detailGenAtStart = tradeDetailGenRef.current;
    setSavingRisk(true);
    setError(null);

    try {
      if (
        !tradeIdentitiesEqual(
          selectedTradeIdentityRef.current,
          expectedIdentity,
        )
      ) {
        setError(
          `[TRADE_IDENTITY_MISMATCH] Trade opened by '${expectedIdentity.openingFillId}' is no longer selected; risk change was rejected.`,
        );
        return;
      }
      await setTradeRisk(input, expectedEpoch);
      if (workspaceGenRef.current !== startWorkspaceGen) {
        return;
      }
      await refreshVisibleCalculationViews(
        effectiveSelectedAccountId || null,
        startWorkspaceGen,
      );
    } catch (err) {
      if (workspaceGenRef.current !== startWorkspaceGen) {
        return;
      }
      if (
        isTradeIdentityInvalidError(err) &&
        tradeDetailGenRef.current === detailGenAtStart &&
        tradeIdentitiesEqual(selectedTradeIdentityRef.current, expectedIdentity)
      ) {
        handleCloseTradeDetail();
        await refreshVisibleCalculationViews(
          effectiveSelectedAccountId || null,
          startWorkspaceGen,
        );
      }
      setError(formatIpcError(err));
    } finally {
      if (workspaceGenRef.current === startWorkspaceGen) {
        setSavingRisk(false);
      }
    }
  }

  async function handleDeleteTradeRisk(expectedIdentity: TradeIdentity) {
    if (demoBusyRef.current) {
      return;
    }
    const startWorkspaceGen = workspaceGenRef.current;
    const expectedEpoch = activeWorkspaceEpochRef.current;
    const detailGenAtStart = tradeDetailGenRef.current;
    setSavingRisk(true);
    setError(null);

    try {
      if (
        !tradeIdentitiesEqual(
          selectedTradeIdentityRef.current,
          expectedIdentity,
        )
      ) {
        setError(
          `[TRADE_IDENTITY_MISMATCH] Trade opened by '${expectedIdentity.openingFillId}' is no longer selected; risk clear was rejected.`,
        );
        return;
      }
      await deleteTradeRisk(expectedIdentity, expectedEpoch);
      if (workspaceGenRef.current !== startWorkspaceGen) {
        return;
      }
      await refreshVisibleCalculationViews(
        effectiveSelectedAccountId || null,
        startWorkspaceGen,
      );
    } catch (err) {
      if (workspaceGenRef.current !== startWorkspaceGen) {
        return;
      }
      if (
        isTradeIdentityInvalidError(err) &&
        tradeDetailGenRef.current === detailGenAtStart &&
        tradeIdentitiesEqual(selectedTradeIdentityRef.current, expectedIdentity)
      ) {
        handleCloseTradeDetail();
        await refreshVisibleCalculationViews(
          effectiveSelectedAccountId || null,
          startWorkspaceGen,
        );
      }
      setError(formatIpcError(err));
    } finally {
      if (workspaceGenRef.current === startWorkspaceGen) {
        setSavingRisk(false);
      }
    }
  }

  async function handleRecalculate() {
    if (demoBusyRef.current) {
      return;
    }
    const startWorkspaceGen = workspaceGenRef.current;
    const expectedEpoch = activeWorkspaceEpochRef.current;
    setLoading(true);
    setError(null);

    try {
      const filterAccount = effectiveSelectedAccountId || null;
      const result = await recalculateTrades(filterAccount, expectedEpoch);
      if (isResponseStaleForWorkspace(startWorkspaceGen, result)) {
        return;
      }
      setCalculation(result.data);
      const infoRes = await getJournalInfo();
      if (isResponseStaleForWorkspace(startWorkspaceGen, infoRes)) {
        return;
      }
      setJournalInfo(infoRes.data);
      await refreshOpenTradeViews(startWorkspaceGen);
    } catch (err) {
      if (workspaceGenRef.current !== startWorkspaceGen) {
        return;
      }
      setError(formatIpcError(err));
    } finally {
      if (workspaceGenRef.current === startWorkspaceGen) {
        setLoading(false);
      }
    }
  }

  function resetPreviewAndAnswers() {
    invalidateInFlightPreview(true);
    setTimezoneOverride("");
    setAbbreviationResolutions({});
    setDstResolutions({});
  }

  async function refreshImportMappings() {
    const startWorkspaceGen = workspaceGenRef.current;
    const mappingsGen = ++importMappingsGenRef.current;
    const res = await listImportMappings();
    if (
      importMappingsGenRef.current !== mappingsGen ||
      isResponseStaleForWorkspace(startWorkspaceGen, res)
    ) {
      return;
    }
    setImportMappings(res.data);
    if (res.data.length > 0) {
      const current = res.data.find((m) => m.mappingId === selectedMappingId);
      const chosen = current ?? res.data[0];
      if (!current && chosen.mappingId !== selectedMappingId) {
        resetPreviewAndAnswers();
      }
      setSelectedMappingId(chosen.mappingId);
      setMappingJsonDraft((prev) => (prev ? prev : chosen.mappingJson));
    }
  }

  async function handleLoadImportMappings() {
    if (demoBusyRef.current) {
      return;
    }
    const startWorkspaceGen = workspaceGenRef.current;
    setLoading(true);
    setError(null);

    try {
      await refreshImportMappings();
    } catch (err) {
      if (workspaceGenRef.current !== startWorkspaceGen) {
        return;
      }
      setError(formatIpcError(err));
    } finally {
      if (workspaceGenRef.current === startWorkspaceGen) {
        setLoading(false);
      }
    }
  }

  function mappingJsonForId(mappingId: string): string {
    const found = importMappings.find((m) => m.mappingId === mappingId);
    if (found) {
      return found.mappingJson;
    }
    return stringifyMappingProfile(createBuiltinStarterProfile(mappingId));
  }

  function activeMappingJsonOrStarter(): string {
    if (mappingJsonDraft.trim()) {
      return mappingJsonDraft;
    }
    return mappingJsonForId(selectedMappingId);
  }

  function activeCsvFormatConfig(): CsvFormatConfig {
    const rawJson = useInlineMappingJson
      ? activeMappingJsonOrStarter()
      : mappingJsonForId(selectedMappingId);
    const parsed = parseMappingProfileJson(rawJson).profile;
    return (
      parsed?.csv ?? createBuiltinStarterProfile(selectedMappingId).csv
    );
  }

  function handleSelectMapping(mappingId: string) {
    setSelectedMappingId(mappingId);
    setMappingJsonDraft(mappingJsonForId(mappingId));
    resetPreviewAndAnswers();
  }

  function handleToggleInlineMapping(checked: boolean) {
    if (checked && !mappingJsonDraft.trim()) {
      setMappingJsonDraft(mappingJsonForId(selectedMappingId));
    }
    setUseInlineMappingJson(checked);
    resetPreviewAndAnswers();
  }

  function handleUnmapAccountToUseTarget() {
    const previewMapping = csvPreviewRequest?.mapping;
    const baseJson =
      previewMapping?.kind === "inlineJson"
        ? previewMapping.mappingJson
        : previewMapping?.kind === "byId"
          ? mappingJsonForId(previewMapping.mappingId)
          : useInlineMappingJson
            ? activeMappingJsonOrStarter()
            : mappingJsonForId(selectedMappingId);
    const parsed = parseMappingProfileJson(baseJson).profile;
    if (!parsed) {
      setUseInlineMappingJson(true);
      return;
    }
    const updated =
      parsed.rowMode === "execution"
        ? { ...parsed, columns: { ...parsed.columns, accountId: null } }
        : { ...parsed, columns: { ...parsed.columns, accountId: null } };
    setMappingJsonDraft(stringifyMappingProfile(updated));
    setUseInlineMappingJson(true);
    resetPreviewAndAnswers();
  }

  async function runInspectCsvSource(
    source:
      | { kind: "inlineText"; label: string; content: string }
      | { kind: "inlineBytes"; label: string; bytesBase64: string },
    csvFormat?: CsvFormatConfig,
  ) {
    const startWorkspaceGen = workspaceGenRef.current;
    const requestGen = ++inspectRequestGenRef.current;
    setCsvInspectLoading(true);
    setError(null);
    try {
      const response = await inspectCsvSource({
        source,
        options: {
          csv: csvFormat ?? activeCsvFormatConfig(),
          maxSampleRows: 5,
        },
      });
      if (
        inspectRequestGenRef.current !== requestGen ||
        isResponseStaleForWorkspace(startWorkspaceGen, response)
      ) {
        return;
      }
      setCsvInspectResult(response.data);
    } catch (err) {
      if (
        inspectRequestGenRef.current !== requestGen ||
        workspaceGenRef.current !== startWorkspaceGen
      ) {
        return;
      }
      setCsvInspectResult(null);
      setError(formatIpcError(err));
    } finally {
      if (
        inspectRequestGenRef.current === requestGen &&
        workspaceGenRef.current === startWorkspaceGen
      ) {
        setCsvInspectLoading(false);
      }
    }
  }

  async function handleInspectCurrentCsv(csvFormat?: CsvFormatConfig) {
    const label = csvLabel.trim() || "synthetic.csv";
    const source =
      csvRawBytesBase64 !== null
        ? {
            kind: "inlineBytes" as const,
            label,
            bytesBase64: csvRawBytesBase64,
          }
        : {
            kind: "inlineText" as const,
            label,
            content: csvContent,
          };
    await runInspectCsvSource(source, csvFormat);
  }

  async function handleSaveCustomMapping() {
    if (demoBusyRef.current) {
      return;
    }
    const startWorkspaceGen = workspaceGenRef.current;
    const expectedEpoch = activeWorkspaceEpochRef.current;
    invalidateInFlightPreview(true);
    setLoading(true);
    setError(null);

    try {
      const saved = await saveImportMapping(
        { mappingJson: mappingJsonDraft },
        expectedEpoch,
      );
      if (isResponseStaleForWorkspace(startWorkspaceGen, saved)) {
        return;
      }
      await refreshImportMappings();
      if (workspaceGenRef.current !== startWorkspaceGen) {
        return;
      }
      setSelectedMappingId(saved.data.mappingId);
      setMappingJsonDraft(saved.data.mappingJson);
      setUseInlineMappingJson(false);
      setImportNotice(
        `Saved column mapping '${saved.data.name}' (${saved.data.mappingId}).`,
      );
      resetPreviewAndAnswers();
    } catch (err) {
      if (workspaceGenRef.current !== startWorkspaceGen) {
        return;
      }
      setError(formatIpcError(err));
    } finally {
      if (workspaceGenRef.current === startWorkspaceGen) {
        setLoading(false);
      }
    }
  }

  async function handleDeleteCustomMapping(mappingId: string) {
    if (demoBusyRef.current) {
      return;
    }
    const startWorkspaceGen = workspaceGenRef.current;
    const expectedEpoch = activeWorkspaceEpochRef.current;
    invalidateInFlightPreview(true);
    setLoading(true);
    setError(null);

    try {
      await deleteImportMapping(mappingId, expectedEpoch);
      if (workspaceGenRef.current !== startWorkspaceGen) {
        return;
      }
      await refreshImportMappings();
      if (workspaceGenRef.current !== startWorkspaceGen) {
        return;
      }
      setImportNotice(`Deleted saved column mapping '${mappingId}'.`);
      resetPreviewAndAnswers();
    } catch (err) {
      if (workspaceGenRef.current !== startWorkspaceGen) {
        return;
      }
      setError(formatIpcError(err));
    } finally {
      if (workspaceGenRef.current === startWorkspaceGen) {
        setLoading(false);
      }
    }
  }

  async function loadSelectedCsvFile(file: File) {
    const loadGen = ++csvLoadGenRef.current;
    setError(null);
    setImportNotice(null);
    resetPreviewAndAnswers();
    invalidateInFlightInspect(true);
    setCsvLabel(file.name);
    setCsvContent("");
    setCsvRawBytesBase64(null);
    setCsvByteLength(null);
    setCsvHasInvalidUtf8(false);
    if (file.size === 0) {
      setCsvFileLoading(false);
      setError("[EMPTY_INPUT] Selected CSV file is empty (0 bytes).");
      return;
    }
    if (file.size > DEFAULT_MAX_CSV_BYTES) {
      setCsvFileLoading(false);
      setError(
        `[FILE_TOO_LARGE] Selected CSV (${file.size} bytes) exceeds the ${DEFAULT_MAX_CSV_BYTES}-byte limit.`,
      );
      return;
    }
    setCsvFileLoading(true);
    try {
      const bytes = await readFileBytes(file);
      if (csvLoadGenRef.current !== loadGen) {
        return;
      }
      if (bytes.byteLength === 0) {
        setError("[EMPTY_INPUT] Selected CSV file is empty (0 bytes).");
        return;
      }
      if (bytes.byteLength > DEFAULT_MAX_CSV_BYTES) {
        setError(
          `[FILE_TOO_LARGE] Selected CSV (${bytes.byteLength} bytes) exceeds the ${DEFAULT_MAX_CSV_BYTES}-byte limit.`,
        );
        return;
      }
      const rawBase64 = bytesToBase64(bytes);
      setCsvLabel(file.name);
      setCsvRawBytesBase64(rawBase64);
      setCsvByteLength(bytes.byteLength);
      try {
        const decoded = new TextDecoder("utf-8", { fatal: true }).decode(bytes);
        setCsvContent(decoded);
        setCsvHasInvalidUtf8(false);
      } catch {
        // Preserve the exact raw bytes for Rust line-level UTF-8 validation instead of
        // replacing invalid bytes with U+FFFD replacement characters.
        setCsvContent("");
        setCsvHasInvalidUtf8(true);
      }
      resetPreviewAndAnswers();
      if (hasTauriRuntime()) {
        void runInspectCsvSource(
          { kind: "inlineBytes", label: file.name, bytesBase64: rawBase64 },
          activeCsvFormatConfig(),
        );
      }
    } catch (err) {
      if (csvLoadGenRef.current !== loadGen) {
        return;
      }
      setError(formatIpcError(err));
    } finally {
      if (csvLoadGenRef.current === loadGen) {
        setCsvFileLoading(false);
      }
    }
  }

  async function handleCsvFileSelected(event: ChangeEvent<HTMLInputElement>) {
    const file = event.target.files?.[0];
    if (!file) {
      return;
    }
    await loadSelectedCsvFile(file);
  }

  function handleClearCsv() {
    csvLoadGenRef.current += 1;
    setCsvFileLoading(false);
    setCsvLabel("synthetic.csv");
    setCsvContent("");
    setCsvRawBytesBase64(null);
    setCsvByteLength(null);
    setCsvHasInvalidUtf8(false);
    invalidateInFlightInspect(true);
    resetPreviewAndAnswers();
    setImportNotice(null);
  }

  function handleDiscardPreview() {
    invalidateInFlightPreview(true);
    setImportNotice(
      "Import preview discarded. No changes were written to the database.",
    );
  }

  async function handleRunCsvPreview(
    overrides?: {
      timezoneOverride?: string;
      abbreviationResolutions?: Record<string, string>;
      dstResolutions?: Record<string, DstResolutionChoice>;
    },
  ) {
    const startWorkspaceGen = workspaceGenRef.current;
    const requestGen = ++previewRequestGenRef.current;
    setPreviewLoading(true);
    setError(null);

    const activeTz = overrides?.timezoneOverride ?? timezoneOverride;
    const activeAbbrevs =
      overrides?.abbreviationResolutions ?? abbreviationResolutions;
    const activeDst = overrides?.dstResolutions ?? dstResolutions;
    const sanitizedAbbrevs: Record<string, string> = {};
    for (const [abbr, value] of Object.entries(activeAbbrevs)) {
      const trimmed = value.trim();
      if (trimmed) {
        sanitizedAbbrevs[abbr] = trimmed;
      }
    }
    const sanitizedDst: Record<string, DstResolutionChoice> = {};
    for (const [questionId, choice] of Object.entries(activeDst)) {
      if (choice) {
        sanitizedDst[questionId] = choice;
      }
    }
    const label = csvLabel.trim() || "synthetic.csv";
    const requestPayload: CsvImportPreviewRequest = {
      source:
        csvRawBytesBase64 !== null
          ? {
              kind: "inlineBytes",
              label,
              bytesBase64: csvRawBytesBase64,
            }
          : {
              kind: "inlineText",
              label,
              content: csvContent,
            },
      mapping: useInlineMappingJson
        ? { kind: "inlineJson", mappingJson: mappingJsonDraft }
        : { kind: "byId", mappingId: selectedMappingId },
      options: {
        defaultAccountId: previewDefaultAccountId || null,
        ...(previewDefaultContract
          ? { defaultContract: previewDefaultContract }
          : {}),
        timezoneOverride: activeTz.trim() ? activeTz.trim() : null,
        abbreviationResolutions: sanitizedAbbrevs,
        dstResolutions: sanitizedDst,
        includeCalcSimulation: true,
      },
    };

    try {
      setImportNotice(null);
      const response = await previewCsvImport(requestPayload);
      if (
        previewRequestGenRef.current !== requestGen ||
        isResponseStaleForWorkspace(startWorkspaceGen, response)
      ) {
        return;
      }
      setCsvPreview(response.data);
      setCsvPreviewRequest(requestPayload);
    } catch (err) {
      if (
        previewRequestGenRef.current !== requestGen ||
        workspaceGenRef.current !== startWorkspaceGen
      ) {
        return;
      }
      setError(formatIpcError(err));
    } finally {
      if (
        previewRequestGenRef.current === requestGen &&
        workspaceGenRef.current === startWorkspaceGen
      ) {
        setPreviewLoading(false);
      }
    }
  }

  async function refreshImportBatches(
    showUndone = includeUndoneBatchesRef.current,
    expectedWorkspaceGen?: number,
  ) {
    const startWorkspaceGen = expectedWorkspaceGen ?? workspaceGenRef.current;
    const batchesGen = ++importBatchesGenRef.current;
    const res = await listImportBatches(showUndone);
    if (
      importBatchesGenRef.current !== batchesGen ||
      isResponseStaleForWorkspace(startWorkspaceGen, res)
    ) {
      return;
    }
    setImportBatches(res.data);
  }

  async function handleLoadImportBatches() {
    if (demoBusyRef.current) {
      return;
    }
    const startWorkspaceGen = workspaceGenRef.current;
    setLoading(true);
    setError(null);
    try {
      await refreshImportBatches(
        includeUndoneBatchesRef.current,
        startWorkspaceGen,
      );
    } catch (err) {
      if (workspaceGenRef.current !== startWorkspaceGen) {
        return;
      }
      setError(formatIpcError(err));
    } finally {
      if (workspaceGenRef.current === startWorkspaceGen) {
        setLoading(false);
      }
    }
  }

  async function handleToggleShowUndoneBatches(checked: boolean) {
    if (demoBusyRef.current) {
      return;
    }
    const startWorkspaceGen = workspaceGenRef.current;
    includeUndoneBatchesRef.current = checked;
    setIncludeUndoneBatches(checked);
    setError(null);
    try {
      await refreshImportBatches(checked, startWorkspaceGen);
    } catch (err) {
      if (workspaceGenRef.current !== startWorkspaceGen) {
        return;
      }
      setError(formatIpcError(err));
    }
  }

  async function handleConfirmCsvImport() {
    if (
      demoBusyRef.current ||
      !csvPreview ||
      !csvPreviewRequest ||
      !csvPreview.databaseStateFingerprint ||
      !csvPreview.sourceSha256 ||
      !csvPreview.decisionFingerprint
    ) {
      return;
    }
    const startWorkspaceGen = workspaceGenRef.current;
    const expectedEpoch = activeWorkspaceEpochRef.current;
    setConfirmLoading(true);
    setError(null);
    setImportNotice(null);

    try {
      const response = await confirmCsvImport(
        {
          source: csvPreviewRequest.source,
          mapping: csvPreviewRequest.mapping,
          options: csvPreviewRequest.options,
          expectation: {
            expectedDatabaseStateFingerprint:
              csvPreview.databaseStateFingerprint,
            expectedSourceSha256: csvPreview.sourceSha256,
            expectedDecisionFingerprint: csvPreview.decisionFingerprint,
          },
        },
        expectedEpoch,
      );
      if (isResponseStaleForWorkspace(startWorkspaceGen, response)) {
        return;
      }
      const result = response.data;
      if (result.status === "committed" && result.batch) {
        setImportNotice(
          `Import confirmed: batch ${result.batch.batchId} committed (${result.importedExecutions} execution(s) imported, ${result.duplicateInDatabaseExecutions} database duplicate(s) skipped).`,
        );
      } else {
        setImportNotice(
          `No new executions imported (${result.duplicateInDatabaseExecutions} database duplicate(s) skipped).`,
        );
      }
      invalidateInFlightPreview(true);
      const accountsGen = ++accountsListGenRef.current;
      const accountsRes = await listAccounts(includeArchivedRef.current);
      if (
        accountsListGenRef.current !== accountsGen ||
        isResponseStaleForWorkspace(startWorkspaceGen, accountsRes)
      ) {
        return;
      }
      applyAccountsList(accountsRes.data);
      const scopeAccountId = accountsRes.data.some(
        (account) => account.accountId === selectedAccountId,
      )
        ? selectedAccountId
        : null;
      const scopedCalc = await recalculateTrades(scopeAccountId, expectedEpoch);
      if (isResponseStaleForWorkspace(startWorkspaceGen, scopedCalc)) {
        return;
      }
      setCalculation(scopedCalc.data);
      const [infoRes] = await Promise.all([
        getJournalInfo(),
        refreshImportBatches(
          includeUndoneBatchesRef.current,
          startWorkspaceGen,
        ),
      ]);
      if (isResponseStaleForWorkspace(startWorkspaceGen, infoRes)) {
        return;
      }
      setJournalInfo(infoRes.data);
      await refreshOpenTradeViews(startWorkspaceGen);
    } catch (err) {
      if (workspaceGenRef.current !== startWorkspaceGen) {
        return;
      }
      setError(formatIpcError(err));
    } finally {
      if (workspaceGenRef.current === startWorkspaceGen) {
        setConfirmLoading(false);
      }
    }
  }

  async function handleUndoImportBatch(batchId: string) {
    if (demoBusyRef.current) {
      return;
    }
    const startWorkspaceGen = workspaceGenRef.current;
    const expectedEpoch = activeWorkspaceEpochRef.current;
    setUndoingBatchId(batchId);
    setError(null);
    setImportNotice(null);

    try {
      const response = await undoImportBatch(batchId, expectedEpoch);
      if (isResponseStaleForWorkspace(startWorkspaceGen, response)) {
        return;
      }
      const result = response.data;
      setImportNotice(
        `Undid batch ${result.batch.batchId}: removed ${result.removedExecutions} execution(s) and restored previous calculation state.`,
      );
      invalidateInFlightPreview(true);
      const accountsGen = ++accountsListGenRef.current;
      const accountsRes = await listAccounts(includeArchivedRef.current);
      if (
        accountsListGenRef.current !== accountsGen ||
        isResponseStaleForWorkspace(startWorkspaceGen, accountsRes)
      ) {
        return;
      }
      applyAccountsList(accountsRes.data);
      const scopeAccountId = accountsRes.data.some(
        (account) => account.accountId === selectedAccountId,
      )
        ? selectedAccountId
        : null;
      const scopedCalc = await recalculateTrades(scopeAccountId, expectedEpoch);
      if (isResponseStaleForWorkspace(startWorkspaceGen, scopedCalc)) {
        return;
      }
      setCalculation(scopedCalc.data);
      const [infoRes] = await Promise.all([
        getJournalInfo(),
        refreshImportBatches(
          includeUndoneBatchesRef.current,
          startWorkspaceGen,
        ),
      ]);
      if (isResponseStaleForWorkspace(startWorkspaceGen, infoRes)) {
        return;
      }
      setJournalInfo(infoRes.data);
      await refreshOpenTradeViews(startWorkspaceGen);
    } catch (err) {
      if (workspaceGenRef.current !== startWorkspaceGen) {
        return;
      }
      setError(formatIpcError(err));
    } finally {
      if (workspaceGenRef.current === startWorkspaceGen) {
        setUndoingBatchId(null);
      }
    }
  }

  async function refreshBackupsList(expectedWorkspaceGen?: number) {
    const startWorkspaceGen = expectedWorkspaceGen ?? workspaceGenRef.current;
    const res = await listBackups();
    if (isResponseStaleForWorkspace(startWorkspaceGen, res)) {
      return res.data;
    }
    setBackups(res.data);
    return res.data;
  }

  async function handleRefreshBackups() {
    if (demoBusyRef.current) {
      return;
    }
    const startWorkspaceGen = workspaceGenRef.current;
    setBackupBusy(true);
    setBackupError(null);
    try {
      await refreshBackupsList(startWorkspaceGen);
    } catch (err) {
      if (workspaceGenRef.current !== startWorkspaceGen) {
        return;
      }
      setBackupError(formatIpcError(err));
    } finally {
      if (workspaceGenRef.current === startWorkspaceGen) {
        setBackupBusy(false);
      }
    }
  }

  async function handleCreateBackup(downloadCopy: boolean) {
    if (demoBusyRef.current) {
      return;
    }
    const startWorkspaceGen = workspaceGenRef.current;
    const expectedEpoch = activeWorkspaceEpochRef.current;
    setBackupBusy(true);
    setBackupError(null);
    setBackupNotice(null);
    try {
      const res = await createBackup(
        { includeBytes: downloadCopy },
        expectedEpoch,
      );
      if (isResponseStaleForWorkspace(startWorkspaceGen, res)) {
        return;
      }
      const record = res.data.backup;
      await refreshBackupsList(startWorkspaceGen);
      if (workspaceGenRef.current !== startWorkspaceGen) {
        return;
      }
      if (downloadCopy && res.data.bytesBase64) {
        const bytes = base64ToBytes(res.data.bytesBase64);
        triggerBlobDownload(
          record.backupId,
          new Blob([bytes], { type: "application/vnd.sqlite3" }),
        );
        setBackupNotice(
          `Created backup ${record.backupId} (Schema v${record.schemaVersion}) and started download.`,
        );
      } else {
        setBackupNotice(
          `Created managed backup ${record.backupId} (Schema v${record.schemaVersion}, ${record.tradeCount} trade(s), ${record.tagCount} tag(s), ${record.noteCount} note(s)).`,
        );
      }
    } catch (err) {
      if (workspaceGenRef.current !== startWorkspaceGen) {
        return;
      }
      setBackupError(formatIpcError(err));
    } finally {
      if (workspaceGenRef.current === startWorkspaceGen) {
        setBackupBusy(false);
      }
    }
  }

  async function handleDownloadManagedBackup(backupId: string) {
    if (demoBusyRef.current) {
      return;
    }
    const startWorkspaceGen = workspaceGenRef.current;
    setBackupBusy(true);
    setBackupError(null);
    setBackupNotice(null);
    try {
      const res = await downloadBackup(backupId);
      if (isResponseStaleForWorkspace(startWorkspaceGen, res)) {
        return;
      }
      if (res.data.bytesBase64) {
        const bytes = base64ToBytes(res.data.bytesBase64);
        triggerBlobDownload(
          res.data.backup.backupId,
          new Blob([bytes], { type: "application/vnd.sqlite3" }),
        );
      }
      setBackupNotice(
        `Downloaded backup ${res.data.backup.backupId} (Schema v${res.data.backup.schemaVersion}).`,
      );
    } catch (err) {
      if (workspaceGenRef.current !== startWorkspaceGen) {
        return;
      }
      setBackupError(formatIpcError(err));
    } finally {
      if (workspaceGenRef.current === startWorkspaceGen) {
        setBackupBusy(false);
      }
    }
  }

  async function inspectCandidateBackup(source: BackupSource) {
    if (demoBusyRef.current) {
      return;
    }
    const startWorkspaceGen = workspaceGenRef.current;
    const gen = ++backupInspectGenRef.current;
    setBackupBusy(true);
    setBackupError(null);
    setBackupNotice(null);
    setBackupInspection(null);
    setPendingBackupSource(null);
    try {
      const res = await inspectBackup({ source });
      if (
        backupInspectGenRef.current !== gen ||
        isResponseStaleForWorkspace(startWorkspaceGen, res)
      ) {
        return;
      }
      setBackupInspection(res.data);
      setPendingBackupSource(source);
    } catch (err) {
      if (
        backupInspectGenRef.current !== gen ||
        workspaceGenRef.current !== startWorkspaceGen
      ) {
        return;
      }
      setBackupInspection(null);
      setPendingBackupSource(null);
      setBackupError(formatIpcError(err));
    } finally {
      if (
        backupInspectGenRef.current === gen &&
        workspaceGenRef.current === startWorkspaceGen
      ) {
        setBackupBusy(false);
      }
    }
  }

  async function handleBackupFileSelected(file: File) {
    if (demoBusyRef.current) {
      return;
    }
    const startWorkspaceGen = workspaceGenRef.current;
    const gen = ++backupInspectGenRef.current;
    setBackupError(null);
    setBackupNotice(null);
    setBackupInspection(null);
    setPendingBackupSource(null);
    if (file.size === 0) {
      setBackupError(
        "[INVALID_BACKUP_FILE] Selected backup file is empty (0 bytes).",
      );
      return;
    }
    if (file.size > DEFAULT_MAX_BACKUP_BYTES) {
      setBackupError(
        `[BACKUP_FILE_TOO_LARGE] Selected backup (${file.size} bytes) exceeds the ${DEFAULT_MAX_BACKUP_BYTES}-byte limit.`,
      );
      return;
    }
    setBackupBusy(true);
    try {
      const bytes = await readFileBytes(file);
      if (
        backupInspectGenRef.current !== gen ||
        workspaceGenRef.current !== startWorkspaceGen
      ) {
        return;
      }
      if (bytes.byteLength === 0) {
        setBackupError(
          "[INVALID_BACKUP_FILE] Selected backup file is empty (0 bytes).",
        );
        setBackupBusy(false);
        return;
      }
      if (bytes.byteLength > DEFAULT_MAX_BACKUP_BYTES) {
        setBackupError(
          `[BACKUP_FILE_TOO_LARGE] Selected backup (${bytes.byteLength} bytes) exceeds the ${DEFAULT_MAX_BACKUP_BYTES}-byte limit.`,
        );
        setBackupBusy(false);
        return;
      }
      const source: BackupSource = {
        kind: "inlineBytes",
        label: file.name || "backup.sqlite3",
        bytesBase64: bytesToBase64(bytes),
      };
      const res = await inspectBackup({ source });
      if (
        backupInspectGenRef.current !== gen ||
        isResponseStaleForWorkspace(startWorkspaceGen, res)
      ) {
        return;
      }
      setBackupInspection(res.data);
      setPendingBackupSource(source);
    } catch (err) {
      if (
        backupInspectGenRef.current !== gen ||
        workspaceGenRef.current !== startWorkspaceGen
      ) {
        return;
      }
      setBackupInspection(null);
      setPendingBackupSource(null);
      setBackupError(formatIpcError(err));
    } finally {
      if (
        backupInspectGenRef.current === gen &&
        workspaceGenRef.current === startWorkspaceGen
      ) {
        setBackupBusy(false);
      }
    }
  }

  function handleDiscardBackupInspection() {
    backupInspectGenRef.current += 1;
    setBackupBusy(false);
    setBackupInspection(null);
    setPendingBackupSource(null);
    setBackupError(null);
    setBackupNotice("Backup selection discarded. Current database was not modified.");
  }

  async function handleConfirmRestore() {
    if (demoBusyRef.current || !pendingBackupSource || !backupInspection) {
      return;
    }
    const startWorkspaceGen = workspaceGenRef.current;
    const expectedEpoch = activeWorkspaceEpochRef.current;
    setRestoreBusy(true);
    setBackupError(null);
    setBackupNotice(null);
    setError(null);
    try {
      const res = await restoreBackup(
        {
          source: pendingBackupSource,
          options: {
            expectedSha256: backupInspection.sha256,
          },
        },
        expectedEpoch,
      );
      if (isResponseStaleForWorkspace(startWorkspaceGen, res)) {
        return;
      }
      const result = res.data;
      setBackupInspection(null);
      setPendingBackupSource(null);
      invalidateInFlightPreview(true);
      setCalculation(null);
      setSelectedTradeIdentity(null);
      selectedTradeIdentityRef.current = null;
      setSelectedTrade(null);
      setSelectedTradeAnnotations(null);

      let backupListError: string | null = null;
      const backupsRefreshPromise = listBackups()
        .then((backupsRes) => {
          if (isResponseStaleForWorkspace(startWorkspaceGen, backupsRes)) {
            return;
          }
          setBackups(backupsRes.data);
        })
        .catch((err) => {
          if (workspaceGenRef.current !== startWorkspaceGen) {
            return;
          }
          setBackups([]);
          backupListError = formatIpcError(err);
        });

      const [
        accountsRes,
        instrumentsRes,
        mappingsRes,
        batchesRes,
        tagsRes,
      ] = await Promise.all([
        listAccounts(includeArchivedRef.current),
        listInstruments(),
        listImportMappings(),
        listImportBatches(includeUndoneBatchesRef.current),
        listTags(),
      ]);
      if (
        isResponseStaleForWorkspace(startWorkspaceGen, accountsRes) ||
        isResponseStaleForWorkspace(startWorkspaceGen, instrumentsRes) ||
        isResponseStaleForWorkspace(startWorkspaceGen, mappingsRes) ||
        isResponseStaleForWorkspace(startWorkspaceGen, batchesRes) ||
        isResponseStaleForWorkspace(startWorkspaceGen, tagsRes)
      ) {
        return;
      }
      setJournalInfo(result.journalInfo);
      applyAccountsList(accountsRes.data);
      applyInstrumentsList(instrumentsRes.data);
      setImportMappings(mappingsRes.data);
      if (
        mappingsRes.data.length > 0 &&
        !mappingsRes.data.some((m) => m.mappingId === selectedMappingId)
      ) {
        const fallbackMapping =
          mappingsRes.data.find(
            (m) => m.mappingId === "generic-executions-iso",
          ) ?? mappingsRes.data[0];
        setSelectedMappingId(fallbackMapping.mappingId);
        setMappingJsonDraft(fallbackMapping.mappingJson);
        setUseInlineMappingJson(false);
      }
      setImportBatches(batchesRes.data);
      tagsLoadedRef.current = true;
      setTags(tagsRes.data);

      const resetQuery: TradeLogFilterState = {
        ...INITIAL_TRADE_LOG_QUERY,
      };
      tradeLogQueryRef.current = resetQuery;
      setTradeLogQuery(resetQuery);
      const refreshTasks: Array<Promise<unknown>> = [backupsRefreshPromise];
      if (tradeLogLoadedRef.current) {
        refreshTasks.push(fetchTradeLog(resetQuery));
      }
      if (reportLoadedRef.current) {
        refreshTasks.push(
          fetchReport(resetQuery, separateSimulationRef.current),
        );
      }
      if (invalidatedRisksLoadedRef.current) {
        refreshTasks.push(refreshInvalidatedTradeRisks());
      }
      await Promise.all(refreshTasks);
      if (workspaceGenRef.current !== startWorkspaceGen) {
        return;
      }

      setBackupError(backupListError);
      setBackupNotice(
        `Restored journal from Schema v${result.restoredFromSchemaVersion} (${result.journalInfo.tradeCount} trade(s)). Automatic pre-restore backup saved as ${result.preRestoreBackup.backupId}.`,
      );
    } catch (err) {
      if (workspaceGenRef.current !== startWorkspaceGen) {
        return;
      }
      setBackupError(formatIpcError(err));
    } finally {
      if (workspaceGenRef.current === startWorkspaceGen) {
        setRestoreBusy(false);
      }
    }
  }

  async function handleExportCsv() {
    if (demoBusyRef.current) {
      return;
    }
    const startWorkspaceGen = workspaceGenRef.current;
    setExportBusy(true);
    setBackupError(null);
    setBackupNotice(null);
    try {
      const current = tradeLogQueryRef.current;
      const res = await exportCsv({
        dataset: csvExportDataset,
        accountId: current.accountId || null,
        instrument: current.instrument || null,
        status: current.status || null,
        dateFrom: current.dateFrom || null,
        dateTo: current.dateTo || null,
        ...(current.tagIds.length > 0
          ? { tagIds: current.tagIds, tagMatchMode: current.tagMatchMode }
          : {}),
        sortBy: current.sortBy,
        sortDirection: current.sortDirection,
      });
      if (isResponseStaleForWorkspace(startWorkspaceGen, res)) {
        return;
      }
      setLastCsvExport(res.data);
      triggerBlobDownload(
        res.data.suggestedFileName,
        new Blob([res.data.csvContent], { type: "text/csv;charset=utf-8" }),
      );
      setBackupNotice(
        `Exported ${res.data.rowCount} row(s) to ${res.data.suggestedFileName} (${res.data.sanitizedCellCount} formula cell(s) neutralized).`,
      );
    } catch (err) {
      if (workspaceGenRef.current !== startWorkspaceGen) {
        return;
      }
      setBackupError(formatIpcError(err));
    } finally {
      if (workspaceGenRef.current === startWorkspaceGen) {
        setExportBusy(false);
      }
    }
  }

  function handleDownloadLastCsvExport() {
    if (!lastCsvExport) {
      return;
    }
    triggerBlobDownload(
      lastCsvExport.suggestedFileName,
      new Blob([lastCsvExport.csvContent], { type: "text/csv;charset=utf-8" }),
    );
  }

  async function reloadWorkspaceAfterModeSwitch(
    nextJournalInfo: JournalInfo | null,
  ): Promise<boolean> {
    // Invalidate all in-flight requests from the previous workspace and
    // synchronously clear ALL workspace-specific data, busy flags, CSV
    // buffers, previews, backup inspections, and child editor state BEFORE
    // awaiting any backend load. That guarantees:
    // 1. An interrupted backup inspection never leaves backup controls stuck
    //    disabled across workspace switches.
    // 2. If any refresh request for the new workspace fails, zero records from
    //    the previous journal remain displayed under the new workspace banner.
    // 3. Delayed responses from the previous workspace (accounts, Show archived,
    //    import batches, tags, trades, reports, backups) are strictly discarded.
    // 4. Switch initialization is bound strictly to this workspace epoch and
    //    cannot be cancelled by unrelated UI state changes.
    const switchGen = ++workspaceGenRef.current;
    accountsListGenRef.current += 1;
    instrumentsListGenRef.current += 1;
    importMappingsGenRef.current += 1;
    importBatchesGenRef.current += 1;
    tagsListGenRef.current += 1;
    invalidatedRisksGenRef.current += 1;
    csvLoadGenRef.current += 1;
    backupInspectGenRef.current += 1;
    tradeLogGenRef.current += 1;
    reportGenRef.current += 1;
    tradeDetailGenRef.current += 1;
    setWorkspaceEpoch((prev) => prev + 1);
    setLoading(false);

    setJournalInfo(nextJournalInfo);
    setAccounts([]);
    setInstruments([]);
    setImportMappings([]);
    setImportBatches([]);
    setTags([]);
    tagsLoadedRef.current = false;
    setBackups([]);

    const resetQuery: TradeLogFilterState = {
      ...INITIAL_TRADE_LOG_QUERY,
    };
    tradeLogQueryRef.current = resetQuery;
    setTradeLogQuery(resetQuery);
    setTradeLogPage(null);
    setTradeLogError(null);
    setTradeLogLoading(false);
    tradeLogLoadedRef.current = false;

    setTradeReport(null);
    setLoadedReportKey(null);
    loadedReportKeyRef.current = null;
    setReportError(null);
    setReportLoading(false);
    reportLoadedRef.current = false;

    setCsvFileLoading(false);
    setCsvLabel("synthetic.csv");
    setCsvContent("");
    setCsvRawBytesBase64(null);
    setCsvByteLength(null);
    setCsvHasInvalidUtf8(false);
    setPreviewDefaultAccountId("");
    setPreviewDefaultContract("");
    setSelectedAccountId("");
    setSelectedMappingId("generic-executions-iso");
    setMappingJsonDraft("");
    setUseInlineMappingJson(false);
    setUndoingBatchId(null);
    invalidateInFlightInspect(true);
    resetPreviewAndAnswers();

    setCalculation(null);
    calculationRef.current = null;
    setSelectedTradeIdentity(null);
    selectedTradeIdentityRef.current = null;
    setSelectedTrade(null);
    setSelectedTradeAnnotations(null);
    setTradeDetailLoading(false);
    setAnnotationsLoading(false);
    setSavingRisk(false);
    setMutatingAnnotationCounts({});
    setInvalidatedTradeRisks([]);
    setInvalidatedRisksLoaded(false);
    invalidatedRisksLoadedRef.current = false;
    setRemovingInvalidatedRiskKey(null);

    setBackupBusy(false);
    setExportBusy(false);
    setBackupInspection(null);
    setPendingBackupSource(null);
    setLastCsvExport(null);
    setImportNotice(null);
    setBackupNotice(null);
    setBackupError(null);
    setError(null);

    const backupsRefreshPromise = listBackups()
      .then((backupsRes) => {
        if (isResponseStaleForWorkspace(switchGen, backupsRes)) {
          return;
        }
        setBackups(backupsRes.data);
        setBackupError(null);
      })
      .catch((err) => {
        if (workspaceGenRef.current !== switchGen) {
          return;
        }
        setBackups([]);
        setBackupError(formatIpcError(err));
      });

    const accountsGen = ++accountsListGenRef.current;

    const [accountsRes, instrumentsRes, mappingsRes, batchesRes, tagsRes] =
      await Promise.all([
        listAccounts(includeArchivedRef.current),
        listInstruments(),
        listImportMappings(),
        listImportBatches(includeUndoneBatchesRef.current),
        listTags(),
      ]);

    if (
      isResponseStaleForWorkspace(switchGen, accountsRes) ||
      isResponseStaleForWorkspace(switchGen, instrumentsRes) ||
      isResponseStaleForWorkspace(switchGen, mappingsRes) ||
      isResponseStaleForWorkspace(switchGen, batchesRes) ||
      isResponseStaleForWorkspace(switchGen, tagsRes)
    ) {
      return false;
    }

    if (accountsListGenRef.current === accountsGen) {
      applyAccountsList(accountsRes.data);
    }
    applyInstrumentsList(instrumentsRes.data);
    setImportMappings(mappingsRes.data);
    if (mappingsRes.data.length > 0) {
      const defaultMapping =
        mappingsRes.data.find(
          (m) => m.mappingId === "generic-executions-iso",
        ) ?? mappingsRes.data[0];
      setSelectedMappingId(defaultMapping.mappingId);
      setMappingJsonDraft(defaultMapping.mappingJson);
      setUseInlineMappingJson(false);
    }
    setImportBatches(batchesRes.data);
    tagsLoadedRef.current = true;
    setTags(tagsRes.data);

    const [tradeLogOk, reportOk] = await Promise.all([
      fetchTradeLog(resetQuery),
      fetchReport(resetQuery, separateSimulationRef.current),
      backupsRefreshPromise,
    ]);

    return workspaceGenRef.current === switchGen && tradeLogOk && reportOk;
  }

  async function syncWorkspaceAfterDemoTransitionError(
    expectedMode: WorkspaceMode,
  ) {
    try {
      const statusRes = await getDemoStatus();
      syncAuthoritativeWorkspaceEpoch(statusRes);
      setDemoStatus(statusRes.data);
      if (statusRes.data.activeMode !== expectedMode) {
        let nextInfo: JournalInfo | null = null;
        try {
          const infoRes = await getJournalInfo();
          syncAuthoritativeWorkspaceEpoch(infoRes);
          nextInfo = infoRes.data;
        } catch {
          nextInfo = null;
        }
        await reloadWorkspaceAfterModeSwitch(nextInfo);
      }
    } catch {
      // Preserve the original transition error if status reconciliation fails.
    }
  }

  async function handleEnterDemoMode() {
    let expectedMode: WorkspaceMode = demoStatus?.activeMode ?? "user";
    demoBusyRef.current = true;
    setDemoBusy(true);
    setDemoError(null);
    setDemoNotice(null);
    try {
      const res = await enterDemoMode();
      syncAuthoritativeWorkspaceEpoch(res);
      expectedMode = res.data.status.activeMode;
      setDemoStatus(res.data.status);
      const initialized = await reloadWorkspaceAfterModeSwitch(
        res.data.journalInfo,
      );
      if (initialized) {
        setDemoNotice(
          res.data.seededFresh
            ? `Entered Demo Mode with fresh synthetic data (seed ${res.data.status.demoSeed}, ${res.data.journalInfo.tradeCount} trade(s)). Your own journal is separate and untouched.`
            : `Entered Demo Mode (seed ${res.data.status.demoSeed}, ${res.data.journalInfo.tradeCount} trade(s)). Your own journal is separate and untouched.`,
        );
      }
    } catch (err) {
      setDemoError(formatIpcError(err));
      await syncWorkspaceAfterDemoTransitionError(expectedMode);
    } finally {
      demoBusyRef.current = false;
      setDemoBusy(false);
    }
  }

  async function handleExitDemoMode() {
    let expectedMode: WorkspaceMode = demoStatus?.activeMode ?? "user";
    demoBusyRef.current = true;
    setDemoBusy(true);
    setDemoError(null);
    setDemoNotice(null);
    try {
      const res = await exitDemoMode();
      syncAuthoritativeWorkspaceEpoch(res);
      expectedMode = res.data.status.activeMode;
      setDemoStatus(res.data.status);
      const initialized = await reloadWorkspaceAfterModeSwitch(
        res.data.journalInfo,
      );
      if (initialized) {
        setDemoNotice(
          `Returned to your journal (${res.data.journalInfo.tradeCount} trade(s)). Isolated demo data remains separate.`,
        );
      }
    } catch (err) {
      setDemoError(formatIpcError(err));
      await syncWorkspaceAfterDemoTransitionError(expectedMode);
    } finally {
      demoBusyRef.current = false;
      setDemoBusy(false);
    }
  }

  async function handleResetDemoMode() {
    let expectedMode: WorkspaceMode = demoStatus?.activeMode ?? "user";
    demoBusyRef.current = true;
    setDemoBusy(true);
    setDemoError(null);
    setDemoNotice(null);
    try {
      const res = await resetDemoMode();
      syncAuthoritativeWorkspaceEpoch(res);
      expectedMode = res.data.status.activeMode;
      setDemoStatus(res.data.status);
      const initialized = await reloadWorkspaceAfterModeSwitch(
        res.data.journalInfo,
      );
      if (initialized) {
        setDemoNotice(
          `Reset Demo Mode to fresh synthetic data (seed ${res.data.status.demoSeed}, ${res.data.journalInfo.tradeCount} trade(s)). Your own journal was not touched.`,
        );
      }
    } catch (err) {
      setDemoError(formatIpcError(err));
      await syncWorkspaceAfterDemoTransitionError(expectedMode);
    } finally {
      demoBusyRef.current = false;
      setDemoBusy(false);
    }
  }

  async function handleRemoveDemoData() {
    let expectedMode: WorkspaceMode = demoStatus?.activeMode ?? "user";
    demoBusyRef.current = true;
    setDemoBusy(true);
    setDemoError(null);
    setDemoNotice(null);
    try {
      const res = await removeDemoData();
      syncAuthoritativeWorkspaceEpoch(res);
      expectedMode = res.data.status.activeMode;
      setDemoStatus(res.data.status);
      let initialized = true;
      if (res.data.switchedToUserJournal) {
        initialized = await reloadWorkspaceAfterModeSwitch(
          res.data.journalInfo,
        );
      } else {
        setJournalInfo(res.data.journalInfo);
      }
      if (initialized) {
        setDemoNotice(
          `Removed isolated demo data (${res.data.removedDemoDatabase ? "demo database removed" : "no demo database present"}, ${res.data.removedDemoBackups} demo backup(s) removed). Your own journal was not modified.`,
        );
      }
    } catch (err) {
      setDemoError(formatIpcError(err));
      await syncWorkspaceAfterDemoTransitionError(expectedMode);
    } finally {
      demoBusyRef.current = false;
      setDemoBusy(false);
    }
  }

  return (
    <main className="app-shell">
      <section className="card">
        {demoBusy && (
          <div
            role="status"
            aria-live="polite"
            data-testid="workspace-switch-status"
            className="panel workspace-switch-status"
          >
            Switching journal workspace and loading data...
          </div>
        )}
        <div
          data-testid="workspace-content-root"
          className="workspace-content-root"
          inert={demoBusy || undefined}
          aria-busy={demoBusy || undefined}
        >
          <fieldset
            className="workspace-content-fieldset"
            disabled={demoBusy}
          >
        <header className="card-header">
          <div className="header-top-row">
            <div>
              <div className="header-badges">
                <span className="badge">Local SQLite Storage</span>
                {demoStatus?.activeMode === "demo" && (
                  <span className="badge badge-demo">
                    Demo Mode · Synthetic Data
                  </span>
                )}
              </div>
              <h1>FillJournal</h1>
              <p className="subtitle">
                Local-first desktop trading journal powered by Rust, SQLite WAL,
                and exact trade recalculation via filljournal-calc.
              </p>
            </div>
            {journalInfo && (
              <div className="header-stats" aria-label="Journal summary">
                <span className="pill">Schema v{journalInfo.schemaVersion}</span>
                <span className="pill pill-muted">
                  {journalInfo.accountCount} accounts
                </span>
                <span className="pill pill-muted">
                  {journalInfo.instrumentCount} instruments
                </span>
                <span className="pill pill-muted">
                  {journalInfo.tradeCount} trades
                </span>
              </div>
            )}
          </div>

          <nav className="section-nav" aria-label="Workspace sections">
            <a href="#demo-mode">Demo Mode</a>
            <a href="#trade-log">Trade Log</a>
            <a href="#reports">Reports</a>
            <a href="#tags">Tags</a>
            <a href="#accounts">Accounts</a>
            <a href="#instruments">Instruments</a>
            <a href="#csv-import">CSV Import</a>
            <a href="#import-batches">Import Batches</a>
            <a href="#backup-restore-export">Backup &amp; Export</a>
            <a href="#recalculated-trades">Recalculate</a>
          </nav>
        </header>

        <DemoModeBanner
          demoStatus={demoStatus}
          busy={demoBusy || loading || confirmLoading || restoreBusy}
          notice={demoNotice}
          error={demoError}
          onEnterDemo={() => void handleEnterDemoMode()}
          onExitDemo={() => void handleExitDemoMode()}
          onResetDemo={() => void handleResetDemoMode()}
          onRemoveDemo={() => void handleRemoveDemoData()}
        />

        <div className="actions">
          <button
            type="button"
            className="primary-button"
            onClick={handleCheckBackend}
            disabled={loading || demoBusy}
          >
            {loading ? "Working..." : "Check Rust Backend"}
          </button>
          <button
            type="button"
            className="secondary-button"
            onClick={handleRecalculate}
            disabled={loading || demoBusy}
          >
            Recalculate Trades
          </button>
        </div>

        {error && (
          <div role="alert" className="panel panel-error">
            <strong>IPC Error:</strong> {error}
          </div>
        )}

        {importNotice && (
          <div role="status" className="panel panel-success notice-row">
            <span>{importNotice}</span>
            {importNotice.startsWith("Import confirmed:") && (
              <a
                href="#trade-log"
                className="small-button notice-link"
                onClick={() => {
                  if (!tradeLogLoadedRef.current) {
                    void fetchTradeLog(tradeLogQueryRef.current);
                  }
                }}
              >
                View Trade Log
              </a>
            )}
          </div>
        )}

        {status && (
          <section aria-label="Backend status" className="panel panel-success">
            <h2>Backend Status</h2>
            <dl className="status-list">
              <div>
                <dt>Application</dt>
                <dd>
                  {status.appName} v{status.appVersion}
                </dd>
              </div>
              <div>
                <dt>Transport</dt>
                <dd>
                  {status.ipcTransport} (API v{status.ipcApiVersion})
                </dd>
              </div>
              <div>
                <dt>Calculation Crate</dt>
                <dd>{status.calcStatus}</dd>
              </div>
              <div>
                <dt>Synthetic Self-Check Net P&amp;L</dt>
                <dd>{formatCents(status.sampleSummary.netPnlCents)}</dd>
              </div>
              {journalInfo && (
                <>
                  <div>
                    <dt>SQLite Schema</dt>
                    <dd>
                      v{journalInfo.schemaVersion} (
                      {journalInfo.journalMode.toUpperCase()}, FK{" "}
                      {journalInfo.foreignKeysEnabled ? "ON" : "OFF"})
                    </dd>
                  </div>
                  <div>
                    <dt>Stored Records</dt>
                    <dd>
                      {journalInfo.accountCount} accounts,{" "}
                      {journalInfo.instrumentCount} instruments,{" "}
                      {journalInfo.fillCount} fills, {journalInfo.tradeCount}{" "}
                      trades
                    </dd>
                  </div>
                </>
              )}
            </dl>
          </section>
        )}

        <TradeLogView
          key={`trade-log-${workspaceEpoch}`}
          accounts={accounts}
          instruments={instruments}
          tags={tags}
          query={tradeLogQuery}
          pageData={tradeLogPage}
          queryError={tradeLogError}
          loading={tradeLogLoading || demoBusy}
          selectedTradeIdentity={selectedTradeIdentity}
          onQueryChange={handleTradeLogQueryChange}
          onRefresh={() => {
            if (!demoBusyRef.current) {
              void fetchTradeLog(tradeLogQuery);
            }
          }}
          onResetFilters={handleResetTradeLogFilters}
          onSelectTrade={(identity) => void loadTradeDetail(identity)}
        />

        <TradeDetailView
          key={
            selectedTradeIdentity
              ? `${workspaceEpoch}:${tradeIdentityKey(selectedTradeIdentity)}`
              : `closed-${workspaceEpoch}`
          }
          trade={selectedTrade}
          expectedIdentity={selectedTradeIdentity}
          annotations={selectedTradeAnnotations}
          annotationsLoading={annotationsLoading}
          availableTags={tags}
          loading={tradeDetailLoading || demoBusy}
          savingRisk={savingRisk || demoBusy}
          mutatingAnnotations={mutatingSelectedAnnotations || demoBusy}
          onClose={handleCloseTradeDetail}
          onSetTradeRisk={handleSetTradeRisk}
          onDeleteTradeRisk={handleDeleteTradeRisk}
          onAttachTag={handleAttachTag}
          onDetachTag={handleDetachTag}
          onSaveNote={handleSaveNote}
          onDeleteNote={handleDeleteNote}
        />

        <ReportsSection
          key={`reports-${workspaceEpoch}`}
          report={
            loadedReportKey ===
            tradeReportQueryKey(tradeLogQuery, separateSimulationAccounts)
              ? tradeReport
              : null
          }
          reportError={reportError}
          loading={reportLoading || demoBusy}
          separateSimulationAccounts={separateSimulationAccounts}
          activeFilters={{
            accountId: tradeLogQuery.accountId,
            instrument: tradeLogQuery.instrument,
            status: tradeLogQuery.status,
            dateFrom: tradeLogQuery.dateFrom,
            dateTo: tradeLogQuery.dateTo,
            tagIds: tradeLogQuery.tagIds,
            tagMatchMode: tradeLogQuery.tagMatchMode,
          }}
          tags={tags}
          onToggleSeparateSimulation={handleToggleSeparateSimulation}
          onRefresh={() => {
            if (!demoBusyRef.current) {
              void fetchReport(
                tradeLogQueryRef.current,
                separateSimulationRef.current,
              );
            }
          }}
        />

        <TagManagementSection
          key={`tags-${workspaceEpoch}`}
          tags={tags}
          activeFilterTagIds={tradeLogQuery.tagIds}
          loading={loading || anyAnnotationMutating || demoBusy}
          onLoadTags={() => void handleLoadTags()}
          onCreateTag={handleCreateTag}
          onRenameTag={handleRenameTag}
          onDeleteTag={(tagId) => void handleDeleteTag(tagId)}
          onToggleFilterTag={handleToggleTagFilterFromManagement}
        />

        <AccountManagementSection
          key={`accounts-${workspaceEpoch}`}
          accounts={accounts}
          includeArchived={includeArchived}
          loading={loading || demoBusy}
          onToggleShowArchived={(checked) =>
            void handleToggleShowArchived(checked)
          }
          onCreateAccount={handleCreateAccount}
          onUpdateAccount={handleUpdateAccount}
          onToggleArchive={(account) => void handleToggleArchive(account)}
          onDeleteAccount={(accountId) => void handleDeleteAccount(accountId)}
        />

        <InstrumentManagementSection
          key={`instruments-${workspaceEpoch}`}
          instruments={instruments}
          invalidatedRisks={invalidatedTradeRisks}
          invalidatedRisksLoaded={invalidatedRisksLoaded}
          removingInvalidatedRiskKey={removingInvalidatedRiskKey}
          loading={loading || demoBusy}
          onLoadInstruments={() => void handleLoadInstruments()}
          onLoadInvalidatedRisks={() => void handleLoadInvalidatedTradeRisks()}
          onCreateInstrument={handleCreateInstrument}
          onUpdateInstrument={handleUpdateInstrument}
          onDeleteInstrument={(symbol) => void handleDeleteInstrument(symbol)}
          onRemoveInvalidatedRisk={(identity) =>
            void handleRemoveInvalidatedTradeRisk(identity)
          }
        />

        <CsvImportSection
          key={`csv-import-${workspaceEpoch}`}
          accounts={accounts}
          instruments={instruments}
          importMappings={importMappings}
          selectedMappingId={selectedMappingId}
          useInlineMappingJson={useInlineMappingJson}
          mappingJsonDraft={mappingJsonDraft}
          csvLabel={csvLabel}
          csvContent={csvContent}
          csvRawBytesBase64={csvRawBytesBase64}
          csvByteLength={csvByteLength}
          csvHasInvalidUtf8={csvHasInvalidUtf8}
          csvInspectResult={csvInspectResult}
          csvInspectLoading={csvInspectLoading}
          previewDefaultAccountId={previewDefaultAccountId}
          previewDefaultContract={previewDefaultContract}
          timezoneOverride={timezoneOverride}
          abbreviationResolutions={abbreviationResolutions}
          dstResolutions={dstResolutions}
          csvPreview={csvPreview}
          loading={loading || demoBusy}
          workspaceSwitching={demoBusy}
          previewLoading={previewLoading}
          confirmLoading={confirmLoading}
          csvFileLoading={csvFileLoading}
          undoingBatchId={undoingBatchId}
          onLoadImportMappings={() => void handleLoadImportMappings()}
          onSelectMapping={handleSelectMapping}
          onToggleInlineMapping={handleToggleInlineMapping}
          onMappingJsonChange={(nextJson) => {
            setMappingJsonDraft(nextJson);
            resetPreviewAndAnswers();
          }}
          onSaveCustomMapping={() => void handleSaveCustomMapping()}
          onDeleteCustomMapping={(mappingId) =>
            void handleDeleteCustomMapping(mappingId)
          }
          onSelectDefaultAccount={(accountId) => {
            setPreviewDefaultAccountId(accountId);
            invalidateInFlightPreview(true);
          }}
          onSelectDefaultContract={(contract) => {
            setPreviewDefaultContract(contract);
            invalidateInFlightPreview(true);
          }}
          onCsvFileChange={(event) => void handleCsvFileSelected(event)}
          onCsvFileDropped={(file) => void loadSelectedCsvFile(file)}
          onClearCsv={handleClearCsv}
          onCsvContentChange={(content) => {
            csvLoadGenRef.current += 1;
            setCsvFileLoading(false);
            setCsvRawBytesBase64(null);
            setCsvByteLength(
              content ? new TextEncoder().encode(content).byteLength : null,
            );
            setCsvHasInvalidUtf8(false);
            setCsvContent(content);
            invalidateInFlightInspect(true);
            resetPreviewAndAnswers();
          }}
          onInspectCsv={(csvFormat) => void handleInspectCurrentCsv(csvFormat)}
          onUnmapAccountToUseTarget={handleUnmapAccountToUseTarget}
          onTimezoneOverrideChange={(value) => {
            invalidateInFlightPreview(false);
            setTimezoneOverride(value);
          }}
          onAbbreviationResolutionChange={(abbreviation, value) => {
            invalidateInFlightPreview(false);
            setAbbreviationResolutions((prev) => {
              if (!value) {
                const next = { ...prev };
                delete next[abbreviation];
                return next;
              }
              return { ...prev, [abbreviation]: value };
            });
          }}
          onDstResolutionChange={(questionId, choice) => {
            invalidateInFlightPreview(false);
            setDstResolutions((prev) => {
              if (!choice) {
                const next = { ...prev };
                delete next[questionId];
                return next;
              }
              return { ...prev, [questionId]: choice };
            });
          }}
          onRunPreview={() => void handleRunCsvPreview()}
          onDiscardPreview={handleDiscardPreview}
          onConfirmImport={() => void handleConfirmCsvImport()}
        />

        <ImportHistorySection
          key={`import-batches-${workspaceEpoch}`}
          batches={importBatches}
          includeUndone={includeUndoneBatches}
          loading={loading || demoBusy}
          confirmLoading={confirmLoading}
          undoingBatchId={undoingBatchId}
          onToggleShowUndone={(checked) =>
            void handleToggleShowUndoneBatches(checked)
          }
          onLoadBatches={() => void handleLoadImportBatches()}
          onUndoBatch={(batchId) => void handleUndoImportBatch(batchId)}
        />

        <BackupRestoreExportSection
          key={`backup-restore-export-${workspaceEpoch}`}
          backups={backups}
          backupInspection={backupInspection}
          backupBusy={backupBusy}
          restoreBusy={restoreBusy}
          exportBusy={exportBusy}
          workspaceSwitching={demoBusy}
          csvExportDataset={csvExportDataset}
          lastCsvExport={lastCsvExport}
          backupNotice={backupNotice}
          backupError={backupError}
          onRefreshBackups={() => void handleRefreshBackups()}
          onCreateBackup={(downloadCopy) =>
            void handleCreateBackup(downloadCopy)
          }
          onDownloadManagedBackup={(backupId) =>
            void handleDownloadManagedBackup(backupId)
          }
          onInspectManagedBackup={(backupId) =>
            void inspectCandidateBackup({
              kind: "managedBackup",
              backupId,
            })
          }
          onBackupFileSelected={(file) => void handleBackupFileSelected(file)}
          onDiscardBackupInspection={handleDiscardBackupInspection}
          onConfirmRestore={() => void handleConfirmRestore()}
          onCsvExportDatasetChange={setCsvExportDataset}
          onExportCsv={() => void handleExportCsv()}
          onDownloadLastCsvExport={handleDownloadLastCsvExport}
        />

        <section
          id="recalculated-trades"
          aria-label="Recalculated trades"
          className="panel panel-section"
        >
          <div className="section-header">
            <h2>Recalculated Trades</h2>
            <select
              aria-label="Recalculate scope"
              value={effectiveSelectedAccountId}
              onChange={(event) => {
                if (!demoBusyRef.current) {
                  setSelectedAccountId(event.target.value);
                }
              }}
              disabled={
                loading || confirmLoading || undoingBatchId !== null || demoBusy
              }
            >
              <option value="">All accounts</option>
              {accounts.map((account) => (
                <option key={account.accountId} value={account.accountId}>
                  {account.accountId}
                </option>
              ))}
            </select>
          </div>

          {!calculation ? (
            <p className="empty-state">
              Run recalculation to compute trades, positions, and summaries from
              stored fills in Rust.
            </p>
          ) : (
            <div className="calc-results">
              {calculation.accountCurrencySummaries.length > 0 && (
                <div className="summary-grid">
                  {calculation.accountCurrencySummaries.map((summary) => (
                    <div
                      key={`${summary.accountId}:${summary.currency}`}
                      className="summary-card"
                    >
                      <strong>
                        {summary.accountId} ({summary.currency})
                      </strong>
                      <div>
                        Gross: {summary.realizedGrossPnl} {summary.currency}
                      </div>
                      <div>
                        Net:{" "}
                        {formatMonetaryAmount(
                          summary.realizedNetPnl,
                          summary.currency,
                        )}
                      </div>
                      <div>Total R: {formatRMultiple(summary.totalR)}</div>
                    </div>
                  ))}
                </div>
              )}

              {calculation.trades.length === 0 ? (
                <p className="empty-state">No recalculated trades yet.</p>
              ) : (
                <div className="table-scroll">
                  <table className="trades-table">
                    <thead>
                      <tr>
                        <th>Account</th>
                        <th>Contract</th>
                        <th>Side</th>
                        <th>Status</th>
                        <th>Gross P&amp;L</th>
                        <th>Net P&amp;L</th>
                        <th>R</th>
                      </tr>
                    </thead>
                    <tbody>
                      {calculation.trades.map((trade) => (
                        <tr key={trade.tradeId}>
                          <td>{trade.accountId}</td>
                          <td>{trade.contract}</td>
                          <td>{trade.side}</td>
                          <td>{trade.status}</td>
                          <td>
                            {trade.realizedGrossPnl} {trade.currency}
                          </td>
                          <td>
                            {formatMonetaryAmount(
                              trade.realizedNetPnl,
                              trade.currency,
                            )}
                          </td>
                          <td>{formatRMultiple(trade.rMultiple)}</td>
                        </tr>
                      ))}
                    </tbody>
                  </table>
                </div>
              )}
            </div>
          )}
        </section>
          </fieldset>
        </div>
      </section>
    </main>
  );
}
