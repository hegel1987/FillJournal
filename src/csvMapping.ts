import {
  ColumnRef,
  CompletedTradeColumns,
  CompletedTradeCostAllocation,
  CostSignConvention,
  CsvFormatConfig,
  CsvMappingProfile,
  DecimalSeparator,
  DirectionValuesConfig,
  ExecutionColumns,
  MappingDefaults,
  NumberFormatConfig,
  RowMode,
  SideValuesConfig,
  ThousandsSeparator,
  TimestampConfig,
  TimezoneConfig,
} from "./ipc";

export const BUILTIN_MAPPING_IDS = [
  "generic-executions-iso",
  "generic-executions-eu",
  "generic-completed-trades",
] as const;

export const COMMON_TIMESTAMP_FORMAT_PRESETS: Array<{
  label: string;
  formats: string[];
}> = [
  {
    label: "ISO 8601 / RFC 3339 (YYYY-MM-DD HH:MM:SS)",
    formats: [
      "rfc3339",
      "%Y-%m-%dT%H:%M:%S%.f",
      "%Y-%m-%d %H:%M:%S%.f",
      "%Y-%m-%d %H:%M:%S",
    ],
  },
  {
    label: "European (DD.MM.YYYY HH:MM:SS)",
    formats: [
      "%d.%m.%Y %H:%M:%S%.f",
      "%d.%m.%Y %H:%M:%S",
      "%d.%m.%Y %H:%M",
    ],
  },
  {
    label: "US Slash (MM/DD/YYYY HH:MM:SS)",
    formats: [
      "%m/%d/%Y %H:%M:%S%.f",
      "%m/%d/%Y %H:%M:%S",
      "%m/%d/%Y %I:%M:%S %p",
      "%m/%d/%Y %H:%M",
    ],
  },
  {
    label: "ISO Slash (YYYY/MM/DD HH:MM:SS)",
    formats: [
      "%Y/%m/%d %H:%M:%S%.f",
      "%Y/%m/%d %H:%M:%S",
      "%Y/%m/%d %H:%M",
    ],
  },
];

export const DEFAULT_CSV_FORMAT: CsvFormatConfig = {
  delimiter: ",",
  quoteChar: "\"",
  hasHeader: true,
  skipRows: 0,
  trimFields: true,
  ignoreEmptyRows: true,
  commentPrefix: null,
};

export const DEFAULT_NUMBER_FORMAT: NumberFormatConfig = {
  decimalSeparator: ".",
  thousandsSeparator: null,
  currencySymbols: [],
  allowParenthesesNegative: false,
  costSignConvention: "nonNegative",
};

export const DEFAULT_SIDE_VALUES: SideValuesConfig = {
  buy: ["buy", "b", "bot", "bought", "long"],
  sell: ["sell", "s", "sld", "sold", "short"],
};

export const DEFAULT_DIRECTION_VALUES: DirectionValuesConfig = {
  long: ["long", "buy", "b", "l"],
  short: ["short", "sell", "s"],
};

export const DEFAULT_TIMESTAMP_CONFIG: TimestampConfig = {
  formats: [
    "rfc3339",
    "%Y-%m-%dT%H:%M:%S%.f",
    "%Y-%m-%d %H:%M:%S%.f",
    "%Y-%m-%d %H:%M:%S",
  ],
  timezone: { mode: "requireExplicit" },
};

export const DEFAULT_EXECUTION_COLUMNS: ExecutionColumns = {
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
};

export const DEFAULT_COMPLETED_TRADE_COLUMNS: CompletedTradeColumns = {
  tradeId: { header: "trade_id" },
  entryFillId: null,
  exitFillId: null,
  entryOrderId: null,
  exitOrderId: null,
  accountId: { header: "account_id" },
  contract: { header: "contract" },
  direction: { header: "direction" },
  quantity: { header: "quantity" },
  entryTimestamp: { header: "entry_time" },
  entryDate: null,
  entryTime: null,
  exitTimestamp: { header: "exit_time" },
  exitDate: null,
  exitTime: null,
  timezone: { header: "timezone" },
  entryPrice: { header: "entry_price" },
  exitPrice: { header: "exit_price" },
  commission: { header: "commission" },
  entryCommission: null,
  exitCommission: null,
  fee: { header: "fee" },
  entryFee: null,
  exitFee: null,
};

