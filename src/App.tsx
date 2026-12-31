import { ChangeEvent, useCallback, useEffect, useRef, useState } from "react";
import { AccountManagementSection } from "./components/AccountManagementSection";
import { BackupRestoreExportSection } from "./components/BackupRestoreExportSection";
import { CsvImportSection } from "./components/CsvImportSection";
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
  DstResolutionChoice,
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
  exportCsv,
  fetchAppStatus,
  formatCents,
  formatIpcError,
  formatMonetaryAmount,
  formatRMultiple,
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
  renameTag,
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

  tradeLogQueryRef.current = tradeLogQuery;
  separateSimulationRef.current = separateSimulationAccounts;
  selectedTradeIdentityRef.current = selectedTradeIdentity;
  calculationRef.current = calculation;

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
    ) => {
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
          tradeLogGenRef.current !== requestGen ||
          tradeLogQueryKey(tradeLogQueryRef.current) !== expectedQueryKey
        ) {
          return;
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
            tradeLogGenRef.current !== requestGen ||
            tradeLogQueryKey(tradeLogQueryRef.current) !== clampedQueryKey
          ) {
            return;
          }
          tradeLogLoadedRef.current = true;
          setTradeLogError(null);
          setTradeLogPage(clampedRes.data);
          return;
        }
        tradeLogLoadedRef.current = true;
        setTradeLogError(null);
        setTradeLogPage(res.data);
      } catch (err) {
        if (
          tradeLogGenRef.current !== requestGen ||
          tradeLogQueryKey(tradeLogQueryRef.current) !== expectedQueryKey
        ) {
          return;
        }
        const formatted = formatIpcError(err);
        // Clear previous rows and pagination so stale results are never shown
        // under rejected or invalid filter values.
        setTradeLogPage(null);
        setTradeLogError(formatted);
        if (!options?.suppressError) {
          setError(formatted);
        }
      } finally {
        if (tradeLogGenRef.current === requestGen) {
          setTradeLogLoading(false);
        }
      }
    },
    [],
  );

  const fetchReport = useCallback(
    async (
      nextQuery: TradeLogFilterState,
      separateSimulation = separateSimulationRef.current,
      options?: { suppressError?: boolean },
    ) => {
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
          reportGenRef.current !== requestGen ||
          tradeReportQueryKey(
            tradeLogQueryRef.current,
            separateSimulationRef.current,
          ) !== expectedReportKey
        ) {
          return;
        }
        setReportError(null);
        setTradeReport(res.data);
        setLoadedReportKey(expectedReportKey);
        loadedReportKeyRef.current = expectedReportKey;
      } catch (err) {
        if (
          reportGenRef.current !== requestGen ||
          tradeReportQueryKey(
            tradeLogQueryRef.current,
            separateSimulationRef.current,
          ) !== expectedReportKey
        ) {
          return;
        }
        const formatted = formatIpcError(err);
        setTradeReport(null);
        setLoadedReportKey(null);
        loadedReportKeyRef.current = null;
        setReportError(formatted);
        if (!options?.suppressError) {
          setError(formatted);
        }
      } finally {
        if (reportGenRef.current === requestGen) {
          setReportLoading(false);
        }
      }
    },
    [],
  );

  const loadTradeDetail = useCallback(
    async (
      expectedIdentity: TradeIdentity,
      options?: { silentInvalidation?: boolean },
    ) => {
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
        if (tradeDetailGenRef.current !== requestGen) {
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
        if (tradeDetailGenRef.current !== requestGen) {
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
        if (tradeDetailGenRef.current === requestGen) {
          setTradeDetailLoading(false);
          setAnnotationsLoading(false);
        }
      }
    },
    [],
  );

  const refreshTags = useCallback(async () => {
    const res = await listTags();
    tagsLoadedRef.current = true;
    setTags(res.data);
    return res.data;
  }, []);

  const refreshInvalidatedTradeRisks = useCallback(async () => {
    const res = await listTradeRisks(null);
    invalidatedRisksLoadedRef.current = true;
    setInvalidatedRisksLoaded(true);
    setInvalidatedTradeRisks(res.data.filter((risk) => risk.tradeId === null));
  }, []);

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
    const tradeLogGenAtStartup = tradeLogGenRef.current;
    const reportGenAtStartup = reportGenRef.current;
    (async () => {
      const backupsPromise = listBackups()
        .then((backupsRes) => {
          if (!cancelled) {
            setBackups(backupsRes.data);
            setBackupError(null);
          }
        })
        .catch((err) => {
          if (!cancelled) {
            setBackups([]);
            setBackupError(formatIpcError(err));
          }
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
        if (cancelled) {
          return;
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
        if (!cancelled) {
          setError(formatIpcError(err));
        }
      }
      if (!cancelled) {
        const startupFetches: Array<Promise<void>> = [backupsPromise];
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
  }, [applyAccountsList, applyInstrumentsList, fetchReport, fetchTradeLog]);

  async function refreshJournal(
    showArchived = includeArchived,
  ): Promise<AccountRecord[]> {
    const [infoRes, accountsRes] = await Promise.all([
      getJournalInfo(),
      listAccounts(showArchived),
    ]);
    setJournalInfo(infoRes.data);
    applyAccountsList(accountsRes.data);
    return accountsRes.data;
  }

  async function refreshOpenTradeViews() {
    if (tradeLogLoadedRef.current) {
      await fetchTradeLog(tradeLogQueryRef.current);
    }
    if (reportLoadedRef.current) {
      await fetchReport(
        tradeLogQueryRef.current,
        separateSimulationRef.current,
      );
    }
    if (selectedTradeIdentityRef.current) {
      await loadTradeDetail(selectedTradeIdentityRef.current, {
        silentInvalidation: true,
      });
    }
    if (tagsLoadedRef.current) {
      await refreshTags();
    }
    if (invalidatedRisksLoadedRef.current) {
      await refreshInvalidatedTradeRisks();
    }
  }

  async function refreshVisibleCalculationViews(
    scopeAccountId: string | null = effectiveSelectedAccountId || null,
  ) {
    await refreshOpenTradeViews();
    if (calculationRef.current !== null) {
      const scopedCalc = await recalculateTrades(scopeAccountId);
      setCalculation(scopedCalc.data);
    }
  }

  async function handleCheckBackend() {
    setLoading(true);
    setError(null);

    try {
      const response = await fetchAppStatus();
      setStatus(response);
      await refreshJournal(includeArchived);
    } catch (err) {
      setStatus(null);
      setError(formatIpcError(err));
    } finally {
      setLoading(false);
    }
  }

  async function handleToggleShowArchived(checked: boolean) {
    setIncludeArchived(checked);
    setError(null);
    try {
      const res = await listAccounts(checked);
      applyAccountsList(res.data);
    } catch (err) {
      setError(formatIpcError(err));
    }
  }

  async function handleCreateAccount(
    input: CreateAccountInput,
  ): Promise<boolean> {
    setLoading(true);
    setError(null);

    try {
      await createAccount(input);
      await refreshJournal(includeArchived);
      return true;
    } catch (err) {
      setError(formatIpcError(err));
      return false;
    } finally {
      setLoading(false);
    }
  }

  async function handleUpdateAccount(
    input: UpdateAccountInput,
  ): Promise<boolean> {
    setLoading(true);
    setError(null);

    try {
      await updateAccount(input);
      await refreshJournal(includeArchived);
      if (reportLoadedRef.current) {
        await fetchReport(
          tradeLogQueryRef.current,
          separateSimulationRef.current,
        );
      }
      return true;
    } catch (err) {
      setError(formatIpcError(err));
      return false;
    } finally {
      setLoading(false);
    }
  }

  async function handleToggleArchive(account: AccountRecord) {
    setLoading(true);
    setError(null);

    try {
      await setAccountArchived(account.accountId, !account.isArchived);
      await refreshJournal(includeArchived);
    } catch (err) {
      setError(formatIpcError(err));
    } finally {
      setLoading(false);
    }
  }

  async function handleDeleteAccount(accountId: string) {
    setLoading(true);
    setError(null);

    try {
      await deleteAccount(accountId);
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
        if (reportLoadedRef.current) {
          await fetchReport(nextQuery, separateSimulationRef.current);
        }
      }
      await refreshJournal(includeArchived);
    } catch (err) {
      setError(formatIpcError(err));
    } finally {
      setLoading(false);
    }
  }

  async function refreshInstruments() {
    const res = await listInstruments();
    applyInstrumentsList(res.data);
  }

  async function handleLoadInstruments() {
    setLoading(true);
    setError(null);

    try {
      await refreshInstruments();
    } catch (err) {
      setError(formatIpcError(err));
    } finally {
      setLoading(false);
    }
  }

  async function handleLoadInvalidatedTradeRisks() {
    setLoading(true);
    setError(null);

    try {
      await refreshInvalidatedTradeRisks();
    } catch (err) {
      setError(formatIpcError(err));
    } finally {
      setLoading(false);
    }
  }

  async function handleRemoveInvalidatedTradeRisk(
    expectedIdentity: TradeIdentity,
  ) {
    const key = tradeIdentityKey(expectedIdentity);
    setRemovingInvalidatedRiskKey(key);
    setError(null);

    try {
      await deleteInvalidatedTradeRisk(expectedIdentity);
      invalidatedRisksLoadedRef.current = true;
      await refreshVisibleCalculationViews();
    } catch (err) {
      setError(formatIpcError(err));
    } finally {
      setRemovingInvalidatedRiskKey(null);
    }
  }

  async function handleCreateInstrument(
    input: CreateInstrumentInput,
  ): Promise<boolean> {
    setLoading(true);
    setError(null);

    try {
      await createInstrument(input);
      const [instRes, infoRes] = await Promise.all([
        listInstruments(),
        getJournalInfo(),
      ]);
      applyInstrumentsList(instRes.data);
      setJournalInfo(infoRes.data);
      return true;
    } catch (err) {
      setError(formatIpcError(err));
      return false;
    } finally {
      setLoading(false);
    }
  }

  async function handleUpdateInstrument(
    input: UpdateInstrumentInput,
  ): Promise<boolean> {
    setLoading(true);
    setError(null);

    try {
      await updateInstrument(input);
      const [instRes, infoRes] = await Promise.all([
        listInstruments(),
        getJournalInfo(),
      ]);
      applyInstrumentsList(instRes.data);
      setJournalInfo(infoRes.data);
      await refreshVisibleCalculationViews();
      return true;
    } catch (err) {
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
      setLoading(false);
    }
  }

  async function handleDeleteInstrument(symbol: string) {
    setLoading(true);
    setError(null);

    try {
      await deleteInstrument(symbol);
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
        if (reportLoadedRef.current) {
          await fetchReport(nextQuery, separateSimulationRef.current);
        }
      }
      const [instRes, infoRes] = await Promise.all([
        listInstruments(),
        getJournalInfo(),
      ]);
      applyInstrumentsList(instRes.data);
      setJournalInfo(infoRes.data);
    } catch (err) {
      setError(formatIpcError(err));
    } finally {
      setLoading(false);
    }
  }

  function handleTradeLogQueryChange(
    patch: Partial<TradeLogFilterState>,
    resetPage = true,
  ) {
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
    setLoading(true);
    setError(null);
    try {
      await refreshTags();
    } catch (err) {
      setError(formatIpcError(err));
    } finally {
      setLoading(false);
    }
  }

  async function handleCreateTag(input: CreateTagInput): Promise<boolean> {
    setLoading(true);
    setError(null);
    try {
      await createTag(input);
      await refreshTags();
      return true;
    } catch (err) {
      setError(formatIpcError(err));
      return false;
    } finally {
      setLoading(false);
    }
  }

  async function handleRenameTag(input: RenameTagInput): Promise<boolean> {
    setLoading(true);
    setError(null);
    try {
      await renameTag(input);
      await refreshTags();
      if (tradeLogLoadedRef.current) {
        await fetchTradeLog(tradeLogQueryRef.current);
      }
      if (reportLoadedRef.current) {
        await fetchReport(
          tradeLogQueryRef.current,
          separateSimulationRef.current,
        );
      }
      if (selectedTradeIdentityRef.current) {
        await loadTradeDetail(selectedTradeIdentityRef.current, {
          silentInvalidation: true,
        });
      }
      return true;
    } catch (err) {
      setError(formatIpcError(err));
      return false;
    } finally {
      setLoading(false);
    }
  }

  async function handleDeleteTag(tagId: number) {
    setLoading(true);
    setError(null);
    try {
      await deleteTag(tagId);
      await refreshTags();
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
      if (reportLoadedRef.current) {
        await fetchReport(queryToFetch, separateSimulationRef.current);
      }
      if (selectedTradeIdentityRef.current) {
        await loadTradeDetail(selectedTradeIdentityRef.current, {
          silentInvalidation: true,
        });
      }
    } catch (err) {
      setError(formatIpcError(err));
    } finally {
      setLoading(false);
    }
  }

  function handleToggleTagFilterFromManagement(tagId: number) {
    const current = tradeLogQueryRef.current;
    const exists = current.tagIds.includes(tagId);
    const nextTagIds = exists
      ? current.tagIds.filter((id) => id !== tagId)
      : [...current.tagIds, tagId];
    handleTradeLogQueryChange({ tagIds: nextTagIds }, true);
  }

  async function handleAttachTag(input: TradeTagMutationInput) {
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
      const res = await attachTradeTag(input);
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
      if (tradeLogLoadedRef.current) {
        await fetchTradeLog(tradeLogQueryRef.current);
      }
      if (reportLoadedRef.current) {
        await fetchReport(
          tradeLogQueryRef.current,
          separateSimulationRef.current,
        );
      }
    } catch (err) {
      const isStillDisplayedTrade =
        tradeDetailGenRef.current === detailGenAtStart &&
        tradeIdentitiesEqual(selectedTradeIdentityRef.current, targetIdentity);
      if (isTradeIdentityInvalidError(err)) {
        if (isStillDisplayedTrade) {
          handleCloseTradeDetail();
        }
        await refreshOpenTradeViews();
      }
      setError(formatIpcError(err));
    } finally {
      endAnnotationMutation(targetKey);
    }
  }

  async function handleDetachTag(input: TradeTagMutationInput) {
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
      const res = await detachTradeTag(input);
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
      if (tradeLogLoadedRef.current) {
        await fetchTradeLog(tradeLogQueryRef.current);
      }
      if (reportLoadedRef.current) {
        await fetchReport(
          tradeLogQueryRef.current,
          separateSimulationRef.current,
        );
      }
    } catch (err) {
      const isStillDisplayedTrade =
        tradeDetailGenRef.current === detailGenAtStart &&
        tradeIdentitiesEqual(selectedTradeIdentityRef.current, targetIdentity);
      if (isTradeIdentityInvalidError(err)) {
        if (isStillDisplayedTrade) {
          handleCloseTradeDetail();
        }
        await refreshOpenTradeViews();
      }
      setError(formatIpcError(err));
    } finally {
      endAnnotationMutation(targetKey);
    }
  }

  async function handleSaveNote(input: SetTradeNoteInput) {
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
      const res = await setTradeNote(input);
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
      const isStillDisplayedTrade =
        tradeDetailGenRef.current === detailGenAtStart &&
        tradeIdentitiesEqual(selectedTradeIdentityRef.current, targetIdentity);
      if (isTradeIdentityInvalidError(err)) {
        if (isStillDisplayedTrade) {
          handleCloseTradeDetail();
        }
        await refreshOpenTradeViews();
      }
      setError(formatIpcError(err));
    } finally {
      endAnnotationMutation(targetKey);
    }
  }

  async function handleDeleteNote(expectedIdentity: TradeIdentity) {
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
      await deleteTradeNote(targetIdentity);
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
      const isStillDisplayedTrade =
        tradeDetailGenRef.current === detailGenAtStart &&
        tradeIdentitiesEqual(selectedTradeIdentityRef.current, targetIdentity);
      if (isTradeIdentityInvalidError(err)) {
        if (isStillDisplayedTrade) {
          handleCloseTradeDetail();
        }
        await refreshOpenTradeViews();
      }
      setError(formatIpcError(err));
    } finally {
      endAnnotationMutation(targetKey);
    }
  }

  async function handleSetTradeRisk(input: TradeRiskInput) {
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
      await setTradeRisk(input);
      await refreshVisibleCalculationViews();
    } catch (err) {
      if (
        isTradeIdentityInvalidError(err) &&
        tradeDetailGenRef.current === detailGenAtStart &&
        tradeIdentitiesEqual(selectedTradeIdentityRef.current, expectedIdentity)
      ) {
        handleCloseTradeDetail();
        await refreshVisibleCalculationViews();
      }
      setError(formatIpcError(err));
    } finally {
      setSavingRisk(false);
    }
  }

  async function handleDeleteTradeRisk(expectedIdentity: TradeIdentity) {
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
      await deleteTradeRisk(expectedIdentity);
      await refreshVisibleCalculationViews();
    } catch (err) {
      if (
        isTradeIdentityInvalidError(err) &&
        tradeDetailGenRef.current === detailGenAtStart &&
        tradeIdentitiesEqual(selectedTradeIdentityRef.current, expectedIdentity)
      ) {
        handleCloseTradeDetail();
        await refreshVisibleCalculationViews();
      }
      setError(formatIpcError(err));
    } finally {
      setSavingRisk(false);
    }
  }

  async function handleRecalculate() {
    setLoading(true);
    setError(null);

    try {
      const filterAccount = effectiveSelectedAccountId || null;
      const result = await recalculateTrades(filterAccount);
      setCalculation(result.data);
      const infoRes = await getJournalInfo();
      setJournalInfo(infoRes.data);
      await refreshOpenTradeViews();
    } catch (err) {
      setError(formatIpcError(err));
    } finally {
      setLoading(false);
    }
  }

  function resetPreviewAndAnswers() {
    invalidateInFlightPreview(true);
    setTimezoneOverride("");
    setAbbreviationResolutions({});
    setDstResolutions({});
  }

  async function refreshImportMappings() {
    const res = await listImportMappings();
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
    setLoading(true);
    setError(null);

    try {
      await refreshImportMappings();
    } catch (err) {
      setError(formatIpcError(err));
    } finally {
      setLoading(false);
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
      if (inspectRequestGenRef.current !== requestGen) {
        return;
      }
      setCsvInspectResult(response.data);
    } catch (err) {
      if (inspectRequestGenRef.current !== requestGen) {
        return;
      }
      setCsvInspectResult(null);
      setError(formatIpcError(err));
    } finally {
      if (inspectRequestGenRef.current === requestGen) {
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
    invalidateInFlightPreview(true);
    setLoading(true);
    setError(null);

    try {
      const saved = await saveImportMapping({ mappingJson: mappingJsonDraft });
      await refreshImportMappings();
      setSelectedMappingId(saved.data.mappingId);
      setMappingJsonDraft(saved.data.mappingJson);
      setUseInlineMappingJson(false);
      setImportNotice(
        `Saved column mapping '${saved.data.name}' (${saved.data.mappingId}).`,
      );
      resetPreviewAndAnswers();
    } catch (err) {
      setError(formatIpcError(err));
    } finally {
      setLoading(false);
    }
  }

  async function handleDeleteCustomMapping(mappingId: string) {
    invalidateInFlightPreview(true);
    setLoading(true);
    setError(null);

    try {
      await deleteImportMapping(mappingId);
      await refreshImportMappings();
      setImportNotice(`Deleted saved column mapping '${mappingId}'.`);
      resetPreviewAndAnswers();
    } catch (err) {
      setError(formatIpcError(err));
    } finally {
      setLoading(false);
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
      if (previewRequestGenRef.current !== requestGen) {
        return;
      }
      setCsvPreview(response.data);
      setCsvPreviewRequest(requestPayload);
    } catch (err) {
      if (previewRequestGenRef.current !== requestGen) {
        return;
      }
      setError(formatIpcError(err));
    } finally {
      if (previewRequestGenRef.current === requestGen) {
        setPreviewLoading(false);
      }
    }
  }

  async function refreshImportBatches(showUndone = includeUndoneBatches) {
    const res = await listImportBatches(showUndone);
    setImportBatches(res.data);
  }

  async function handleLoadImportBatches() {
    setLoading(true);
    setError(null);
    try {
      await refreshImportBatches(includeUndoneBatches);
    } catch (err) {
      setError(formatIpcError(err));
    } finally {
      setLoading(false);
    }
  }

  async function handleToggleShowUndoneBatches(checked: boolean) {
    setIncludeUndoneBatches(checked);
    setError(null);
    try {
      await refreshImportBatches(checked);
    } catch (err) {
      setError(formatIpcError(err));
    }
  }

  async function handleConfirmCsvImport() {
    if (
      !csvPreview ||
      !csvPreviewRequest ||
      !csvPreview.databaseStateFingerprint ||
      !csvPreview.sourceSha256 ||
      !csvPreview.decisionFingerprint
    ) {
      return;
    }
    setConfirmLoading(true);
    setError(null);
    setImportNotice(null);

    try {
      const response = await confirmCsvImport({
        source: csvPreviewRequest.source,
        mapping: csvPreviewRequest.mapping,
        options: csvPreviewRequest.options,
        expectation: {
          expectedDatabaseStateFingerprint: csvPreview.databaseStateFingerprint,
          expectedSourceSha256: csvPreview.sourceSha256,
          expectedDecisionFingerprint: csvPreview.decisionFingerprint,
        },
      });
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
      const accountsRes = await listAccounts(includeArchived);
      applyAccountsList(accountsRes.data);
      const scopeAccountId = accountsRes.data.some(
        (account) => account.accountId === selectedAccountId,
      )
        ? selectedAccountId
        : null;
      const scopedCalc = await recalculateTrades(scopeAccountId);
      setCalculation(scopedCalc.data);
      const [infoRes] = await Promise.all([
        getJournalInfo(),
        refreshImportBatches(includeUndoneBatches),
      ]);
      setJournalInfo(infoRes.data);
      await refreshOpenTradeViews();
    } catch (err) {
      setError(formatIpcError(err));
    } finally {
      setConfirmLoading(false);
    }
  }

  async function handleUndoImportBatch(batchId: string) {
    setUndoingBatchId(batchId);
    setError(null);
    setImportNotice(null);

    try {
      const response = await undoImportBatch(batchId);
      const result = response.data;
      setImportNotice(
        `Undid batch ${result.batch.batchId}: removed ${result.removedExecutions} execution(s) and restored previous calculation state.`,
      );
      invalidateInFlightPreview(true);
      const accountsRes = await listAccounts(includeArchived);
      applyAccountsList(accountsRes.data);
      const scopeAccountId = accountsRes.data.some(
        (account) => account.accountId === selectedAccountId,
      )
        ? selectedAccountId
        : null;
      const scopedCalc = await recalculateTrades(scopeAccountId);
      setCalculation(scopedCalc.data);
      const [infoRes] = await Promise.all([
        getJournalInfo(),
        refreshImportBatches(includeUndoneBatches),
      ]);
      setJournalInfo(infoRes.data);
      await refreshOpenTradeViews();
    } catch (err) {
      setError(formatIpcError(err));
    } finally {
      setUndoingBatchId(null);
    }
  }

  async function refreshBackupsList() {
    const res = await listBackups();
    setBackups(res.data);
    return res.data;
  }

  async function handleRefreshBackups() {
    setBackupBusy(true);
    setBackupError(null);
    try {
      await refreshBackupsList();
    } catch (err) {
      setBackupError(formatIpcError(err));
    } finally {
      setBackupBusy(false);
    }
  }

  async function handleCreateBackup(downloadCopy: boolean) {
    setBackupBusy(true);
    setBackupError(null);
    setBackupNotice(null);
    try {
      const res = await createBackup({ includeBytes: downloadCopy });
      const record = res.data.backup;
      await refreshBackupsList();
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
      setBackupError(formatIpcError(err));
    } finally {
      setBackupBusy(false);
    }
  }

  async function handleDownloadManagedBackup(backupId: string) {
    setBackupBusy(true);
    setBackupError(null);
    setBackupNotice(null);
    try {
      const res = await downloadBackup(backupId);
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
      setBackupError(formatIpcError(err));
    } finally {
      setBackupBusy(false);
    }
  }

  async function inspectCandidateBackup(source: BackupSource) {
    const gen = ++backupInspectGenRef.current;
    setBackupBusy(true);
    setBackupError(null);
    setBackupNotice(null);
    setBackupInspection(null);
    setPendingBackupSource(null);
    try {
      const res = await inspectBackup({ source });
      if (backupInspectGenRef.current !== gen) {
        return;
      }
      setBackupInspection(res.data);
      setPendingBackupSource(source);
    } catch (err) {
      if (backupInspectGenRef.current !== gen) {
        return;
      }
      setBackupInspection(null);
      setPendingBackupSource(null);
      setBackupError(formatIpcError(err));
    } finally {
      if (backupInspectGenRef.current === gen) {
        setBackupBusy(false);
      }
    }
  }

  async function handleBackupFileSelected(file: File) {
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
      if (backupInspectGenRef.current !== gen) {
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
      if (backupInspectGenRef.current !== gen) {
        return;
      }
      setBackupInspection(res.data);
      setPendingBackupSource(source);
    } catch (err) {
      if (backupInspectGenRef.current !== gen) {
        return;
      }
      setBackupInspection(null);
      setPendingBackupSource(null);
      setBackupError(formatIpcError(err));
    } finally {
      if (backupInspectGenRef.current === gen) {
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
    if (!pendingBackupSource || !backupInspection) {
      return;
    }
    setRestoreBusy(true);
    setBackupError(null);
    setBackupNotice(null);
    setError(null);
    try {
      const res = await restoreBackup({
        source: pendingBackupSource,
        options: {
          expectedSha256: backupInspection.sha256,
        },
      });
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
          setBackups(backupsRes.data);
        })
        .catch((err) => {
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
        listAccounts(includeArchived),
        listInstruments(),
        listImportMappings(),
        listImportBatches(includeUndoneBatches),
        listTags(),
      ]);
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
      const refreshTasks: Array<Promise<void>> = [backupsRefreshPromise];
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

      setBackupError(backupListError);
      setBackupNotice(
        `Restored journal from Schema v${result.restoredFromSchemaVersion} (${result.journalInfo.tradeCount} trade(s)). Automatic pre-restore backup saved as ${result.preRestoreBackup.backupId}.`,
      );
    } catch (err) {
      setBackupError(formatIpcError(err));
    } finally {
      setRestoreBusy(false);
    }
  }

  async function handleExportCsv() {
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
      setLastCsvExport(res.data);
      triggerBlobDownload(
        res.data.suggestedFileName,
        new Blob([res.data.csvContent], { type: "text/csv;charset=utf-8" }),
      );
      setBackupNotice(
        `Exported ${res.data.rowCount} row(s) to ${res.data.suggestedFileName} (${res.data.sanitizedCellCount} formula cell(s) neutralized).`,
      );
    } catch (err) {
      setBackupError(formatIpcError(err));
    } finally {
      setExportBusy(false);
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

  return (
    <main className="app-shell">
      <section className="card">
        <header className="card-header">
          <div className="header-top-row">
            <div>
              <span className="badge">Local SQLite Storage</span>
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

        <div className="actions">
          <button
            type="button"
            className="primary-button"
            onClick={handleCheckBackend}
            disabled={loading}
          >
            {loading ? "Working..." : "Check Rust Backend"}
          </button>
          <button
            type="button"
            className="secondary-button"
            onClick={handleRecalculate}
            disabled={loading}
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
          accounts={accounts}
          instruments={instruments}
          tags={tags}
          query={tradeLogQuery}
          pageData={tradeLogPage}
          queryError={tradeLogError}
          loading={tradeLogLoading}
          selectedTradeIdentity={selectedTradeIdentity}
          onQueryChange={handleTradeLogQueryChange}
          onRefresh={() => void fetchTradeLog(tradeLogQuery)}
          onResetFilters={handleResetTradeLogFilters}
          onSelectTrade={(identity) => void loadTradeDetail(identity)}
        />

        <TradeDetailView
          key={
            selectedTradeIdentity
              ? tradeIdentityKey(selectedTradeIdentity)
              : "closed"
          }
          trade={selectedTrade}
          expectedIdentity={selectedTradeIdentity}
          annotations={selectedTradeAnnotations}
          annotationsLoading={annotationsLoading}
          availableTags={tags}
          loading={tradeDetailLoading}
          savingRisk={savingRisk}
          mutatingAnnotations={mutatingSelectedAnnotations}
          onClose={handleCloseTradeDetail}
          onSetTradeRisk={handleSetTradeRisk}
          onDeleteTradeRisk={handleDeleteTradeRisk}
          onAttachTag={handleAttachTag}
          onDetachTag={handleDetachTag}
          onSaveNote={handleSaveNote}
          onDeleteNote={handleDeleteNote}
        />

        <ReportsSection
          report={
            loadedReportKey ===
            tradeReportQueryKey(tradeLogQuery, separateSimulationAccounts)
              ? tradeReport
              : null
          }
          reportError={reportError}
          loading={reportLoading}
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
          onRefresh={() =>
            void fetchReport(
              tradeLogQueryRef.current,
              separateSimulationRef.current,
            )
          }
        />

        <TagManagementSection
          tags={tags}
          activeFilterTagIds={tradeLogQuery.tagIds}
          loading={loading || anyAnnotationMutating}
          onLoadTags={() => void handleLoadTags()}
          onCreateTag={handleCreateTag}
          onRenameTag={handleRenameTag}
          onDeleteTag={(tagId) => void handleDeleteTag(tagId)}
          onToggleFilterTag={handleToggleTagFilterFromManagement}
        />

        <AccountManagementSection
          accounts={accounts}
          includeArchived={includeArchived}
          loading={loading}
          onToggleShowArchived={(checked) =>
            void handleToggleShowArchived(checked)
          }
          onCreateAccount={handleCreateAccount}
          onUpdateAccount={handleUpdateAccount}
          onToggleArchive={(account) => void handleToggleArchive(account)}
          onDeleteAccount={(accountId) => void handleDeleteAccount(accountId)}
        />

        <InstrumentManagementSection
          instruments={instruments}
          invalidatedRisks={invalidatedTradeRisks}
          invalidatedRisksLoaded={invalidatedRisksLoaded}
          removingInvalidatedRiskKey={removingInvalidatedRiskKey}
          loading={loading}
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
          loading={loading}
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
          batches={importBatches}
          includeUndone={includeUndoneBatches}
          loading={loading}
          confirmLoading={confirmLoading}
          undoingBatchId={undoingBatchId}
          onToggleShowUndone={(checked) =>
            void handleToggleShowUndoneBatches(checked)
          }
          onLoadBatches={() => void handleLoadImportBatches()}
          onUndoBatch={(batchId) => void handleUndoImportBatch(batchId)}
        />

        <BackupRestoreExportSection
          backups={backups}
          backupInspection={backupInspection}
          backupBusy={backupBusy}
          restoreBusy={restoreBusy}
          exportBusy={exportBusy}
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
              onChange={(event) => setSelectedAccountId(event.target.value)}
              disabled={loading || confirmLoading || undoingBatchId !== null}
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
      </section>
    </main>
  );
}
