import { invoke } from "@tauri-apps/api/core";

export const IPC_API_VERSION = 1 as const;
export const MAX_SAFE_SEQUENCE = Number.MAX_SAFE_INTEGER;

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
  createdAtUtc: string;
}

export interface TradeRiskAnchor {
  accountId: string;
  contract: string;
  openingFillId: string;
}

export interface TradeRiskInput {
  accountId: string;
  contract: string;
  openingFillId: string;
  currency: string;
  initialRisk?: string | null;
}

export interface StoredTradeRisk {
  tradeId: string | null;
  accountId: string;
  contract: string;
  openingFillId: string;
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
): Promise<IpcResponse<AccountRecord>> {
  return invoke<IpcResponse<AccountRecord>>("v1_create_account", { input });
}

export async function updateAccount(
  input: UpdateAccountInput,
): Promise<IpcResponse<AccountRecord>> {
  return invoke<IpcResponse<AccountRecord>>("v1_update_account", { input });
}

export async function setAccountArchived(
  accountId: string,
  archived: boolean,
): Promise<IpcResponse<AccountRecord>> {
  return invoke<IpcResponse<AccountRecord>>("v1_set_account_archived", {
    accountId,
    archived,
  });
}

export async function deleteAccount(
  accountId: string,
): Promise<IpcResponse<DeleteResult>> {
  return invoke<IpcResponse<DeleteResult>>("v1_delete_account", { accountId });
}

export async function listInstruments(): Promise<
  IpcResponse<InstrumentRecord[]>
> {
  return invoke<IpcResponse<InstrumentRecord[]>>("v1_list_instruments");
}

export async function createInstrument(
  input: CreateInstrumentInput,
): Promise<IpcResponse<InstrumentRecord>> {
  return invoke<IpcResponse<InstrumentRecord>>("v1_create_instrument", {
    input,
  });
}

export async function updateInstrument(
  input: UpdateInstrumentInput,
): Promise<IpcResponse<InstrumentRecord>> {
  return invoke<IpcResponse<InstrumentRecord>>("v1_update_instrument", {
    input,
  });
}

export async function deleteInstrument(
  symbol: string,
): Promise<IpcResponse<DeleteResult>> {
  return invoke<IpcResponse<DeleteResult>>("v1_delete_instrument", { symbol });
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
): Promise<IpcResponse<StoredFill>> {
  assertSafeSequence(input.sequence);
  return invoke<IpcResponse<StoredFill>>("v1_record_fill", { input });
}

export async function recordFills(
  inputs: NewFillInput[],
): Promise<IpcResponse<StoredFill[]>> {
  for (const input of inputs) {
    assertSafeSequence(input.sequence);
  }
  return invoke<IpcResponse<StoredFill[]>>("v1_record_fills", { inputs });
}

export async function deleteFill(
  fillRowId: number,
): Promise<IpcResponse<DeleteResult>> {
  return invoke<IpcResponse<DeleteResult>>("v1_delete_fill", { fillRowId });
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
): Promise<IpcResponse<StoredTradeRisk>> {
  return invoke<IpcResponse<StoredTradeRisk>>("v1_set_trade_risk", { input });
}

export async function deleteTradeRisk(
  anchor: TradeRiskAnchor,
): Promise<IpcResponse<DeleteResult>> {
  return invoke<IpcResponse<DeleteResult>>("v1_delete_trade_risk", {
    anchor,
  });
}

export async function recalculateTrades(
  accountId: string | null = null,
): Promise<IpcResponse<CalculationOutput>> {
  return invoke<IpcResponse<CalculationOutput>>("v1_recalculate_trades", {
    accountId,
  });
}

export async function listTrades(
  accountId: string | null = null,
): Promise<IpcResponse<Trade[]>> {
  return invoke<IpcResponse<Trade[]>>("v1_list_trades", { accountId });
}

export async function listPositions(
  accountId: string | null = null,
): Promise<IpcResponse<Position[]>> {
  return invoke<IpcResponse<Position[]>>("v1_list_positions", { accountId });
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

export function formatRMultiple(r: RMultiple): string {
  if (r.state === "calculated") {
    return `${r.value}R`;
  }
  if (r.state === "unknown") {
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