export function createBuiltinStarterProfile(
  mappingId: string,
): CsvMappingProfile {
  if (mappingId === "generic-executions-eu") {
    return {
      schemaVersion: 1,
      mappingId: "generic-executions-eu",
      name: "Generic Executions (European Semicolon / Comma Decimal)",
      description:
        "Semicolon-delimited execution fills with comma decimal separator, optional dot thousands grouping, and DD.MM.YYYY HH:MM:SS timestamps.",
      rowMode: "execution",
      csv: { ...DEFAULT_CSV_FORMAT, delimiter: ";" },
      numberFormat: {
        ...DEFAULT_NUMBER_FORMAT,
        decimalSeparator: ",",
        thousandsSeparator: ".",
        currencySymbols: ["€", "EUR"],
      },
      timestamp: {
        formats: [
          "%d.%m.%Y %H:%M:%S%.f",
          "%d.%m.%Y %H:%M:%S",
          "%d.%m.%Y %H:%M",
        ],
        timezone: { mode: "requireExplicit" },
      },
      defaults: { accountId: null, contract: null },
      sideValues: {
        buy: ["buy", "b", "long"],
        sell: ["sell", "s", "short"],
      },
      columns: {
        ...DEFAULT_EXECUTION_COLUMNS,
        fillId: { header: "execution_id" },
        accountId: { header: "account" },
        contract: { header: "instrument" },
      },
    };
  }
  if (mappingId === "generic-completed-trades") {
    return {
      schemaVersion: 1,
      mappingId: "generic-completed-trades",
      name: "Generic Completed Trades (Converted to Executions)",
      description:
        "Comma-delimited completed round-trip trade rows converted into deterministic opening and closing execution fills.",
      rowMode: "completedTrade",
      csv: { ...DEFAULT_CSV_FORMAT },
      numberFormat: { ...DEFAULT_NUMBER_FORMAT },
      timestamp: {
        formats: [...DEFAULT_TIMESTAMP_CONFIG.formats],
        timezone: { mode: "requireExplicit" },
      },
      defaults: { accountId: null, contract: null },
      directionValues: {
        long: [...DEFAULT_DIRECTION_VALUES.long],
        short: [...DEFAULT_DIRECTION_VALUES.short],
      },
      costAllocation: "splitEvenly",
      columns: { ...DEFAULT_COMPLETED_TRADE_COLUMNS },
    };
  }
  return {
    schemaVersion: 1,
    mappingId: "generic-executions-iso",
    name: "Generic Executions (ISO / Comma)",
    description:
      "Comma-delimited execution fills with dot decimal separator and ISO 8601 / RFC 3339 timestamps.",
    rowMode: "execution",
    csv: { ...DEFAULT_CSV_FORMAT },
    numberFormat: { ...DEFAULT_NUMBER_FORMAT },
    timestamp: {
      formats: [...DEFAULT_TIMESTAMP_CONFIG.formats],
      timezone: { mode: "requireExplicit" },
    },
    defaults: { accountId: null, contract: null },
    sideValues: {
      buy: [...DEFAULT_SIDE_VALUES.buy],
      sell: [...DEFAULT_SIDE_VALUES.sell],
    },
    columns: { ...DEFAULT_EXECUTION_COLUMNS },
  };
}

export function isBuiltinMappingId(mappingId: string): boolean {
  return (BUILTIN_MAPPING_IDS as readonly string[]).includes(mappingId.trim());
}

export function suggestCustomMappingId(
  baseId: string,
  existingIds: ReadonlySet<string>,
): string {
  const cleaned = baseId
    .trim()
    .replace(/^generic-/, "")
    .replace(/[^A-Za-z0-9._-]+/g, "-")
    .replace(/^-+|-+$/g, "");
  const root = cleaned ? `custom-${cleaned}` : "custom-csv-mapping";
  if (!isBuiltinMappingId(root) && !existingIds.has(root)) {
    return root;
  }
  for (let suffix = 2; suffix < 1000; suffix += 1) {
    const candidate = `${root}-${suffix}`;
    if (!isBuiltinMappingId(candidate) && !existingIds.has(candidate)) {
      return candidate;
    }
  }
  return `${root}-new`;
}

