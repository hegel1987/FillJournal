import { invoke } from "@tauri-apps/api/core";

export const IPC_API_VERSION = 1 as const;
export const INITIAL_WORKSPACE_EPOCH = 1;
export const MAX_SAFE_SEQUENCE = Number.MAX_SAFE_INTEGER;
export const DEFAULT_MAX_CSV_BYTES = 10 * 1024 * 1024;
export const DEFAULT_MAX_BACKUP_BYTES = 100 * 1024 * 1024;
export const DEFAULT_TRADE_LOG_PAGE_SIZE = 25;
export const MAX_TRADE_LOG_PAGE_SIZE = 200;

export function hasTauriRuntime(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

export interface FillSummary {
  grossPnlCents: number;
  totalCostsCents: number;
  netPnlCents: number;
}

export interface AppStatus {
  appName: string;
  appVersion: string;
  ipcTransport: string;
  ipcApiVersion: number;
  schemaVersion: number;
  calcStatus: string;
  sampleSummary: FillSummary;
}

export interface IpcResponse<T> {
  apiVersion: number;
  schemaVersion: number;
  workspaceId?: string;
  workspaceEpoch?: number;
  data: T;
}

export interface IpcErrorPayload {
  apiVersion: number;
  code: string;
  message: string;
}

export interface DeleteResult {
  deleted: boolean;
}

export type BackupReason =
  | { kind: "manual" }
  | { kind: "preRestore" }
  | { kind: "preSchemaUpgrade"; fromVersion: number; toVersion: number };

export interface BackupRecord {
  backupId: string;
  reason: BackupReason;
  schemaVersion: number;
  createdAtUtc: string;
  sizeBytes: number;
  sha256: string;
  databaseStateFingerprint: string;
  accountCount: number;
  instrumentCount: number;
  fillCount: number;
  tradeCount: number;
  openPositionCount: number;
  tagCount: number;
  noteCount: number;
}

export interface CreateBackupRequest {
  includeBytes?: boolean;
}

export interface BackupDownloadPayload {
  backup: BackupRecord;
  bytesBase64: string | null;
}

export type BackupSource =
  | { kind: "inlineBytes"; label: string; bytesBase64: string }
  | { kind: "managedBackup"; backupId: string };

export interface BackupRestoreOptions {
  maxFileBytes?: number | null;
  expectedSha256?: string | null;
}

export interface InspectBackupRequest {
  source: BackupSource;
  options?: BackupRestoreOptions;
}

export interface RestoreBackupRequest {
  source: BackupSource;
  options?: BackupRestoreOptions;
}

export interface BackupInspection {
  sourceLabel: string;
  schemaVersion: number;
  currentSchemaVersion: number;
  willUpgradeSchema: boolean;
  sizeBytes: number;
  sha256: string;
  databaseStateFingerprint: string;
  accountCount: number;
  instrumentCount: number;
  fillCount: number;
  tradeCount: number;
  openPositionCount: number;
  tagCount: number;
  noteCount: number;
  importBatchCount: number;
}

export interface RestoreBackupResult {
  restoredFromSchemaVersion: number;
  activeSchemaVersion: number;
  upgradedDuringRestore: boolean;
  restoredBackupSha256: string;
  preRestoreBackup: BackupRecord;
  journalInfo: JournalInfo;
  databaseStateFingerprint: string;
}

export type CsvExportDataset = "trades" | "fills";

export interface CsvExportQuery {
  dataset?: CsvExportDataset;
  accountId?: string | null;
  instrument?: string | null;
  status?: TradeStatus | null;
  dateFrom?: string | null;
  dateTo?: string | null;
  tagIds?: number[];
  tagMatchMode?: TagFilterMode;
  sortBy?: TradeSortField;
  sortDirection?: SortDirection;
}

export interface CsvExportResult {
  dataset: CsvExportDataset;
  suggestedFileName: string;
  schemaVersion: number;
  rowCount: number;
  sanitizedCellCount: number;
  sizeBytes: number;
  sha256: string;
  csvContent: string;
}

export interface JournalInfo {
  schemaVersion: number;
  journalMode: string;
  foreignKeysEnabled: boolean;
  accountCount: number;
  instrumentCount: number;
  fillCount: number;
  tradeCount: number;
  openPositionCount: number;
}

export type WorkspaceMode = "user" | "demo";

export interface DemoModeStatus {
  activeMode: WorkspaceMode;
  demoExists: boolean;
  demoSeed: number;
  demoAccountCount: number;
  demoInstrumentCount: number;
  demoFillCount: number;
  demoTradeCount: number;
  demoTagCount: number;
  demoNoteCount: number;
  demoBackupCount: number;
  userJournalProtected: boolean;
}

export interface EnterDemoModeRequest {
  seed?: number | null;
}

export interface DemoModeTransitionResult {
  status: DemoModeStatus;
  journalInfo: JournalInfo;
  seededFresh: boolean;
}

export interface RemoveDemoDataResult {
  status: DemoModeStatus;
  journalInfo: JournalInfo;
  removedDemoDatabase: boolean;
  removedDemoBackups: number;
  switchedToUserJournal: boolean;
}

export type AccountKind = "live" | "sim" | "demo" | "paper" | "other";

export interface AccountRecord {
  accountId: string;
  displayName: string;
  accountKind: AccountKind;
  baseCurrency: string;
  broker: string | null;
  isArchived: boolean;
  notes: string | null;
  createdAtUtc: string;
  updatedAtUtc: string;
}

export interface CreateAccountInput {
  accountId: string;
  displayName: string;
  accountKind: AccountKind;
  baseCurrency: string;
  broker?: string | null;
  notes?: string | null;
}

export interface UpdateAccountInput {
  accountId: string;
  displayName: string;
  accountKind: AccountKind;
  baseCurrency: string;
  broker?: string | null;
  isArchived: boolean;
  notes?: string | null;
}

export type AssetClass =
  | "future"
  | "equity"
  | "commodity"
  | "fx"
  | "option"
  | "crypto"
  | "other";

export interface InstrumentRecord {
  symbol: string;
  rootSymbol: string;
  name: string;
  assetClass: AssetClass;
  currency: string;
  multiplier: string;
  tickSize: string | null;
  createdAtUtc: string;
  updatedAtUtc: string;
}

export interface CreateInstrumentInput {
  symbol: string;
  rootSymbol?: string | null;
  name: string;
  assetClass: AssetClass;
  currency: string;
  multiplier: string;
  tickSize?: string | null;
}

export interface UpdateInstrumentInput {
  symbol: string;
  rootSymbol: string;
  name: string;
  assetClass: AssetClass;
  currency: string;
  multiplier: string;
  tickSize?: string | null;
}

export type Side = "buy" | "sell";
export type PositionSide = "long" | "short";
export type TradeStatus = "open" | "closed";
export type LegRole =
  | "open"
  | "add"
  | "partialClose"
  | "close"
  | "reversalClose"
  | "reversalOpen";

export interface NewFillInput {
  fillId: string;
  orderId?: string | null;
  sequence?: number | null;
  timestampUtc: string;
  accountId: string;
  contract: string;
  side: Side;
  quantity: string;
  price: string;
  commission?: string | null;
  fee?: string | null;
}

export interface StoredFill {
  id: number;
  fillId: string;
  orderId: string | null;
  sequence: number | null;
  timestampUtc: string;
  accountId: string;
  contract: string;
  side: Side;
  quantity: string;
  price: string;
  commission: string | null;
  fee: string | null;
  importBatchId?: string | null;
  createdAtUtc: string;
}

export interface TradeRiskAnchor {
  accountId: string;
  contract: string;
  openingFillId: string;
}

export interface TradeIdentity {
  accountId: string;
  contract: string;
  openingFillId: string;
  openingSide: PositionSide;
  openingRole: LegRole;
  openingQuantity: string;
  currency: string;
}

export interface TradeRiskInput {
  expectedIdentity: TradeIdentity;
  initialRisk?: string | null;
}

export interface StoredTradeRisk {
  tradeId: string | null;
  accountId: string;
  contract: string;
  openingFillId: string;
  tradeIdentity: TradeIdentity;
  currency: string;
  initialRisk: string | null;
  updatedAtUtc: string;
}

export type MonetaryAmount =
  | { state: "known"; value: string }
  | { state: "unknown" };

export type RMultiple =
  | { state: "calculated"; value: string }
  | { state: "notCalculable" }
  | { state: "unknown" };

export interface TradeLeg {
  fillId: string;
  orderId: string | null;
  sequence: number | null;
  timestampUtc: string;
  side: Side;
  role: LegRole;
  quantity: string;
  fillQuantity: string;
  price: string;
  notionalValue: string;
  matchedEntryPrice: string | null;
  positionQuantityAfter: string;
  positionAverageEntryPriceAfter: string | null;
  commission: string | null;
  fee: string | null;
  allocatedCommission: MonetaryAmount;
  allocatedFee: MonetaryAmount;
  allocatedCost: MonetaryAmount;
  matchedEntryCost: MonetaryAmount | null;
  realizedGrossPnl: string | null;
  realizedCost: MonetaryAmount | null;
  realizedNetPnl: MonetaryAmount | null;
}

export interface Position {
  accountId: string;
  contract: string;
  instrument: string;
  currency: string;
  contractMultiplier: string;
  tradeId: string;
  side: PositionSide;
  quantity: string;
  averageEntryPrice: string;
  notionalValue: string;
  openCommission: MonetaryAmount;
  openFee: MonetaryAmount;
  openCost: MonetaryAmount;
  openedAt: string;
  lastFillAt: string;
  hasMissingFee: boolean;
  hasMissingCost: boolean;
}

export interface Trade {
  tradeId: string;
  accountId: string;
  contract: string;
  instrument: string;
  currency: string;
  contractMultiplier: string;
  side: PositionSide;
  status: TradeStatus;
  openedAt: string;
  closedAt: string | null;
  entryQuantity: string;
  exitQuantity: string;
  openQuantity: string;
  maxQuantity: string;
  averageEntryPrice: string;
  openAverageEntryPrice: string | null;
  averageExitPrice: string | null;
  entryNotional: string;
  exitNotional: string;
  realizedGrossPnl: string;
  realizedCommission: MonetaryAmount;
  realizedFee: MonetaryAmount;
  realizedCost: MonetaryAmount;
  realizedNetPnl: MonetaryAmount;
  openCommission: MonetaryAmount;
  openFee: MonetaryAmount;
  openCost: MonetaryAmount;
  initialRisk: string | null;
  rMultiple: RMultiple;
  hasMissingFee: boolean;
  hasMissingCost: boolean;
  legs: TradeLeg[];
}

export interface CurrencySummary {
  currency: string;
  closedTradeCount: number;
  openTradeCount: number;
  missingCostTradeCount: number;
  realizedGrossPnl: string;
  realizedCommission: MonetaryAmount;
  realizedFee: MonetaryAmount;
  realizedCost: MonetaryAmount;
  realizedNetPnl: MonetaryAmount;
  openCommission: MonetaryAmount;
  openFee: MonetaryAmount;
  openCost: MonetaryAmount;
  rCalculatedTradeCount: number;
  totalR: RMultiple;
}

export interface AccountCurrencySummary extends CurrencySummary {
  accountId: string;
}

export interface CalculationOutput {
  positions: Position[];
  trades: Trade[];
  currencySummaries: CurrencySummary[];
  accountCurrencySummaries: AccountCurrencySummary[];
}

export type TradeSortField =
  | "openedAt"
  | "closedAt"
  | "accountId"
  | "contract"
  | "side"
  | "status"
  | "entryQuantity"
  | "realizedGrossPnl"
  | "realizedCost"
  | "realizedNetPnl"
  | "rMultiple";

export type SortDirection = "asc" | "desc";

export interface TagSummary {
  tagId: number;
  name: string;
}

export interface TagRecord {
  tagId: number;
  name: string;
  tradeCount: number;
  createdAtUtc: string;
  updatedAtUtc: string;
}

export interface CreateTagInput {
  name: string;
}

export interface RenameTagInput {
  tagId: number;
  name: string;
}

export interface TradeTagMutationInput {
  expectedIdentity: TradeIdentity;
  tagId: number;
}

export interface TradeNoteRecord {
  accountId: string;
  contract: string;
  openingFillId: string;
  body: string;
  createdAtUtc: string;
  updatedAtUtc: string;
}

export interface SetTradeNoteInput {
  expectedIdentity: TradeIdentity;
  body: string;
}

export interface TradeAnnotations {
  tradeIdentity: TradeIdentity;
  tags: TagSummary[];
  note: TradeNoteRecord | null;
}

export type TagFilterMode = "all" | "any";

export interface TradeLogQuery {
  accountId?: string | null;
  instrument?: string | null;
  status?: TradeStatus | null;
  dateFrom?: string | null;
  dateTo?: string | null;
  tagIds?: number[];
  tagMatchMode?: TagFilterMode;
  sortBy?: TradeSortField;
  sortDirection?: SortDirection;
  page?: number;
  pageSize?: number;
}

export interface TradeLogEntry {
  tradeId: string;
  accountId: string;
  contract: string;
  instrument: string;
  currency: string;
  contractMultiplier: string;
  side: PositionSide;
  status: TradeStatus;
  openedAt: string;
  closedAt: string | null;
  openingFillId: string;
  tradeIdentity: TradeIdentity;
  entryQuantity: string;
  exitQuantity: string;
  openQuantity: string;
  maxQuantity: string;
  averageEntryPrice: string;
  openAverageEntryPrice: string | null;
  averageExitPrice: string | null;
  entryNotional: string;
  exitNotional: string;
  realizedGrossPnl: string;
  realizedCommission: MonetaryAmount;
  realizedFee: MonetaryAmount;
  realizedCost: MonetaryAmount;
  realizedNetPnl: MonetaryAmount;
  openCommission: MonetaryAmount;
  openFee: MonetaryAmount;
  openCost: MonetaryAmount;
  initialRisk: string | null;
  rMultiple: RMultiple;
  hasMissingFee: boolean;
  hasMissingCost: boolean;
  executionCount: number;
  tags?: TagSummary[];
  hasNote?: boolean;
}

export interface TradeLogPage {
  items: TradeLogEntry[];
  page: number;
  pageSize: number;
  totalItems: number;
  totalPages: number;
  hasPreviousPage: boolean;
  hasNextPage: boolean;
  accountIds: string[];
  instruments: string[];
}

export type ReportAccountScope = "live" | "simulation" | "combined";

export type WinRate =
  | { state: "calculated"; value: string }
  | { state: "notCalculable" }
  | { state: "unknown" };

export interface TradeReportQuery {
  accountId?: string | null;
  instrument?: string | null;
  status?: TradeStatus | null;
  dateFrom?: string | null;
  dateTo?: string | null;
  tagIds?: number[];
  tagMatchMode?: TagFilterMode;
  separateSimulationAccounts?: boolean;
}

export interface ReportMetrics {
  tradeCount: number;
  closedTradeCount: number;
  openTradeCount: number;
  winningTradeCount: number;
  losingTradeCount: number;
  breakevenTradeCount: number;
  unknownOutcomeTradeCount: number;
  winRate: WinRate;
  realizedGrossPnl: string;
  realizedCommission: MonetaryAmount;
  realizedFee: MonetaryAmount;
  realizedCost: MonetaryAmount;
  realizedNetPnl: MonetaryAmount;
  openCommission: MonetaryAmount;
  openFee: MonetaryAmount;
  openCost: MonetaryAmount;
  rCalculatedTradeCount: number;
  rUnknownTradeCount: number;
  rNotCalculableTradeCount: number;
  totalR: RMultiple;
  averageR: RMultiple;
  missingCostTradeCount: number;
  missingFeeTradeCount: number;
  missingRealizedCostTradeCount: number;
  missingOpenCostTradeCount: number;
}

export interface GroupBarGeometry {
  grossMagnitudePermille: number;
  netMagnitudePermille: number | null;
}

export interface InstrumentReportRow {
  instrument: string;
  contracts: string[];
  metrics: ReportMetrics;
  chart: GroupBarGeometry;
}

export interface TagReportRow {
  tagId: number | null;
  tagName: string;
  isUntagged: boolean;
  metrics: ReportMetrics;
  chart: GroupBarGeometry;
}

export interface AccountReportRow {
  accountId: string;
  displayName: string;
  accountKind: AccountKind;
  isSimulation: boolean;
  metrics: ReportMetrics;
  chart: GroupBarGeometry;
}

export interface DayReportRow {
  dayUtc: string;
  metrics: ReportMetrics;
  chart: GroupBarGeometry;
}

export interface RealizedCurvePoint {
  pointIndex: number;
  tradeId: string;
  fillId?: string;
  accountId: string;
  contract: string;
  instrument: string;
  timestampUtc: string;
  dayUtc: string;
  tradeRealizedGrossPnl: string;
  tradeRealizedCost: MonetaryAmount;
  tradeRealizedNetPnl: MonetaryAmount;
  cumulativeRealizedGrossPnl: string;
  cumulativeRealizedCost: MonetaryAmount;
  cumulativeRealizedNetPnl: MonetaryAmount;
  hasMissingCost: boolean;
  xPermille: number;
  grossYPermille: number;
  netYPermille: number | null;
}

export interface RealizedResultCurve {
  points: RealizedCurvePoint[];
  minValue: string;
  maxValue: string;
  zeroYPermille: number;
  hasUnknownNetSegment: boolean;
}

export interface CurrencyReport {
  currency: string;
  summary: ReportMetrics;
  realizedCurve: RealizedResultCurve;
  byInstrument: InstrumentReportRow[];
  byTag: TagReportRow[];
  byAccount: AccountReportRow[];
  byDay: DayReportRow[];
  hasMultiTagOverlap: boolean;
  hasMultiDayTradeOverlap?: boolean;
}

export interface ReportSection {
  scope: ReportAccountScope;
  label: string;
  isSimulation: boolean;
  tradeCount: number;
  missingCostTradeCount: number;
  missingFeeTradeCount: number;
  accountIds: string[];
  currencies: CurrencyReport[];
}

export interface TradeReport {
  separateSimulationAccounts: boolean;
  isEmpty: boolean;
  totalTradeCount: number;
  liveTradeCount: number;
  simulationTradeCount: number;
  missingCostTradeCount: number;
  missingFeeTradeCount: number;
  currencies: string[];
  sections: ReportSection[];
}

export type RowMode = "execution" | "completedTrade";

export type ColumnRef = { header: string } | { index: number };

export type DecimalSeparator = "." | ",";

export type ThousandsSeparator =
  | ","
  | "."
  | " "
  | "\u00a0"
  | "\u202f"
  | "'"
  | "_";

export type CostSignConvention = "nonNegative" | "negativeAsCost" | "absolute";

export type CompletedTradeCostAllocation =
  | "splitEvenly"
  | "entryOnly"
  | "exitOnly";

export interface CsvFormatConfig {
  delimiter: string;
  quoteChar: string;
  hasHeader: boolean;
  skipRows: number;
  trimFields: boolean;
  ignoreEmptyRows: boolean;
  commentPrefix: string | null;
}

export interface NumberFormatConfig {
  decimalSeparator: DecimalSeparator;
  thousandsSeparator: ThousandsSeparator | null;
  currencySymbols: string[];
  allowParenthesesNegative: boolean;
  costSignConvention: CostSignConvention;
}

export type TimezoneConfig =
  | { mode: "requireExplicit" }
  | { mode: "iana"; timezone: string }
  | { mode: "fixedOffset"; offset: string };

export interface TimestampConfig {
  formats: string[];
  timezone: TimezoneConfig;
}

export interface MappingDefaults {
  accountId: string | null;
  contract: string | null;
}

export interface SideValuesConfig {
  buy: string[];
  sell: string[];
}

export interface DirectionValuesConfig {
  long: string[];
  short: string[];
}

export interface ExecutionColumns {
  fillId: ColumnRef | null;
  orderId: ColumnRef | null;
  sequence: ColumnRef | null;
  timestamp: ColumnRef | null;
  date: ColumnRef | null;
  time: ColumnRef | null;
  timezone: ColumnRef | null;
  accountId: ColumnRef | null;
  contract: ColumnRef | null;
  side: ColumnRef;
  quantity: ColumnRef;
  price: ColumnRef;
  commission: ColumnRef | null;
  fee: ColumnRef | null;
}

export interface CompletedTradeColumns {
  tradeId: ColumnRef | null;
  entryFillId: ColumnRef | null;
  exitFillId: ColumnRef | null;
  entryOrderId: ColumnRef | null;
  exitOrderId: ColumnRef | null;
  accountId: ColumnRef | null;
  contract: ColumnRef | null;
  direction: ColumnRef;
  quantity: ColumnRef;
  entryTimestamp: ColumnRef | null;
  entryDate: ColumnRef | null;
  entryTime: ColumnRef | null;
  exitTimestamp: ColumnRef | null;
  exitDate: ColumnRef | null;
  exitTime: ColumnRef | null;
  timezone: ColumnRef | null;
  entryPrice: ColumnRef;
  exitPrice: ColumnRef;
  commission: ColumnRef | null;
  entryCommission: ColumnRef | null;
  exitCommission: ColumnRef | null;
  fee: ColumnRef | null;
  entryFee: ColumnRef | null;
  exitFee: ColumnRef | null;
}

interface CsvMappingProfileBase {
  schemaVersion: number;
  mappingId: string;
  name: string;
  description: string | null;
  csv: CsvFormatConfig;
  numberFormat: NumberFormatConfig;
  timestamp: TimestampConfig;
  defaults: MappingDefaults;
}

export type CsvMappingProfile =
  | (CsvMappingProfileBase & {
      rowMode: "execution";
      sideValues: SideValuesConfig;
      columns: ExecutionColumns;
    })
  | (CsvMappingProfileBase & {
      rowMode: "completedTrade";
      directionValues: DirectionValuesConfig;
      costAllocation: CompletedTradeCostAllocation;
      columns: CompletedTradeColumns;
    });

export interface CsvInspectOptions {
  csv?: Partial<CsvFormatConfig>;
  maxSampleRows?: number | null;
  maxFileBytes?: number | null;
}

export interface CsvSampleRow {
  lineNumber: number;
  values: string[];
}

export interface CsvInspectResult {
  sourceLabel: string;
  fileSizeBytes: number;
  maxFileBytes: number;
  delimiter: string;
  hasHeader: boolean;
  headerLineNumber: number | null;
  headers: string[];
  duplicateHeaders: string[];
  columnCount: number;
  sampleRows: CsvSampleRow[];
  sampleIssues: RowIssue[];
  detectedDelimiterHint: string | null;
}

export interface CsvInspectRequest {
  source: CsvPreviewSource;
  options?: CsvInspectOptions;
}

export interface StoredImportMapping {
  mappingId: string;
  name: string;
  description: string | null;
  sourceFormat: string;
  rowMode: RowMode;
  mappingSchemaVersion: number;
  mappingJson: string;
  isBuiltIn: boolean;
  createdAtUtc: string | null;
  updatedAtUtc: string | null;
}

export interface SaveImportMappingInput {
  mappingJson: string;
}

export type DstResolutionChoice =
  | "earlier"
  | "later"
  | "preTransitionOffset"
  | "postTransitionOffset"
  | "rejectRow";

export type DstFoldChoice = "earlier" | "later";

export interface TimezoneCandidate {
  value: string;
  label: string;
}

export interface DstTransitionOption {
  choice: DstResolutionChoice;
  label: string;
  offset: string;
  abbreviation: string;
  timestampUtc: string | null;
}

export interface ImportPreviewOptions {
  defaultAccountId?: string | null;
  defaultContract?: string | null;
  timezoneOverride?: string | null;
  abbreviationResolutions?: Record<string, string>;
  dstResolutions?: Record<string, DstResolutionChoice>;
  defaultDstFoldChoice?: DstFoldChoice | null;
  maxFileBytes?: number | null;
  includeCalcSimulation?: boolean;
}

export type CsvPreviewSource =
  | {
      kind: "inlineText";
      label: string;
      content: string;
    }
  | {
      kind: "inlineBytes";
      label: string;
      bytesBase64: string;
    };

export type CsvPreviewMapping =
  | { kind: "byId"; mappingId: string }
  | { kind: "inlineJson"; mappingJson: string };

export interface CsvImportPreviewRequest {
  source: CsvPreviewSource;
  mapping: CsvPreviewMapping;
  options?: ImportPreviewOptions;
}

export type DuplicateStatus =
  | { state: "new" }
  | { state: "existingInDatabase" }
  | { state: "duplicateInFile"; firstLineNumber: number };

export type ExecutionOrigin = "execution" | "tradeEntry" | "tradeExit";

export interface PreviewExecution {
  sourceLineNumber: number;
  origin: ExecutionOrigin;
  fillId: string;
  orderId: string | null;
  sequence: number | null;
  timestampUtc: string;
  accountId: string;
  contract: string;
  side: Side;
  quantity: string;
  price: string;
  commission: string | null;
  fee: string | null;
  duplicateStatus: DuplicateStatus;
}

export interface RowIssue {
  lineNumber: number;
  field: string;
  rawValue: string | null;
  message: string;
}

export type PreviewRowStatus =
  | "new"
  | "duplicate"
  | "partialDuplicate"
  | "invalid"
  | "needsUserInput";

export interface PreviewRow {
  lineNumber: number;
  status: PreviewRowStatus;
  executions: PreviewExecution[];
  issues: RowIssue[];
  questionIds: string[];
}

export type ImportQuestion =
  | {
      kind: "missingTimezone";
      questionId: string;
      affectedLineNumbers: number[];
      sampleValues: string[];
      prompt: string;
      suggestedTimezones: TimezoneCandidate[];
    }
  | {
      kind: "ambiguousTimezoneAbbreviation";
      questionId: string;
      abbreviation: string;
      affectedLineNumbers: number[];
      sampleValues: string[];
      prompt: string;
      candidates: TimezoneCandidate[];
    }
  | {
      kind: "ambiguousDstTransition";
      questionId: string;
      lineNumber: number;
      field: string;
      timezone: string;
      rawValue: string;
      prompt: string;
      options: DstTransitionOption[];
    }
  | {
      kind: "nonExistentDstTransition";
      questionId: string;
      lineNumber: number;
      field: string;
      timezone: string;
      rawValue: string;
      prompt: string;
      options: DstTransitionOption[];
    };

export interface AccountPreviewSummary {
  accountId: string;
  existsInDatabase: boolean;
  newExecutions: number;
  duplicateInDatabaseExecutions: number;
  duplicateInFileExecutions: number;
  contracts: string[];
}

export interface ImportPreviewSummary {
  totalDataRows: number;
  newRows: number;
  duplicateRows: number;
  partialDuplicateRows: number;
  invalidRows: number;
  needsUserInputRows: number;
  totalGeneratedExecutions: number;
  newExecutions: number;
  duplicateInDatabaseExecutions: number;
  duplicateInFileExecutions: number;
  pendingQuestionCount: number;
  missingAccounts: string[];
  missingInstruments: string[];
}

export type PreviewSimulation =
  | {
      state: "calculated";
      affectedAccounts: string[];
      existingFillCount: number;
      newFillCount: number;
      output: CalculationOutput;
    }
  | {
      state: "skipped";
      reason: string;
      missingInstruments: string[];
    }
  | {
      state: "failed";
      error: string;
    };

export interface ImportPreviewResult {
  importerId: string;
  mappingId: string;
  mappingName: string;
  rowMode: RowMode;
  sourceLabel: string;
  sourceSha256: string;
  databaseStateFingerprint: string | null;
  decisionFingerprint: string;
  fileSizeBytes: number;
  maxFileBytes: number;
  headers: string[];
  warnings: string[];
  readyToImport: boolean;
  summary: ImportPreviewSummary;
  accountSummaries: AccountPreviewSummary[];
  questions: ImportQuestion[];
  rows: PreviewRow[];
  candidateFills: PreviewExecution[];
  simulation: PreviewSimulation;
}

export type ImportBatchStatus = "committed" | "undone";

export interface ImportBatchAccountSummary {
  accountId: string;
  importedExecutions: number;
}

export interface ImportBatchRecord {
  batchId: string;
  importerId: string;
  mappingId: string;
  mappingName: string;
  rowMode: RowMode;
  sourceLabel: string;
  sourceSha256: string;
  fileSizeBytes: number;
  totalDataRows: number;
  importedExecutions: number;
  duplicateInDatabaseExecutions: number;
  duplicateInFileExecutions: number;
  status: ImportBatchStatus;
  importedAtUtc: string;
  undoneAtUtc: string | null;
  accounts: ImportBatchAccountSummary[];
}

export interface ImportConfirmationExpectation {
  expectedDatabaseStateFingerprint: string;
  expectedSourceSha256: string;
  expectedDecisionFingerprint: string;
}

export interface CsvImportConfirmRequest {
  source: CsvPreviewSource;
  mapping: CsvPreviewMapping;
  options?: ImportPreviewOptions;
  expectation: ImportConfirmationExpectation;
}

export type ImportCommitStatus = "committed" | "noNewExecutions";

export interface ImportCommitResult {
  status: ImportCommitStatus;
  batch: ImportBatchRecord | null;
  importedExecutions: number;
  duplicateInDatabaseExecutions: number;
  duplicateInFileExecutions: number;
  affectedAccounts: string[];
  calculation: CalculationOutput | null;
  databaseStateFingerprint: string;
}

export interface UndoImportBatchResult {
  batch: ImportBatchRecord;
  removedExecutions: number;
  affectedAccounts: string[];
  calculation: CalculationOutput;
  databaseStateFingerprint: string;
}

export async function fetchAppStatus(): Promise<AppStatus> {
  return invoke<AppStatus>("get_app_status");
}

export async function getJournalInfo(): Promise<IpcResponse<JournalInfo>> {
  return invoke<IpcResponse<JournalInfo>>("v1_get_journal_info");
}

export async function listAccounts(
  includeArchived = false,
): Promise<IpcResponse<AccountRecord[]>> {
  return invoke<IpcResponse<AccountRecord[]>>("v1_list_accounts", {
    includeArchived,
  });
}

export async function createAccount(
  input: CreateAccountInput,
  expectedWorkspaceEpoch: number = INITIAL_WORKSPACE_EPOCH,
): Promise<IpcResponse<AccountRecord>> {
  return invoke<IpcResponse<AccountRecord>>("v1_create_account", {
    input,
    expectedWorkspaceEpoch,
  });
}

export async function updateAccount(
  input: UpdateAccountInput,
  expectedWorkspaceEpoch: number = INITIAL_WORKSPACE_EPOCH,
): Promise<IpcResponse<AccountRecord>> {
  return invoke<IpcResponse<AccountRecord>>("v1_update_account", {
    input,
    expectedWorkspaceEpoch,
  });
}

export async function setAccountArchived(
  accountId: string,
  archived: boolean,
  expectedWorkspaceEpoch: number = INITIAL_WORKSPACE_EPOCH,
): Promise<IpcResponse<AccountRecord>> {
  return invoke<IpcResponse<AccountRecord>>("v1_set_account_archived", {
    accountId,
    archived,
    expectedWorkspaceEpoch,
  });
}

export async function deleteAccount(
  accountId: string,
  expectedWorkspaceEpoch: number = INITIAL_WORKSPACE_EPOCH,
): Promise<IpcResponse<DeleteResult>> {
  return invoke<IpcResponse<DeleteResult>>("v1_delete_account", {
    accountId,
    expectedWorkspaceEpoch,
  });
}

export async function listInstruments(): Promise<
  IpcResponse<InstrumentRecord[]>
> {
  return invoke<IpcResponse<InstrumentRecord[]>>("v1_list_instruments");
}

export async function createInstrument(
  input: CreateInstrumentInput,
  expectedWorkspaceEpoch: number = INITIAL_WORKSPACE_EPOCH,
): Promise<IpcResponse<InstrumentRecord>> {
  return invoke<IpcResponse<InstrumentRecord>>("v1_create_instrument", {
    input,
    expectedWorkspaceEpoch,
  });
}

export async function updateInstrument(
  input: UpdateInstrumentInput,
  expectedWorkspaceEpoch: number = INITIAL_WORKSPACE_EPOCH,
): Promise<IpcResponse<InstrumentRecord>> {
  return invoke<IpcResponse<InstrumentRecord>>("v1_update_instrument", {
    input,
    expectedWorkspaceEpoch,
  });
}

export async function deleteInstrument(
  symbol: string,
  expectedWorkspaceEpoch: number = INITIAL_WORKSPACE_EPOCH,
): Promise<IpcResponse<DeleteResult>> {
  return invoke<IpcResponse<DeleteResult>>("v1_delete_instrument", {
    symbol,
    expectedWorkspaceEpoch,
  });
}

export async function listFills(
  accountId: string | null = null,
  contract: string | null = null,
): Promise<IpcResponse<StoredFill[]>> {
  return invoke<IpcResponse<StoredFill[]>>("v1_list_fills", {
    accountId,
    contract,
  });
}

function assertSafeSequence(sequence: number | null | undefined): void {
  if (sequence === null || sequence === undefined) {
    return;
  }
  if (!Number.isSafeInteger(sequence) || sequence < 0) {
    const error: IpcErrorPayload = {
      apiVersion: IPC_API_VERSION,
      code: "VALIDATION_ERROR",
      message: `sequence must be a non-negative safe integer <= ${MAX_SAFE_SEQUENCE}`,
    };
    throw error;
  }
}

export async function recordFill(
  input: NewFillInput,
  expectedWorkspaceEpoch: number = INITIAL_WORKSPACE_EPOCH,
): Promise<IpcResponse<StoredFill>> {
  assertSafeSequence(input.sequence);
  return invoke<IpcResponse<StoredFill>>("v1_record_fill", {
    input,
    expectedWorkspaceEpoch,
  });
}

export async function recordFills(
  inputs: NewFillInput[],
  expectedWorkspaceEpoch: number = INITIAL_WORKSPACE_EPOCH,
): Promise<IpcResponse<StoredFill[]>> {
  for (const input of inputs) {
    assertSafeSequence(input.sequence);
  }
  return invoke<IpcResponse<StoredFill[]>>("v1_record_fills", {
    inputs,
    expectedWorkspaceEpoch,
  });
}

export async function deleteFill(
  fillRowId: number,
  expectedWorkspaceEpoch: number = INITIAL_WORKSPACE_EPOCH,
): Promise<IpcResponse<DeleteResult>> {
  return invoke<IpcResponse<DeleteResult>>("v1_delete_fill", {
    fillRowId,
    expectedWorkspaceEpoch,
  });
}

export async function listTradeRisks(
  accountId: string | null = null,
): Promise<IpcResponse<StoredTradeRisk[]>> {
  return invoke<IpcResponse<StoredTradeRisk[]>>("v1_list_trade_risks", {
    accountId,
  });
}

export async function setTradeRisk(
  input: TradeRiskInput,
  expectedWorkspaceEpoch: number = INITIAL_WORKSPACE_EPOCH,
): Promise<IpcResponse<StoredTradeRisk>> {
  return invoke<IpcResponse<StoredTradeRisk>>("v1_set_trade_risk", {
    input,
    expectedWorkspaceEpoch,
  });
}

export async function deleteTradeRisk(
  expectedIdentity: TradeIdentity,
  expectedWorkspaceEpoch: number = INITIAL_WORKSPACE_EPOCH,
): Promise<IpcResponse<DeleteResult>> {
  return invoke<IpcResponse<DeleteResult>>("v1_delete_trade_risk", {
    expectedIdentity,
    expectedWorkspaceEpoch,
  });
}

export async function deleteInvalidatedTradeRisk(
  expectedIdentity: TradeIdentity,
  expectedWorkspaceEpoch: number = INITIAL_WORKSPACE_EPOCH,
): Promise<IpcResponse<DeleteResult>> {
  return invoke<IpcResponse<DeleteResult>>(
    "v1_delete_invalidated_trade_risk",
    { expectedIdentity, expectedWorkspaceEpoch },
  );
}

export async function recalculateTrades(
  accountId: string | null = null,
  expectedWorkspaceEpoch: number = INITIAL_WORKSPACE_EPOCH,
): Promise<IpcResponse<CalculationOutput>> {
  return invoke<IpcResponse<CalculationOutput>>("v1_recalculate_trades", {
    accountId,
    expectedWorkspaceEpoch,
  });
}

export async function listTrades(
  accountId: string | null = null,
): Promise<IpcResponse<Trade[]>> {
  return invoke<IpcResponse<Trade[]>>("v1_list_trades", { accountId });
}

export async function queryTrades(
  query: TradeLogQuery = {},
): Promise<IpcResponse<TradeLogPage>> {
  return invoke<IpcResponse<TradeLogPage>>("v1_query_trades", { query });
}

export async function queryReport(
  query: TradeReportQuery = {},
): Promise<IpcResponse<TradeReport>> {
  return invoke<IpcResponse<TradeReport>>("v1_query_report", { query });
}

export async function getTrade(tradeId: string): Promise<IpcResponse<Trade>> {
  return invoke<IpcResponse<Trade>>("v1_get_trade", { tradeId });
}

export async function getTradeByAnchor(
  anchor: TradeRiskAnchor,
): Promise<IpcResponse<Trade>> {
  return invoke<IpcResponse<Trade>>("v1_get_trade_by_anchor", { anchor });
}

export async function getTradeByIdentity(
  expectedIdentity: TradeIdentity,
): Promise<IpcResponse<Trade>> {
  return invoke<IpcResponse<Trade>>("v1_get_trade_by_identity", {
    expectedIdentity,
  });
}

export function tradeAnchorKey(anchor: TradeRiskAnchor): string {
  return `${anchor.accountId.length}:${anchor.accountId}:${anchor.contract.length}:${anchor.contract}:${anchor.openingFillId}`;
}

export function tradeAnchorFromTrade(trade: Trade): TradeRiskAnchor | null {
  const openingLeg = trade.legs[0];
  if (!openingLeg) {
    return null;
  }
  return {
    accountId: trade.accountId,
    contract: trade.contract,
    openingFillId: openingLeg.fillId,
  };
}

/**
 * Purely textual base-10 canonicalization for exact identity equality
 * (e.g. "2.00" -> "2", "01.50" -> "1.5") without any numeric or floating-point
 * conversion.
 */
function canonicalDecimalText(raw: string): string {
  const trimmed = raw.trim();
  if (!/^[+-]?\d+(\.\d+)?$/.test(trimmed)) {
    return trimmed;
  }
  const negative = trimmed.startsWith("-");
  const unsigned =
    trimmed.startsWith("+") || trimmed.startsWith("-")
      ? trimmed.slice(1)
      : trimmed;
  const [rawInt, rawFrac = ""] = unsigned.split(".");
  const intPart = rawInt.replace(/^0+(?=\d)/, "");
  const fracPart = rawFrac.replace(/0+$/, "");
  if (intPart === "0" && fracPart === "") {
    return "0";
  }
  const sign = negative ? "-" : "";
  return fracPart ? `${sign}${intPart}.${fracPart}` : `${sign}${intPart}`;
}

export function tradeIdentityKey(identity: TradeIdentity): string {
  const qty = canonicalDecimalText(identity.openingQuantity);
  return [
    `${identity.accountId.length}:${identity.accountId}`,
    `${identity.contract.length}:${identity.contract}`,
    `${identity.openingFillId.length}:${identity.openingFillId}`,
    identity.openingSide,
    identity.openingRole,
    `${qty.length}:${qty}`,
    identity.currency,
  ].join("|");
}

export function tradeIdentitiesEqual(
  a: TradeIdentity | null,
  b: TradeIdentity | null,
): boolean {
  if (!a || !b) {
    return false;
  }
  return tradeIdentityKey(a) === tradeIdentityKey(b);
}

export function tradeIdentityFromTrade(trade: Trade): TradeIdentity | null {
  const openingLeg = trade.legs[0];
  if (!openingLeg) {
    return null;
  }
  return {
    accountId: trade.accountId,
    contract: trade.contract,
    openingFillId: openingLeg.fillId,
    openingSide: trade.side,
    openingRole: openingLeg.role,
    openingQuantity: canonicalDecimalText(openingLeg.quantity),
    currency: trade.currency,
  };
}

export async function listPositions(
  accountId: string | null = null,
): Promise<IpcResponse<Position[]>> {
  return invoke<IpcResponse<Position[]>>("v1_list_positions", { accountId });
}

export async function listImportMappings(): Promise<
  IpcResponse<StoredImportMapping[]>
> {
  return invoke<IpcResponse<StoredImportMapping[]>>("v1_list_import_mappings");
}

export async function saveImportMapping(
  input: SaveImportMappingInput,
  expectedWorkspaceEpoch: number = INITIAL_WORKSPACE_EPOCH,
): Promise<IpcResponse<StoredImportMapping>> {
  return invoke<IpcResponse<StoredImportMapping>>("v1_save_import_mapping", {
    input,
    expectedWorkspaceEpoch,
  });
}

export async function deleteImportMapping(
  mappingId: string,
  expectedWorkspaceEpoch: number = INITIAL_WORKSPACE_EPOCH,
): Promise<IpcResponse<DeleteResult>> {
  return invoke<IpcResponse<DeleteResult>>("v1_delete_import_mapping", {
    mappingId,
    expectedWorkspaceEpoch,
  });
}

export async function inspectCsvSource(
  request: CsvInspectRequest,
): Promise<IpcResponse<CsvInspectResult>> {
  return invoke<IpcResponse<CsvInspectResult>>("v1_inspect_csv_source", {
    request,
  });
}

export async function previewCsvImport(
  request: CsvImportPreviewRequest,
): Promise<IpcResponse<ImportPreviewResult>> {
  return invoke<IpcResponse<ImportPreviewResult>>("v1_preview_csv_import", {
    request,
  });
}

export async function confirmCsvImport(
  request: CsvImportConfirmRequest,
  expectedWorkspaceEpoch: number = INITIAL_WORKSPACE_EPOCH,
): Promise<IpcResponse<ImportCommitResult>> {
  return invoke<IpcResponse<ImportCommitResult>>("v1_confirm_csv_import", {
    request,
    expectedWorkspaceEpoch,
  });
}

export async function listImportBatches(
  includeUndone = false,
): Promise<IpcResponse<ImportBatchRecord[]>> {
  return invoke<IpcResponse<ImportBatchRecord[]>>("v1_list_import_batches", {
    includeUndone,
  });
}

export async function undoImportBatch(
  batchId: string,
  expectedWorkspaceEpoch: number = INITIAL_WORKSPACE_EPOCH,
): Promise<IpcResponse<UndoImportBatchResult>> {
  return invoke<IpcResponse<UndoImportBatchResult>>("v1_undo_import_batch", {
    batchId,
    expectedWorkspaceEpoch,
  });
}

export async function listTags(): Promise<IpcResponse<TagRecord[]>> {
  return invoke<IpcResponse<TagRecord[]>>("v1_list_tags");
}

export async function createTag(
  input: CreateTagInput,
  expectedWorkspaceEpoch: number = INITIAL_WORKSPACE_EPOCH,
): Promise<IpcResponse<TagRecord>> {
  return invoke<IpcResponse<TagRecord>>("v1_create_tag", {
    input,
    expectedWorkspaceEpoch,
  });
}

export async function renameTag(
  input: RenameTagInput,
  expectedWorkspaceEpoch: number = INITIAL_WORKSPACE_EPOCH,
): Promise<IpcResponse<TagRecord>> {
  return invoke<IpcResponse<TagRecord>>("v1_rename_tag", {
    input,
    expectedWorkspaceEpoch,
  });
}

export async function deleteTag(
  tagId: number,
  expectedWorkspaceEpoch: number = INITIAL_WORKSPACE_EPOCH,
): Promise<IpcResponse<DeleteResult>> {
  return invoke<IpcResponse<DeleteResult>>("v1_delete_tag", {
    tagId,
    expectedWorkspaceEpoch,
  });
}

export async function getTradeAnnotations(
  expectedIdentity: TradeIdentity,
): Promise<IpcResponse<TradeAnnotations>> {
  return invoke<IpcResponse<TradeAnnotations>>("v1_get_trade_annotations", {
    expectedIdentity,
  });
}

export async function attachTradeTag(
  input: TradeTagMutationInput,
  expectedWorkspaceEpoch: number = INITIAL_WORKSPACE_EPOCH,
): Promise<IpcResponse<TradeAnnotations>> {
  return invoke<IpcResponse<TradeAnnotations>>("v1_attach_trade_tag", {
    input,
    expectedWorkspaceEpoch,
  });
}

export async function detachTradeTag(
  input: TradeTagMutationInput,
  expectedWorkspaceEpoch: number = INITIAL_WORKSPACE_EPOCH,
): Promise<IpcResponse<TradeAnnotations>> {
  return invoke<IpcResponse<TradeAnnotations>>("v1_detach_trade_tag", {
    input,
    expectedWorkspaceEpoch,
  });
}

export async function setTradeNote(
  input: SetTradeNoteInput,
  expectedWorkspaceEpoch: number = INITIAL_WORKSPACE_EPOCH,
): Promise<IpcResponse<TradeNoteRecord>> {
  return invoke<IpcResponse<TradeNoteRecord>>("v1_set_trade_note", {
    input,
    expectedWorkspaceEpoch,
  });
}

export async function deleteTradeNote(
  expectedIdentity: TradeIdentity,
  expectedWorkspaceEpoch: number = INITIAL_WORKSPACE_EPOCH,
): Promise<IpcResponse<DeleteResult>> {
  return invoke<IpcResponse<DeleteResult>>("v1_delete_trade_note", {
    expectedIdentity,
    expectedWorkspaceEpoch,
  });
}

export async function listBackups(): Promise<IpcResponse<BackupRecord[]>> {
  return invoke<IpcResponse<BackupRecord[]>>("v1_list_backups");
}

export async function createBackup(
  request: CreateBackupRequest = {},
  expectedWorkspaceEpoch: number = INITIAL_WORKSPACE_EPOCH,
): Promise<IpcResponse<BackupDownloadPayload>> {
  return invoke<IpcResponse<BackupDownloadPayload>>("v1_create_backup", {
    request,
    expectedWorkspaceEpoch,
  });
}

export async function downloadBackup(
  backupId: string,
): Promise<IpcResponse<BackupDownloadPayload>> {
  return invoke<IpcResponse<BackupDownloadPayload>>("v1_download_backup", {
    backupId,
  });
}

export async function inspectBackup(
  request: InspectBackupRequest,
): Promise<IpcResponse<BackupInspection>> {
  return invoke<IpcResponse<BackupInspection>>("v1_inspect_backup", {
    request,
  });
}

export async function restoreBackup(
  request: RestoreBackupRequest,
  expectedWorkspaceEpoch: number = INITIAL_WORKSPACE_EPOCH,
): Promise<IpcResponse<RestoreBackupResult>> {
  return invoke<IpcResponse<RestoreBackupResult>>("v1_restore_backup", {
    request,
    expectedWorkspaceEpoch,
  });
}

export async function exportCsv(
  query: CsvExportQuery = {},
): Promise<IpcResponse<CsvExportResult>> {
  return invoke<IpcResponse<CsvExportResult>>("v1_export_csv", { query });
}

export async function getDemoStatus(): Promise<IpcResponse<DemoModeStatus>> {
  return invoke<IpcResponse<DemoModeStatus>>("v1_get_demo_status");
}

export async function enterDemoMode(
  request: EnterDemoModeRequest = {},
): Promise<IpcResponse<DemoModeTransitionResult>> {
  return invoke<IpcResponse<DemoModeTransitionResult>>("v1_enter_demo_mode", {
    request,
  });
}

export async function exitDemoMode(): Promise<
  IpcResponse<DemoModeTransitionResult>
> {
  return invoke<IpcResponse<DemoModeTransitionResult>>("v1_exit_demo_mode");
}

export async function resetDemoMode(
  request: EnterDemoModeRequest = {},
): Promise<IpcResponse<DemoModeTransitionResult>> {
  return invoke<IpcResponse<DemoModeTransitionResult>>("v1_reset_demo_mode", {
    request,
  });
}

export async function removeDemoData(): Promise<
  IpcResponse<RemoveDemoDataResult>
> {
  return invoke<IpcResponse<RemoveDemoDataResult>>("v1_remove_demo_data");
}

export function formatBackupReason(reason: BackupReason): string {
  switch (reason.kind) {
    case "manual":
      return "Manual backup";
    case "preRestore":
      return "Auto (before restore)";
    case "preSchemaUpgrade":
      return `Auto (before upgrade v${reason.fromVersion} -> v${reason.toVersion})`;
  }
}

export function formatDuplicateStatus(status: DuplicateStatus): string {
  if (status.state === "new") {
    return "New";
  }
  if (status.state === "existingInDatabase") {
    return "Duplicate (in database)";
  }
  return `Duplicate (line ${status.firstLineNumber})`;
}

export function formatExecutionOrigin(origin: ExecutionOrigin): string {
  if (origin === "tradeEntry") {
    return "Trade entry";
  }
  if (origin === "tradeExit") {
    return "Trade exit";
  }
  return "Execution";
}

export function formatByteSize(bytes: number): string {
  if (bytes < 1024) {
    return `${bytes} B`;
  }
  if (bytes < 1024 * 1024) {
    return `${(bytes / 1024).toFixed(1)} KB`;
  }
  return `${(bytes / (1024 * 1024)).toFixed(2)} MB`;
}

export function formatCents(cents: number): string {
  const sign = cents < 0 ? "-" : "";
  const absCents = Math.abs(cents);
  const dollars = Math.floor(absCents / 100);
  const remainder = String(absCents % 100).padStart(2, "0");
  return `${sign}$${dollars}.${remainder}`;
}

export function formatMonetaryAmount(
  amount: MonetaryAmount,
  currency?: string,
): string {
  if (amount.state === "unknown") {
    return "Unknown";
  }
  return currency ? `${amount.value} ${currency}` : amount.value;
}

export function formatOptionalMonetaryAmount(
  amount: MonetaryAmount | null,
  currency?: string,
): string {
  if (amount === null) {
    return "—";
  }
  return formatMonetaryAmount(amount, currency);
}

export function formatOptionalDecimal(
  value: string | null,
  currency?: string,
): string {
  if (value === null) {
    return "—";
  }
  return currency ? `${value} ${currency}` : value;
}

export function decimalSign(value: string): "positive" | "negative" | "zero" {
  const trimmed = value.trim();
  let hasNonZeroDigit = false;
  for (let i = 0; i < trimmed.length; i += 1) {
    const ch = trimmed[i];
    if (ch >= "1" && ch <= "9") {
      hasNonZeroDigit = true;
      break;
    }
  }
  if (!hasNonZeroDigit) {
    return "zero";
  }
  return trimmed.startsWith("-") ? "negative" : "positive";
}

export function formatLegRole(role: LegRole): string {
  switch (role) {
    case "open":
      return "Open";
    case "add":
      return "Add";
    case "partialClose":
      return "Partial Close";
    case "close":
      return "Close";
    case "reversalClose":
      return "Reversal Close";
    case "reversalOpen":
      return "Reversal Open";
  }
}

export function formatRMultiple(r: RMultiple): string {
  if (r.state === "calculated") {
    return `${r.value}R`;
  }
  if (r.state === "unknown") {
    return "Unknown";
  }
  return "Not calculable";
}

export function formatWinRate(winRate: WinRate): string {
  if (winRate.state === "calculated") {
    return `${winRate.value}%`;
  }
  if (winRate.state === "unknown") {
    return "Unknown";
  }
  return "Not calculable";
}

export function formatIpcError(err: unknown): string {
  if (
    typeof err === "object" &&
    err !== null &&
    "code" in err &&
    "message" in err &&
    typeof (err as IpcErrorPayload).code === "string" &&
    typeof (err as IpcErrorPayload).message === "string"
  ) {
    const payload = err as IpcErrorPayload;
    return `[${payload.code}] ${payload.message}`;
  }
  if (err instanceof Error) {
    return err.message;
  }
  if (typeof err === "string" && err.length > 0) {
    return err;
  }
  return "Unable to invoke the Rust backend. Launch via Tauri desktop mode.";
}