function isObject(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function parseColumnRef(value: unknown): ColumnRef | null {
  if (!isObject(value)) {
    return null;
  }
  if (typeof value.header === "string") {
    return { header: value.header };
  }
  if (
    typeof value.index === "number" &&
    Number.isInteger(value.index) &&
    value.index >= 0
  ) {
    return { index: value.index };
  }
  return null;
}

function parseStringArray(value: unknown, fallback: string[]): string[] {
  if (!Array.isArray(value)) {
    return [...fallback];
  }
  return value.filter((item): item is string => typeof item === "string");
}

function parseCsvFormat(raw: unknown): CsvFormatConfig {
  if (!isObject(raw)) {
    return { ...DEFAULT_CSV_FORMAT };
  }
  return {
    delimiter:
      typeof raw.delimiter === "string"
        ? raw.delimiter
        : DEFAULT_CSV_FORMAT.delimiter,
    quoteChar:
      typeof raw.quoteChar === "string"
        ? raw.quoteChar
        : DEFAULT_CSV_FORMAT.quoteChar,
    hasHeader:
      typeof raw.hasHeader === "boolean"
        ? raw.hasHeader
        : DEFAULT_CSV_FORMAT.hasHeader,
    skipRows:
      typeof raw.skipRows === "number" &&
      Number.isInteger(raw.skipRows) &&
      raw.skipRows >= 0
        ? raw.skipRows
        : DEFAULT_CSV_FORMAT.skipRows,
    trimFields:
      typeof raw.trimFields === "boolean"
        ? raw.trimFields
        : DEFAULT_CSV_FORMAT.trimFields,
    ignoreEmptyRows:
      typeof raw.ignoreEmptyRows === "boolean"
        ? raw.ignoreEmptyRows
        : DEFAULT_CSV_FORMAT.ignoreEmptyRows,
    commentPrefix:
      typeof raw.commentPrefix === "string" ? raw.commentPrefix : null,
  };
}

function parseNumberFormat(raw: unknown): NumberFormatConfig {
  if (!isObject(raw)) {
    return { ...DEFAULT_NUMBER_FORMAT };
  }
  const decimalSeparator: DecimalSeparator =
    raw.decimalSeparator === "," ? "," : ".";
  const validThousands = new Set<ThousandsSeparator>([
    ",",
    ".",
    " ",
    "\u00a0",
    "\u202f",
    "'",
    "_",
  ]);
  const thousandsSeparator: ThousandsSeparator | null =
    typeof raw.thousandsSeparator === "string" &&
    validThousands.has(raw.thousandsSeparator as ThousandsSeparator)
      ? (raw.thousandsSeparator as ThousandsSeparator)
      : null;
  const costSignConvention: CostSignConvention =
    raw.costSignConvention === "negativeAsCost" ||
    raw.costSignConvention === "absolute"
      ? raw.costSignConvention
      : "nonNegative";
  return {
    decimalSeparator,
    thousandsSeparator,
    currencySymbols: parseStringArray(raw.currencySymbols, []),
    allowParenthesesNegative: Boolean(raw.allowParenthesesNegative),
    costSignConvention,
  };
}

function parseTimezoneConfig(raw: unknown): TimezoneConfig {
  if (!isObject(raw)) {
    return { mode: "requireExplicit" };
  }
  if (raw.mode === "iana") {
    return {
      mode: "iana",
      timezone: typeof raw.timezone === "string" ? raw.timezone : "UTC",
    };
  }
  if (raw.mode === "fixedOffset") {
    return {
      mode: "fixedOffset",
      offset: typeof raw.offset === "string" ? raw.offset : "+00:00",
    };
  }
  return { mode: "requireExplicit" };
}

function parseTimestampConfig(raw: unknown): TimestampConfig {
  if (!isObject(raw)) {
    return {
      formats: [...DEFAULT_TIMESTAMP_CONFIG.formats],
      timezone: { mode: "requireExplicit" },
    };
  }
  const formats = parseStringArray(
    raw.formats,
    DEFAULT_TIMESTAMP_CONFIG.formats,
  );
  return {
    formats,
    timezone: parseTimezoneConfig(raw.timezone),
  };
}

function parseDefaults(raw: unknown): MappingDefaults {
  if (!isObject(raw)) {
    return { accountId: null, contract: null };
  }
  return {
    accountId: typeof raw.accountId === "string" ? raw.accountId : null,
    contract: typeof raw.contract === "string" ? raw.contract : null,
  };
}

export function parseMappingProfileJson(json: string): {
  profile: CsvMappingProfile | null;
  error: string | null;
} {
  if (!json.trim()) {
    return { profile: null, error: "Mapping JSON is empty." };
  }
  let parsed: unknown;
  try {
    parsed = JSON.parse(json);
  } catch (err) {
    return {
      profile: null,
      error: err instanceof Error ? err.message : "Invalid JSON syntax.",
    };
  }
  if (!isObject(parsed)) {
    return { profile: null, error: "Mapping JSON must be a JSON object." };
  }
  const rowMode: RowMode =
    parsed.rowMode === "completedTrade" ? "completedTrade" : "execution";
  const schemaVersion =
    typeof parsed.schemaVersion === "number" ? parsed.schemaVersion : 1;
  const mappingId =
    typeof parsed.mappingId === "string" ? parsed.mappingId : "";
  const name = typeof parsed.name === "string" ? parsed.name : "";
  const description =
    typeof parsed.description === "string" ? parsed.description : null;
  const csv = parseCsvFormat(parsed.csv);
  const numberFormat = parseNumberFormat(parsed.numberFormat);
  const timestamp = parseTimestampConfig(parsed.timestamp);
  const defaults = parseDefaults(parsed.defaults);
  const rawCols = isObject(parsed.columns) ? parsed.columns : {};

  if (rowMode === "completedTrade") {
    const rawDirs = isObject(parsed.directionValues)
      ? parsed.directionValues
      : {};
    const costAllocation: CompletedTradeCostAllocation =
      parsed.costAllocation === "entryOnly" ||
      parsed.costAllocation === "exitOnly"
        ? parsed.costAllocation
        : "splitEvenly";
    const columns: CompletedTradeColumns = {
      tradeId: parseColumnRef(rawCols.tradeId),
      entryFillId: parseColumnRef(rawCols.entryFillId),
      exitFillId: parseColumnRef(rawCols.exitFillId),
      entryOrderId: parseColumnRef(rawCols.entryOrderId),
      exitOrderId: parseColumnRef(rawCols.exitOrderId),
      accountId: parseColumnRef(rawCols.accountId),
      contract: parseColumnRef(rawCols.contract),
      direction:
        parseColumnRef(rawCols.direction) ??
        DEFAULT_COMPLETED_TRADE_COLUMNS.direction,
      quantity:
        parseColumnRef(rawCols.quantity) ??
        DEFAULT_COMPLETED_TRADE_COLUMNS.quantity,
      entryTimestamp: parseColumnRef(rawCols.entryTimestamp),
      entryDate: parseColumnRef(rawCols.entryDate),
      entryTime: parseColumnRef(rawCols.entryTime),
      exitTimestamp: parseColumnRef(rawCols.exitTimestamp),
      exitDate: parseColumnRef(rawCols.exitDate),
      exitTime: parseColumnRef(rawCols.exitTime),
      timezone: parseColumnRef(rawCols.timezone),
      entryPrice:
        parseColumnRef(rawCols.entryPrice) ??
        DEFAULT_COMPLETED_TRADE_COLUMNS.entryPrice,
      exitPrice:
        parseColumnRef(rawCols.exitPrice) ??
        DEFAULT_COMPLETED_TRADE_COLUMNS.exitPrice,
      commission: parseColumnRef(rawCols.commission),
      entryCommission: parseColumnRef(rawCols.entryCommission),
      exitCommission: parseColumnRef(rawCols.exitCommission),
      fee: parseColumnRef(rawCols.fee),
      entryFee: parseColumnRef(rawCols.entryFee),
      exitFee: parseColumnRef(rawCols.exitFee),
    };
    return {
      profile: {
        schemaVersion,
        mappingId,
        name,
        description,
        rowMode: "completedTrade",
        csv,
        numberFormat,
        timestamp,
        defaults,
        directionValues: {
          long: parseStringArray(rawDirs.long, DEFAULT_DIRECTION_VALUES.long),
          short: parseStringArray(
            rawDirs.short,
            DEFAULT_DIRECTION_VALUES.short,
          ),
        },
        costAllocation,
        columns,
      },
      error: null,
    };
  }

  const rawSide = isObject(parsed.sideValues) ? parsed.sideValues : {};
  const columns: ExecutionColumns = {
    fillId: parseColumnRef(rawCols.fillId),
    orderId: parseColumnRef(rawCols.orderId),
    sequence: parseColumnRef(rawCols.sequence),
    timestamp: parseColumnRef(rawCols.timestamp),
    date: parseColumnRef(rawCols.date),
    time: parseColumnRef(rawCols.time),
    timezone: parseColumnRef(rawCols.timezone),
    accountId: parseColumnRef(rawCols.accountId),
    contract: parseColumnRef(rawCols.contract),
    side: parseColumnRef(rawCols.side) ?? DEFAULT_EXECUTION_COLUMNS.side,
    quantity:
      parseColumnRef(rawCols.quantity) ?? DEFAULT_EXECUTION_COLUMNS.quantity,
    price: parseColumnRef(rawCols.price) ?? DEFAULT_EXECUTION_COLUMNS.price,
    commission: parseColumnRef(rawCols.commission),
    fee: parseColumnRef(rawCols.fee),
  };
  return {
    profile: {
      schemaVersion,
      mappingId,
      name,
      description,
      rowMode: "execution",
      csv,
      numberFormat,
      timestamp,
      defaults,
      sideValues: {
        buy: parseStringArray(rawSide.buy, DEFAULT_SIDE_VALUES.buy),
        sell: parseStringArray(rawSide.sell, DEFAULT_SIDE_VALUES.sell),
      },
      columns,
    },
    error: null,
  };
}

export function stringifyMappingProfile(profile: CsvMappingProfile): string {
  return JSON.stringify(profile, null, 2);
}

export function switchProfileRowMode(
  profile: CsvMappingProfile,
  nextMode: RowMode,
): CsvMappingProfile {
  if (profile.rowMode === nextMode) {
    return profile;
  }
  const base = {
    schemaVersion: profile.schemaVersion,
    mappingId: profile.mappingId,
    name: profile.name,
    description: profile.description,
    csv: { ...profile.csv },
    numberFormat: {
      ...profile.numberFormat,
      currencySymbols: [...profile.numberFormat.currencySymbols],
    },
    timestamp: {
      formats: [...profile.timestamp.formats],
      timezone: { ...profile.timestamp.timezone },
    },
    defaults: { ...profile.defaults },
  };
  if (nextMode === "completedTrade") {
    return {
      ...base,
      rowMode: "completedTrade",
      directionValues: {
        long: [...DEFAULT_DIRECTION_VALUES.long],
        short: [...DEFAULT_DIRECTION_VALUES.short],
      },
      costAllocation: "splitEvenly",
      columns: {
        ...DEFAULT_COMPLETED_TRADE_COLUMNS,
        accountId: profile.columns.accountId,
        contract: profile.columns.contract,
        quantity: profile.columns.quantity,
        timezone: profile.columns.timezone,
        commission: profile.columns.commission,
        fee: profile.columns.fee,
      },
    };
  }
  return {
    ...base,
    rowMode: "execution",
    sideValues: {
      buy: [...DEFAULT_SIDE_VALUES.buy],
      sell: [...DEFAULT_SIDE_VALUES.sell],
    },
    columns: {
      ...DEFAULT_EXECUTION_COLUMNS,
      accountId: profile.columns.accountId,
      contract: profile.columns.contract,
      quantity: profile.columns.quantity,
      timezone: profile.columns.timezone,
      commission: profile.columns.commission,
      fee: profile.columns.fee,
    },
  };
}

export function columnRefToOptionValue(ref: ColumnRef | null | undefined): string {
  if (!ref) {
    return "";
  }
  if ("header" in ref) {
    return `header:${ref.header}`;
  }
  return `index:${ref.index}`;
}

export function optionValueToColumnRef(value: string): ColumnRef | null {
  if (!value) {
    return null;
  }
  if (value.startsWith("header:")) {
    const header = value.slice("header:".length);
    return header.trim() ? { header } : null;
  }
  if (value.startsWith("index:")) {
    const parsed = Number.parseInt(value.slice("index:".length), 10);
    if (Number.isInteger(parsed) && parsed >= 0) {
      return { index: parsed };
    }
  }
  return null;
}

export function formatColumnRefLabel(ref: ColumnRef | null | undefined): string {
  if (!ref) {
    return "Not mapped";
  }
  if ("header" in ref) {
    return ref.header;
  }
  return `Column #${ref.index + 1} (index ${ref.index})`;
}

export function formatDelimiterDisplay(delimiter: string): string {
  if (delimiter === ",") {
    return "Comma (,)";
  }
  if (delimiter === ";") {
    return "Semicolon (;)";
  }
  if (delimiter === "\t") {
    return "Tab (\\t)";
  }
  if (delimiter === "|") {
    return "Pipe (|)";
  }
  return `Custom (${delimiter})`;
}

function normalizeHeaderToken(header: string): string {
  return header.trim().toLowerCase().replace(/[^a-z0-9]+/g, "");
}

function findHeaderBySynonyms(
  headers: string[],
  synonyms: readonly string[],
  duplicateSet: ReadonlySet<string>,
): ColumnRef | null {
  const normalizedSynonyms = new Set(synonyms.map(normalizeHeaderToken));
  for (let i = 0; i < headers.length; i += 1) {
    const raw = headers[i].trim();
    if (!raw) {
      continue;
    }
    const norm = normalizeHeaderToken(raw);
    if (normalizedSynonyms.has(norm)) {
      if (duplicateSet.has(raw.toLowerCase())) {
        return { index: i };
      }
      return { header: raw };
    }
  }
  return null;
}

/**
 * Matches CSV header names against common execution / completed-trade column
 * aliases so the user can review and adjust every dropdown before previewing.
 */
export function autoMatchColumnsFromHeaders(
  profile: CsvMappingProfile,
  headers: string[],
  duplicateHeaders: string[],
): CsvMappingProfile {
  if (!profile.csv.hasHeader || headers.length === 0) {
    return profile;
  }
  const dupSet = new Set(duplicateHeaders.map((h) => h.trim().toLowerCase()));
  const pick = (synonyms: readonly string[]) =>
    findHeaderBySynonyms(headers, synonyms, dupSet);

  if (profile.rowMode === "execution") {
    const strictCombinedTs = pick([
      "timestamp",
      "timestamp_utc",
      "datetime",
      "date_time",
      "execution_timestamp",
      "fill_timestamp",
      "time_utc",
    ]);
    const dateCol = pick(["date", "trade_date", "exec_date", "fill_date"]);
    const timeCol = pick(["time", "trade_time", "exec_time", "fill_time"]);
    const fallbackCombinedTs = pick([
      "exec_time",
      "execution_time",
      "fill_time",
      "trade_time",
    ]);
    const nextCols: ExecutionColumns = {
      ...profile.columns,
      fillId:
        pick(["fill_id", "execution_id", "exec_id", "exec_ref", "id"]) ??
        profile.columns.fillId,
      orderId:
        pick(["order_id", "order_ref", "order"]) ?? profile.columns.orderId,
      sequence:
        pick(["sequence", "seq", "fill_seq"]) ?? profile.columns.sequence,
      timezone:
        pick(["timezone", "tz", "time_zone"]) ?? profile.columns.timezone,
      accountId:
        pick(["account_id", "account", "acct", "acct_id"]) ??
        profile.columns.accountId,
      contract:
        pick(["contract", "instrument", "symbol", "ticker", "market"]) ??
        profile.columns.contract,
      side:
        pick(["side", "action", "buy_sell", "direction", "bs"]) ??
        profile.columns.side,
      quantity:
        pick(["quantity", "qty", "fill_quantity", "size", "volume", "contracts", "shares"]) ??
        profile.columns.quantity,
      price:
        pick(["price", "fill_price", "exec_price", "execution_price", "avg_price"]) ??
        profile.columns.price,
      commission:
        pick(["commission", "comm", "broker_commission"]) ??
        profile.columns.commission,
      fee:
        pick(["fee", "fees", "exchange_fee", "clearing_fee", "exch_fee"]) ??
        profile.columns.fee,
    };
    if (strictCombinedTs) {
      nextCols.timestamp = strictCombinedTs;
      nextCols.date = null;
      nextCols.time = null;
    } else if (dateCol && timeCol) {
      nextCols.timestamp = null;
      nextCols.date = dateCol;
      nextCols.time = timeCol;
    } else if (fallbackCombinedTs) {
      nextCols.timestamp = fallbackCombinedTs;
      nextCols.date = null;
      nextCols.time = null;
    }
    return {
      ...profile,
      columns: nextCols,
    };
  }

  const entryStrictTs = pick([
    "entry_timestamp",
    "opened_at",
    "entry_datetime",
    "open_datetime",
  ]);
  const entryDate = pick(["entry_date", "open_date"]);
  const entryTime = pick(["entry_time", "open_time", "entry_time_only", "open_time_only"]);
  const exitStrictTs = pick([
    "exit_timestamp",
    "closed_at",
    "exit_datetime",
    "close_datetime",
  ]);
  const exitDate = pick(["exit_date", "close_date"]);
  const exitTime = pick(["exit_time", "close_time", "exit_time_only", "close_time_only"]);
  const nextCols: CompletedTradeColumns = {
    ...profile.columns,
    tradeId: pick(["trade_id", "id", "trade_ref"]) ?? profile.columns.tradeId,
    accountId:
      pick(["account_id", "account", "acct", "acct_id"]) ??
      profile.columns.accountId,
    contract:
      pick(["contract", "instrument", "symbol", "ticker", "market"]) ??
      profile.columns.contract,
    direction:
      pick(["direction", "side", "market_pos", "position_side"]) ??
      profile.columns.direction,
    quantity:
      pick(["quantity", "qty", "size", "volume", "contracts"]) ??
      profile.columns.quantity,
    timezone: pick(["timezone", "tz", "time_zone"]) ?? profile.columns.timezone,
    entryPrice:
      pick(["entry_price", "open_price", "avg_entry_price"]) ??
      profile.columns.entryPrice,
    exitPrice:
      pick(["exit_price", "close_price", "avg_exit_price"]) ??
      profile.columns.exitPrice,
  };
  if (entryStrictTs) {
    nextCols.entryTimestamp = entryStrictTs;
    nextCols.entryDate = null;
    nextCols.entryTime = null;
  } else if (entryDate && entryTime) {
    nextCols.entryTimestamp = null;
    nextCols.entryDate = entryDate;
    nextCols.entryTime = entryTime;
  } else if (entryTime) {
    nextCols.entryTimestamp = entryTime;
    nextCols.entryDate = null;
    nextCols.entryTime = null;
  }
  if (exitStrictTs) {
    nextCols.exitTimestamp = exitStrictTs;
    nextCols.exitDate = null;
    nextCols.exitTime = null;
  } else if (exitDate && exitTime) {
    nextCols.exitTimestamp = null;
    nextCols.exitDate = exitDate;
    nextCols.exitTime = exitTime;
  } else if (exitTime) {
    nextCols.exitTimestamp = exitTime;
    nextCols.exitDate = null;
    nextCols.exitTime = null;
  }
  const roundTripComm = pick(["commission", "comm", "total_commission"]);
  const entryComm = pick(["entry_commission", "open_commission"]);
  const exitComm = pick(["exit_commission", "close_commission"]);
  if (entryComm || exitComm) {
    nextCols.commission = null;
    nextCols.entryCommission = entryComm ?? profile.columns.entryCommission;
    nextCols.exitCommission = exitComm ?? profile.columns.exitCommission;
  } else if (roundTripComm) {
    nextCols.commission = roundTripComm;
    nextCols.entryCommission = null;
    nextCols.exitCommission = null;
  }
  const roundTripFee = pick(["fee", "fees", "total_fee"]);
  const entryFee = pick(["entry_fee", "open_fee"]);
  const exitFee = pick(["exit_fee", "close_fee"]);
  if (entryFee || exitFee) {
    nextCols.fee = null;
    nextCols.entryFee = entryFee ?? profile.columns.entryFee;
    nextCols.exitFee = exitFee ?? profile.columns.exitFee;
  } else if (roundTripFee) {
    nextCols.fee = roundTripFee;
    nextCols.entryFee = null;
    nextCols.exitFee = null;
  }

  return {
    ...profile,
    columns: nextCols,
  };
}
