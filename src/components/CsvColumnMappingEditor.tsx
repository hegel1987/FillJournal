import { memo, useEffect, useMemo, useRef, useState } from "react";
import {
  COMMON_TIMESTAMP_FORMAT_PRESETS,
  autoMatchColumnsFromHeaders,
  columnRefToOptionValue,
  createBuiltinStarterProfile,
  formatColumnRefLabel,
  formatDelimiterDisplay,
  isBuiltinMappingId,
  optionValueToColumnRef,
  parseMappingProfileJson,
  stringifyMappingProfile,
  suggestCustomMappingId,
  switchProfileRowMode,
} from "../csvMapping";
import {
  ColumnRef,
  CompletedTradeColumns,
  CompletedTradeCostAllocation,
  CostSignConvention,
  CsvFormatConfig,
  CsvInspectResult,
  CsvMappingProfile,
  DecimalSeparator,
  ExecutionColumns,
  RowMode,
  ThousandsSeparator,
  TimezoneConfig,
  formatByteSize,
} from "../ipc";

export interface CsvColumnMappingEditorProps {
  mappingJsonDraft: string;
  selectedMappingId: string;
  savedMappingIds: string[];
  inspectResult: CsvInspectResult | null;
  inspectLoading: boolean;
  hasCsvSource: boolean;
  disabled: boolean;
  defaultAccountId: string;
  onMappingJsonChange: (nextJson: string) => void;
  onSaveMapping: () => void;
  onInspectWithFormat: (csvFormat: CsvFormatConfig) => void;
}

interface ColumnOption {
  value: string;
  label: string;
}

interface ColumnSelectProps {
  label: string;
  ariaLabel: string;
  value: ColumnRef | null;
  required?: boolean;
  hint?: string;
  hasHeader: boolean;
  inspectedHasColumns: boolean;
  columnOptions: ColumnOption[];
  disabled: boolean;
  onChange: (next: ColumnRef | null) => void;
}

function truncateSample(raw: string | undefined): string {
  if (!raw) {
    return "";
  }
  const trimmed = raw.trim();
  if (!trimmed) {
    return "";
  }
  return trimmed.length > 26 ? `${trimmed.slice(0, 23)}...` : trimmed;
}

const ColumnRefField = memo(function ColumnRefField({
  label,
  ariaLabel,
  value,
  required = false,
  hint,
  hasHeader,
  inspectedHasColumns,
  columnOptions,
  disabled,
  onChange,
}: ColumnSelectProps) {
  const optionValue = columnRefToOptionValue(value);
  const currentMissingFromInspected =
    Boolean(optionValue) &&
    inspectedHasColumns &&
    !columnOptions.some((opt) => opt.value === optionValue);

  const valueText =
    value === null
      ? ""
      : "header" in value
        ? value.header
        : String(value.index);
  const valueKey = `${hasHeader ? "h" : "i"}:${valueText}`;
  const [rawInputText, setRawInputText] = useState(valueText);
  const lastInputSyncedRef = useRef<string>(valueKey);

  useEffect(() => {
    if (valueKey !== lastInputSyncedRef.current) {
      lastInputSyncedRef.current = valueKey;
      setRawInputText(valueText);
    }
  }, [valueKey, valueText]);

  if (inspectedHasColumns) {
    return (
      <label className="field-group mapping-field-group">
        <span>
          {label}
          {required ? " *" : ""}
        </span>
        <select
          aria-label={ariaLabel}
          value={optionValue}
          onChange={(event) =>
            onChange(optionValueToColumnRef(event.target.value))
          }
          disabled={disabled}
        >
          <option value="">
            {required ? "Select CSV column..." : "(Not mapped)"}
          </option>
          {currentMissingFromInspected && (
            <option value={optionValue}>
              {formatColumnRefLabel(value)} (not in inspected CSV)
            </option>
          )}
          {columnOptions.map((opt) => (
            <option key={opt.value} value={opt.value}>
              {opt.label}
            </option>
          ))}
        </select>
        {hint && <span className="field-hint">{hint}</span>}
      </label>
    );
  }

  return (
    <label className="field-group mapping-field-group">
      <span>
        {label}
        {required ? " *" : ""}
      </span>
      <input
        aria-label={ariaLabel}
        type={hasHeader ? "text" : "number"}
        min={hasHeader ? undefined : 0}
        placeholder={
          hasHeader
            ? required
              ? "CSV header name"
              : "Optional header name"
            : "0-based column index"
        }
        value={rawInputText}
        onChange={(event) => {
          const raw = event.target.value;
          setRawInputText(raw);
          const trimmed = raw.trim();
          if (!trimmed) {
            if (!required) {
              lastInputSyncedRef.current = `${hasHeader ? "h" : "i"}:`;
              onChange(null);
            }
            return;
          }
          if (hasHeader) {
            const nextKey = `h:${trimmed}`;
            if (nextKey !== lastInputSyncedRef.current) {
              lastInputSyncedRef.current = nextKey;
              onChange({ header: trimmed });
            }
          } else {
            const parsed = Number.parseInt(trimmed, 10);
            if (Number.isInteger(parsed) && parsed >= 0) {
              const nextKey = `i:${parsed}`;
              if (nextKey !== lastInputSyncedRef.current) {
                lastInputSyncedRef.current = nextKey;
                onChange({ index: parsed });
              }
            }
          }
        }}
        onBlur={() => {
          const trimmed = rawInputText.trim();
          if (!trimmed && required) {
            setRawInputText(valueText);
            return;
          }
          setRawInputText(trimmed);
        }}
        disabled={disabled}
      />
      {hint && <span className="field-hint">{hint}</span>}
    </label>
  );
});

function parseBufferedList(raw: string, mode: "lines" | "comma"): string[] {
  const parts = mode === "lines" ? raw.split(/\r?\n/) : raw.split(",");
  return parts.map((item) => item.trim()).filter((item) => item.length > 0);
}

function formatBufferedList(
  values: string[],
  mode: "lines" | "comma",
): string {
  return values.join(mode === "lines" ? "\n" : ", ");
}

interface BufferedListFieldProps {
  ariaLabel: string;
  values: string[];
  mode: "lines" | "comma";
  placeholder?: string;
  rows?: number;
  disabled: boolean;
  onCommit: (nextValues: string[]) => void;
}

/**
 * Keeps the user's raw text (including trailing spaces, commas, empty lines,
 * or cleared text) intact while typing, syncing parsed values to the mapping
 * without rewriting the controlled value on every keystroke.
 */
function BufferedListField({
  ariaLabel,
  values,
  mode,
  placeholder,
  rows = 3,
  disabled,
  onCommit,
}: BufferedListFieldProps) {
  const serializedValues = JSON.stringify(values);
  const [rawText, setRawText] = useState(() =>
    formatBufferedList(values, mode),
  );
  const lastSyncedRef = useRef<string>(serializedValues);

  useEffect(() => {
    if (serializedValues !== lastSyncedRef.current) {
      lastSyncedRef.current = serializedValues;
      setRawText(formatBufferedList(values, mode));
    }
  }, [serializedValues, values, mode]);

  function handleChange(nextRaw: string) {
    setRawText(nextRaw);
    const parsed = parseBufferedList(nextRaw, mode);
    const nextSerialized = JSON.stringify(parsed);
    if (nextSerialized !== lastSyncedRef.current) {
      lastSyncedRef.current = nextSerialized;
      onCommit(parsed);
    }
  }

  function handleBlur() {
    const parsed = parseBufferedList(rawText, mode);
    const nextSerialized = JSON.stringify(parsed);
    setRawText(formatBufferedList(parsed, mode));
    if (nextSerialized !== lastSyncedRef.current) {
      lastSyncedRef.current = nextSerialized;
      onCommit(parsed);
    }
  }

  if (mode === "lines") {
    return (
      <textarea
        aria-label={ariaLabel}
        rows={rows}
        placeholder={placeholder}
        value={rawText}
        onChange={(event) => handleChange(event.target.value)}
        onBlur={handleBlur}
        disabled={disabled}
      />
    );
  }

  return (
    <input
      aria-label={ariaLabel}
      type="text"
      placeholder={placeholder}
      value={rawText}
      onChange={(event) => handleChange(event.target.value)}
      onBlur={handleBlur}
      disabled={disabled}
    />
  );
}

function convertColumnRefsForHeaderMode(
  profile: CsvMappingProfile,
  nextHasHeader: boolean,
  inspectResult: CsvInspectResult | null,
): CsvMappingProfile {
  const convertRef = (
    ref: ColumnRef | null,
    fallbackIndex: number,
    fallbackHeader: string,
    required: boolean,
  ): ColumnRef | null => {
    if (!ref) {
      return required
        ? nextHasHeader
          ? { header: fallbackHeader }
          : { index: fallbackIndex }
        : null;
    }
    if (nextHasHeader) {
      if ("header" in ref) {
        return ref;
      }
      const headerName = inspectResult?.headers[ref.index]?.trim();
      if (headerName) {
        return { header: headerName };
      }
      return required ? { header: fallbackHeader } : null;
    }
    if ("index" in ref) {
      return ref;
    }
    const foundIdx = inspectResult?.headers.findIndex(
      (h) => h.trim().toLowerCase() === ref.header.trim().toLowerCase(),
    );
    if (foundIdx !== undefined && foundIdx >= 0) {
      return { index: foundIdx };
    }
    return required ? { index: fallbackIndex } : null;
  };

  if (profile.rowMode === "execution") {
    const c = profile.columns;
    return {
      ...profile,
      csv: { ...profile.csv, hasHeader: nextHasHeader },
      columns: {
        fillId: convertRef(c.fillId, 0, "fill_id", false),
        orderId: convertRef(c.orderId, 1, "order_id", false),
        sequence: convertRef(c.sequence, 2, "sequence", false),
        timestamp: convertRef(
          c.timestamp,
          0,
          "timestamp",
          c.date === null && c.time === null,
        ),
        date: convertRef(c.date, 0, "date", c.timestamp === null),
        time: convertRef(c.time, 1, "time", c.timestamp === null),
        timezone: convertRef(c.timezone, 3, "timezone", false),
        accountId: convertRef(c.accountId, 1, "account_id", false),
        contract: convertRef(c.contract, 2, "contract", false),
        side: convertRef(c.side, 3, "side", true) ?? { index: 3 },
        quantity: convertRef(c.quantity, 4, "quantity", true) ?? { index: 4 },
        price: convertRef(c.price, 5, "price", true) ?? { index: 5 },
        commission: convertRef(c.commission, 6, "commission", false),
        fee: convertRef(c.fee, 7, "fee", false),
      },
    };
  }

  const c = profile.columns;
  return {
    ...profile,
    csv: { ...profile.csv, hasHeader: nextHasHeader },
    columns: {
      tradeId: convertRef(c.tradeId, 0, "trade_id", false),
      entryFillId: convertRef(c.entryFillId, 0, "entry_fill_id", false),
      exitFillId: convertRef(c.exitFillId, 1, "exit_fill_id", false),
      entryOrderId: convertRef(c.entryOrderId, 0, "entry_order_id", false),
      exitOrderId: convertRef(c.exitOrderId, 1, "exit_order_id", false),
      accountId: convertRef(c.accountId, 1, "account_id", false),
      contract: convertRef(c.contract, 2, "contract", false),
      direction: convertRef(c.direction, 3, "direction", true) ?? { index: 3 },
      quantity: convertRef(c.quantity, 4, "quantity", true) ?? { index: 4 },
      entryTimestamp: convertRef(
        c.entryTimestamp,
        5,
        "entry_time",
        c.entryDate === null && c.entryTime === null,
      ),
      entryDate: convertRef(
        c.entryDate,
        5,
        "entry_date",
        c.entryTimestamp === null,
      ),
      entryTime: convertRef(
        c.entryTime,
        6,
        "entry_time",
        c.entryTimestamp === null,
      ),
      exitTimestamp: convertRef(
        c.exitTimestamp,
        6,
        "exit_time",
        c.exitDate === null && c.exitTime === null,
      ),
      exitDate: convertRef(c.exitDate, 7, "exit_date", c.exitTimestamp === null),
      exitTime: convertRef(c.exitTime, 8, "exit_time", c.exitTimestamp === null),
      timezone: convertRef(c.timezone, 9, "timezone", false),
      entryPrice: convertRef(c.entryPrice, 7, "entry_price", true) ?? {
        index: 7,
      },
      exitPrice: convertRef(c.exitPrice, 8, "exit_price", true) ?? { index: 8 },
      commission: convertRef(c.commission, 9, "commission", false),
      entryCommission: convertRef(
        c.entryCommission,
        9,
        "entry_commission",
        false,
      ),
      exitCommission: convertRef(
        c.exitCommission,
        10,
        "exit_commission",
        false,
      ),
      fee: convertRef(c.fee, 10, "fee", false),
      entryFee: convertRef(c.entryFee, 11, "entry_fee", false),
      exitFee: convertRef(c.exitFee, 12, "exit_fee", false),
    },
  };
}

export function CsvColumnMappingEditor({
  mappingJsonDraft,
  selectedMappingId,
  savedMappingIds,
  inspectResult,
  inspectLoading,
  hasCsvSource,
  disabled,
  defaultAccountId,
  onMappingJsonChange,
  onSaveMapping,
  onInspectWithFormat,
}: CsvColumnMappingEditorProps) {
  const { profile, error: jsonError } = useMemo(
    () => parseMappingProfileJson(mappingJsonDraft),
    [mappingJsonDraft],
  );
  const hasHeader = profile?.csv.hasHeader ?? true;

  const { inspectedHasColumns, columnOptions } = useMemo(() => {
    const hasCols = Boolean(
      inspectResult &&
        ((hasHeader && inspectResult.headers.length > 0) ||
          (!hasHeader && inspectResult.columnCount > 0)),
    );
    const options: ColumnOption[] = [];
    if (!inspectResult || !hasCols) {
      return { inspectedHasColumns: false, columnOptions: options };
    }
    const firstSampleValues = inspectResult.sampleRows[0]?.values ?? [];
    if (hasHeader && inspectResult.headers.length > 0) {
      const duplicateSet = new Set(
        inspectResult.duplicateHeaders.map((h) => h.trim().toLowerCase()),
      );
      inspectResult.headers.forEach((header, idx) => {
        const trimmed = header.trim();
        const sample = truncateSample(firstSampleValues[idx]);
        const sampleSuffix = sample ? ` — "${sample}"` : "";
        if (!trimmed || duplicateSet.has(trimmed.toLowerCase())) {
          options.push({
            value: `index:${idx}`,
            label: `Col #${idx + 1} (${trimmed || "unnamed"})${sampleSuffix}`,
          });
        } else {
          options.push({
            value: `header:${trimmed}`,
            label: `${trimmed}${sampleSuffix}`,
          });
        }
      });
    } else if (!hasHeader && inspectResult.columnCount > 0) {
      for (let idx = 0; idx < inspectResult.columnCount; idx += 1) {
        const sample = truncateSample(firstSampleValues[idx]);
        const sampleSuffix = sample ? ` — "${sample}"` : "";
        options.push({
          value: `index:${idx}`,
          label: `Col #${idx + 1} (index ${idx})${sampleSuffix}`,
        });
      }
    }
    return { inspectedHasColumns: true, columnOptions: options };
  }, [inspectResult, hasHeader]);

  const existingIds = useMemo(
    () => new Set(savedMappingIds),
    [savedMappingIds],
  );

  function commitProfile(next: CsvMappingProfile) {
    onMappingJsonChange(stringifyMappingProfile(next));
  }

  function handleResetToStarter() {
    commitProfile(createBuiltinStarterProfile(selectedMappingId));
  }

  const builtinCollision =
    profile !== null && isBuiltinMappingId(profile.mappingId);

  const execUsesSeparateDateTime =
    profile?.rowMode === "execution" && profile.columns.timestamp === null;
  const completedEntrySeparate =
    profile?.rowMode === "completedTrade" &&
    profile.columns.entryTimestamp === null;
  const completedExitSeparate =
    profile?.rowMode === "completedTrade" &&
    profile.columns.exitTimestamp === null;
  const completedSeparateCommission =
    profile?.rowMode === "completedTrade" &&
    profile.columns.commission === null &&
    (profile.columns.entryCommission !== null ||
      profile.columns.exitCommission !== null);
  const completedSeparateFee =
    profile?.rowMode === "completedTrade" &&
    profile.columns.fee === null &&
    (profile.columns.entryFee !== null || profile.columns.exitFee !== null);

  function updateExecCols(patch: Partial<ExecutionColumns>) {
    if (!profile || profile.rowMode !== "execution") {
      return;
    }
    commitProfile({
      ...profile,
      columns: { ...profile.columns, ...patch },
    });
  }

  function updateCompletedCols(patch: Partial<CompletedTradeColumns>) {
    if (!profile || profile.rowMode !== "completedTrade") {
      return;
    }
    commitProfile({
      ...profile,
      columns: { ...profile.columns, ...patch },
    });
  }

  function handleDelimiterChange(nextDelimiter: string, reinspect = false) {
    if (!profile) {
      return;
    }
    const nextCsv: CsvFormatConfig = {
      ...profile.csv,
      delimiter: nextDelimiter,
    };
    commitProfile({ ...profile, csv: nextCsv });
    if (reinspect && hasCsvSource) {
      onInspectWithFormat(nextCsv);
    }
  }

  const delimiterPresetValue =
    profile &&
    (profile.csv.delimiter === "," ||
      profile.csv.delimiter === ";" ||
      profile.csv.delimiter === "\t" ||
      profile.csv.delimiter === "|")
      ? profile.csv.delimiter
      : "custom";

  return (
    <div
      className="mapping-builder"
      role="region"
      aria-label="Column mapping builder"
    >
      <div className="mapping-builder-header">
        <div>
          <h3>Column Mapping Builder</h3>
          <p className="muted-line">
            Map CSV columns visually or edit the declarative JSON profile below.
            Custom mappings can be previewed unsaved or saved to SQLite for reuse.
          </p>
        </div>
        <div className="item-actions">
          {profile && hasCsvSource && (
            <button
              type="button"
              className="small-button"
              onClick={() => onInspectWithFormat(profile.csv)}
              disabled={disabled || inspectLoading}
            >
              {inspectLoading ? "Inspecting..." : "Re-Inspect Columns"}
            </button>
          )}
          {profile &&
            inspectResult &&
            profile.csv.hasHeader &&
            inspectResult.headers.length > 0 && (
              <button
                type="button"
                className="small-button"
                onClick={() =>
                  commitProfile(
                    autoMatchColumnsFromHeaders(
                      profile,
                      inspectResult.headers,
                      inspectResult.duplicateHeaders,
                    ),
                  )
                }
                disabled={disabled}
              >
                Auto-Match Columns
              </button>
            )}
        </div>
      </div>

      {inspectResult && (
        <div className="inspect-card" aria-label="Detected CSV columns">
          <div className="inspect-card-header">
            <strong>
              Inspected CSV: {inspectResult.sourceLabel} (
              {inspectResult.columnCount} column
              {inspectResult.columnCount === 1 ? "" : "s"},{" "}
              {formatByteSize(inspectResult.fileSizeBytes)})
            </strong>
            <span className="pill pill-muted">
              {formatDelimiterDisplay(inspectResult.delimiter)}
            </span>
          </div>

          {inspectResult.detectedDelimiterHint && (
            <div className="warning-banner" role="status">
              Only 1 column was detected with{" "}
              {formatDelimiterDisplay(inspectResult.delimiter)}. This CSV appears
              to use{" "}
              <strong>
                {formatDelimiterDisplay(inspectResult.detectedDelimiterHint)}
              </strong>
              .{" "}
              {profile && (
                <button
                  type="button"
                  className="small-button"
                  onClick={() =>
                    handleDelimiterChange(
                      inspectResult.detectedDelimiterHint!,
                      true,
                    )
                  }
                  disabled={disabled || inspectLoading}
                >
                  Switch Delimiter &amp; Re-Inspect
                </button>
              )}
            </div>
          )}

          {inspectResult.duplicateHeaders.length > 0 && (
            <p className="warning-banner" role="status">
              Duplicate CSV header(s) detected:{" "}
              {inspectResult.duplicateHeaders.join(", ")}. Those columns use
              0-based column indices automatically to stay unambiguous.
            </p>
          )}

          {inspectResult.sampleIssues.length > 0 && (
            <p className="warning-banner" role="status">
              Sample row issue(s):{" "}
              {inspectResult.sampleIssues
                .map((issue) => `Line ${issue.lineNumber}: ${issue.message}`)
                .join(" | ")}
            </p>
          )}

          {inspectResult.sampleRows.length > 0 && (
            <div className="table-scroll">
              <table
                className="trades-table sample-csv-table"
                aria-label="CSV sample rows"
              >
                <thead>
                  <tr>
                    <th>Line</th>
                    {Array.from(
                      { length: inspectResult.columnCount },
                      (_, colIdx) => (
                        <th key={colIdx}>
                          <div className="mono-cell">
                            {inspectResult.hasHeader
                              ? (inspectResult.headers[colIdx] || "(empty)")
                              : `Col #${colIdx + 1}`}
                          </div>
                          <div className="cell-subline">idx {colIdx}</div>
                        </th>
                      ),
                    )}
                  </tr>
                </thead>
                <tbody>
                  {inspectResult.sampleRows.map((row) => (
                    <tr key={row.lineNumber}>
                      <td className="mono-cell">Line {row.lineNumber}</td>
                      {Array.from(
                        { length: inspectResult.columnCount },
                        (_, colIdx) => (
                          <td
                            key={colIdx}
                            className="mono-cell decimal-wrap-cell"
                          >
                            {row.values[colIdx] ?? "—"}
                          </td>
                        ),
                      )}
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          )}
        </div>
      )}

      {jsonError || !profile ? (
        <div className="panel panel-warning detail-callout" role="status">
          <strong>Raw JSON needs attention:</strong>{" "}
          {jsonError ?? "Unable to parse mapping profile."} Edit the raw JSON
          below or reset to a valid template.{" "}
          <button
            type="button"
            className="small-button"
            onClick={handleResetToStarter}
            disabled={disabled}
          >
            Reset Mapping Template
          </button>
        </div>
      ) : (
        <>
          <div className="mapping-section-block">
            <h4>Profile Identity &amp; Row Mode</h4>
            <div className="mapping-grid">
              <label className="field-group">
                <span>Mapping ID *</span>
                <input
                  aria-label="Mapping ID"
                  type="text"
                  placeholder="e.g. custom-synthetic-broker"
                  value={profile.mappingId}
                  onChange={(event) =>
                    commitProfile({
                      ...profile,
                      mappingId: event.target.value,
                    })
                  }
                  disabled={disabled}
                />
              </label>

              <label className="field-group">
                <span>Mapping Name *</span>
                <input
                  aria-label="Mapping Name"
                  type="text"
                  placeholder="e.g. Synthetic Broker Executions"
                  value={profile.name}
                  onChange={(event) =>
                    commitProfile({ ...profile, name: event.target.value })
                  }
                  disabled={disabled}
                />
              </label>

              <label className="field-group">
                <span>Row Mode</span>
                <select
                  aria-label="Mapping Row Mode"
                  value={profile.rowMode}
                  onChange={(event) =>
                    commitProfile(
                      switchProfileRowMode(
                        profile,
                        event.target.value as RowMode,
                      ),
                    )
                  }
                  disabled={disabled}
                >
                  <option value="execution">Execution Fills</option>
                  <option value="completedTrade">
                    Completed Round-Trip Trades
                  </option>
                </select>
              </label>

              <label className="field-group">
                <span>Description (Optional)</span>
                <input
                  aria-label="Mapping Description"
                  type="text"
                  placeholder="Notes about this CSV layout"
                  value={profile.description ?? ""}
                  onChange={(event) =>
                    commitProfile({
                      ...profile,
                      description: event.target.value.trim()
                        ? event.target.value
                        : null,
                    })
                  }
                  disabled={disabled}
                />
              </label>
            </div>

            {builtinCollision && (
              <div className="warning-banner" role="status">
                Built-in preset <code>{profile.mappingId}</code> is read-only.
                Choose a new Mapping ID to save a custom copy.{" "}
                <button
                  type="button"
                  className="small-button"
                  onClick={() => {
                    const nextId = suggestCustomMappingId(
                      profile.mappingId,
                      existingIds,
                    );
                    commitProfile({
                      ...profile,
                      mappingId: nextId,
                      name: profile.name.startsWith("Custom ")
                        ? profile.name
                        : `Custom ${profile.name}`,
                    });
                  }}
                  disabled={disabled}
                >
                  Use Custom ID
                </button>
              </div>
            )}
          </div>

          <div className="mapping-section-block">
            <div className="mapping-section-heading">
              <h4>Column Assignments</h4>
              {profile.rowMode === "execution" && (
                <label className="checkbox-label">
                  <input
                    aria-label="Use separate date and time columns"
                    type="checkbox"
                    checked={execUsesSeparateDateTime}
                    onChange={(event) => {
                      const useSeparate = event.target.checked;
                      if (useSeparate) {
                        updateExecCols({
                          timestamp: null,
                          date:
                            profile.columns.date ??
                            (profile.csv.hasHeader
                              ? { header: "date" }
                              : { index: 0 }),
                          time:
                            profile.columns.time ??
                            (profile.csv.hasHeader
                              ? { header: "time" }
                              : { index: 1 }),
                        });
                      } else {
                        updateExecCols({
                          timestamp:
                            profile.columns.timestamp ??
                            (profile.csv.hasHeader
                              ? { header: "timestamp" }
                              : { index: 0 }),
                          date: null,
                          time: null,
                        });
                      }
                    }}
                    disabled={disabled}
                  />
                  Separate Date &amp; Time columns
                </label>
              )}
            </div>

            {profile.rowMode === "execution" ? (
              <div className="mapping-grid">
                {!execUsesSeparateDateTime ? (
                  <ColumnRefField
                    label="Timestamp"
                    ariaLabel="Column: Timestamp"
                    value={profile.columns.timestamp}
                    required
                    hasHeader={profile.csv.hasHeader}
                    inspectedHasColumns={inspectedHasColumns}
                    columnOptions={columnOptions}
                    disabled={disabled}
                    onChange={(ref) =>
                      updateExecCols({
                        timestamp: ref,
                        date: null,
                        time: null,
                      })
                    }
                  />
                ) : (
                  <>
                    <ColumnRefField
                      label="Date"
                      ariaLabel="Column: Date"
                      value={profile.columns.date}
                      required
                      hasHeader={profile.csv.hasHeader}
                      inspectedHasColumns={inspectedHasColumns}
                    columnOptions={columnOptions}
                      disabled={disabled}
                      onChange={(ref) =>
                        updateExecCols({ timestamp: null, date: ref })
                      }
                    />
                    <ColumnRefField
                      label="Time"
                      ariaLabel="Column: Time"
                      value={profile.columns.time}
                      required
                      hasHeader={profile.csv.hasHeader}
                      inspectedHasColumns={inspectedHasColumns}
                    columnOptions={columnOptions}
                      disabled={disabled}
                      onChange={(ref) =>
                        updateExecCols({ timestamp: null, time: ref })
                      }
                    />
                  </>
                )}

                <ColumnRefField
                  label="Side"
                  ariaLabel="Column: Side"
                  value={profile.columns.side}
                  required
                  hasHeader={profile.csv.hasHeader}
                  inspectedHasColumns={inspectedHasColumns}
                  columnOptions={columnOptions}
                  disabled={disabled}
                  onChange={(ref) => {
                    if (ref) {
                      updateExecCols({ side: ref });
                    }
                  }}
                />
                <ColumnRefField
                  label="Quantity"
                  ariaLabel="Column: Quantity"
                  value={profile.columns.quantity}
                  required
                  hasHeader={profile.csv.hasHeader}
                  inspectedHasColumns={inspectedHasColumns}
                  columnOptions={columnOptions}
                  disabled={disabled}
                  onChange={(ref) => {
                    if (ref) {
                      updateExecCols({ quantity: ref });
                    }
                  }}
                />
                <ColumnRefField
                  label="Price"
                  ariaLabel="Column: Price"
                  value={profile.columns.price}
                  required
                  hasHeader={profile.csv.hasHeader}
                  inspectedHasColumns={inspectedHasColumns}
                  columnOptions={columnOptions}
                  disabled={disabled}
                  onChange={(ref) => {
                    if (ref) {
                      updateExecCols({ price: ref });
                    }
                  }}
                />
                <ColumnRefField
                  label="Account ID"
                  ariaLabel="Column: Account ID"
                  value={profile.columns.accountId}
                  hint={
                    defaultAccountId
                      ? `Unmapped/blank rows use target account ${defaultAccountId}.`
                      : "Optional if a Target Account is selected above."
                  }
                  hasHeader={profile.csv.hasHeader}
                  inspectedHasColumns={inspectedHasColumns}
                  columnOptions={columnOptions}
                  disabled={disabled}
                  onChange={(ref) => updateExecCols({ accountId: ref })}
                />
                <ColumnRefField
                  label="Contract / Symbol"
                  ariaLabel="Column: Contract"
                  value={profile.columns.contract}
                  hasHeader={profile.csv.hasHeader}
                  inspectedHasColumns={inspectedHasColumns}
                  columnOptions={columnOptions}
                  disabled={disabled}
                  onChange={(ref) => updateExecCols({ contract: ref })}
                />
                <ColumnRefField
                  label="Fill ID"
                  ariaLabel="Column: Fill ID"
                  value={profile.columns.fillId}
                  hint="Optional; deterministic hash generated if omitted."
                  hasHeader={profile.csv.hasHeader}
                  inspectedHasColumns={inspectedHasColumns}
                  columnOptions={columnOptions}
                  disabled={disabled}
                  onChange={(ref) => updateExecCols({ fillId: ref })}
                />
                <ColumnRefField
                  label="Order ID"
                  ariaLabel="Column: Order ID"
                  value={profile.columns.orderId}
                  hasHeader={profile.csv.hasHeader}
                  inspectedHasColumns={inspectedHasColumns}
                  columnOptions={columnOptions}
                  disabled={disabled}
                  onChange={(ref) => updateExecCols({ orderId: ref })}
                />
                <ColumnRefField
                  label="Sequence"
                  ariaLabel="Column: Sequence"
                  value={profile.columns.sequence}
                  hasHeader={profile.csv.hasHeader}
                  inspectedHasColumns={inspectedHasColumns}
                  columnOptions={columnOptions}
                  disabled={disabled}
                  onChange={(ref) => updateExecCols({ sequence: ref })}
                />
                <ColumnRefField
                  label="Timezone"
                  ariaLabel="Column: Timezone"
                  value={profile.columns.timezone}
                  hasHeader={profile.csv.hasHeader}
                  inspectedHasColumns={inspectedHasColumns}
                  columnOptions={columnOptions}
                  disabled={disabled}
                  onChange={(ref) => updateExecCols({ timezone: ref })}
                />
                <ColumnRefField
                  label="Commission"
                  ariaLabel="Column: Commission"
                  value={profile.columns.commission}
                  hint="Blank values remain Unknown, never zero."
                  hasHeader={profile.csv.hasHeader}
                  inspectedHasColumns={inspectedHasColumns}
                  columnOptions={columnOptions}
                  disabled={disabled}
                  onChange={(ref) => updateExecCols({ commission: ref })}
                />
                <ColumnRefField
                  label="Fee"
                  ariaLabel="Column: Fee"
                  value={profile.columns.fee}
                  hint="Blank values remain Unknown, never zero."
                  hasHeader={profile.csv.hasHeader}
                  inspectedHasColumns={inspectedHasColumns}
                  columnOptions={columnOptions}
                  disabled={disabled}
                  onChange={(ref) => updateExecCols({ fee: ref })}
                />
              </div>
            ) : (
              <>
                <div className="mapping-toggles-bar">
                  <label className="checkbox-label">
                    <input
                      type="checkbox"
                      checked={completedEntrySeparate}
                      onChange={(event) => {
                        if (event.target.checked) {
                          updateCompletedCols({
                            entryTimestamp: null,
                            entryDate:
                              profile.columns.entryDate ??
                              (profile.csv.hasHeader
                                ? { header: "entry_date" }
                                : { index: 0 }),
                            entryTime:
                              profile.columns.entryTime ??
                              (profile.csv.hasHeader
                                ? { header: "entry_time" }
                                : { index: 1 }),
                          });
                        } else {
                          updateCompletedCols({
                            entryTimestamp:
                              profile.columns.entryTimestamp ??
                              (profile.csv.hasHeader
                                ? { header: "entry_time" }
                                : { index: 0 }),
                            entryDate: null,
                            entryTime: null,
                          });
                        }
                      }}
                      disabled={disabled}
                    />
                    Separate Entry Date/Time
                  </label>
                  <label className="checkbox-label">
                    <input
                      type="checkbox"
                      checked={completedExitSeparate}
                      onChange={(event) => {
                        if (event.target.checked) {
                          updateCompletedCols({
                            exitTimestamp: null,
                            exitDate:
                              profile.columns.exitDate ??
                              (profile.csv.hasHeader
                                ? { header: "exit_date" }
                                : { index: 2 }),
                            exitTime:
                              profile.columns.exitTime ??
                              (profile.csv.hasHeader
                                ? { header: "exit_time" }
                                : { index: 3 }),
                          });
                        } else {
                          updateCompletedCols({
                            exitTimestamp:
                              profile.columns.exitTimestamp ??
                              (profile.csv.hasHeader
                                ? { header: "exit_time" }
                                : { index: 1 }),
                            exitDate: null,
                            exitTime: null,
                          });
                        }
                      }}
                      disabled={disabled}
                    />
                    Separate Exit Date/Time
                  </label>
                  <label className="checkbox-label">
                    <input
                      type="checkbox"
                      checked={completedSeparateCommission}
                      onChange={(event) => {
                        if (event.target.checked) {
                          updateCompletedCols({
                            commission: null,
                            entryCommission:
                              profile.columns.entryCommission ??
                              (profile.csv.hasHeader
                                ? { header: "entry_commission" }
                                : { index: 0 }),
                            exitCommission:
                              profile.columns.exitCommission ??
                              (profile.csv.hasHeader
                                ? { header: "exit_commission" }
                                : { index: 1 }),
                          });
                        } else {
                          updateCompletedCols({
                            commission:
                              profile.columns.commission ??
                              (profile.csv.hasHeader
                                ? { header: "commission" }
                                : null),
                            entryCommission: null,
                            exitCommission: null,
                          });
                        }
                      }}
                      disabled={disabled}
                    />
                    Separate Entry/Exit Commission
                  </label>
                  <label className="checkbox-label">
                    <input
                      type="checkbox"
                      checked={completedSeparateFee}
                      onChange={(event) => {
                        if (event.target.checked) {
                          updateCompletedCols({
                            fee: null,
                            entryFee:
                              profile.columns.entryFee ??
                              (profile.csv.hasHeader
                                ? { header: "entry_fee" }
                                : { index: 0 }),
                            exitFee:
                              profile.columns.exitFee ??
                              (profile.csv.hasHeader
                                ? { header: "exit_fee" }
                                : { index: 1 }),
                          });
                        } else {
                          updateCompletedCols({
                            fee:
                              profile.columns.fee ??
                              (profile.csv.hasHeader ? { header: "fee" } : null),
                            entryFee: null,
                            exitFee: null,
                          });
                        }
                      }}
                      disabled={disabled}
                    />
                    Separate Entry/Exit Fee
                  </label>
                </div>

                <div className="mapping-grid">
                  <ColumnRefField
                    label="Direction"
                    ariaLabel="Column: Direction"
                    value={profile.columns.direction}
                    required
                    hasHeader={profile.csv.hasHeader}
                    inspectedHasColumns={inspectedHasColumns}
                    columnOptions={columnOptions}
                    disabled={disabled}
                    onChange={(ref) => {
                      if (ref) {
                        updateCompletedCols({ direction: ref });
                      }
                    }}
                  />
                  <ColumnRefField
                    label="Quantity"
                    ariaLabel="Column: Quantity"
                    value={profile.columns.quantity}
                    required
                    hasHeader={profile.csv.hasHeader}
                    inspectedHasColumns={inspectedHasColumns}
                    columnOptions={columnOptions}
                    disabled={disabled}
                    onChange={(ref) => {
                      if (ref) {
                        updateCompletedCols({ quantity: ref });
                      }
                    }}
                  />
                  <ColumnRefField
                    label="Entry Price"
                    ariaLabel="Column: Entry Price"
                    value={profile.columns.entryPrice}
                    required
                    hasHeader={profile.csv.hasHeader}
                    inspectedHasColumns={inspectedHasColumns}
                    columnOptions={columnOptions}
                    disabled={disabled}
                    onChange={(ref) => {
                      if (ref) {
                        updateCompletedCols({ entryPrice: ref });
                      }
                    }}
                  />
                  <ColumnRefField
                    label="Exit Price"
                    ariaLabel="Column: Exit Price"
                    value={profile.columns.exitPrice}
                    required
                    hasHeader={profile.csv.hasHeader}
                    inspectedHasColumns={inspectedHasColumns}
                    columnOptions={columnOptions}
                    disabled={disabled}
                    onChange={(ref) => {
                      if (ref) {
                        updateCompletedCols({ exitPrice: ref });
                      }
                    }}
                  />

                  {!completedEntrySeparate ? (
                    <ColumnRefField
                      label="Entry Timestamp"
                      ariaLabel="Column: Entry Timestamp"
                      value={profile.columns.entryTimestamp}
                      required
                      hasHeader={profile.csv.hasHeader}
                      inspectedHasColumns={inspectedHasColumns}
                    columnOptions={columnOptions}
                      disabled={disabled}
                      onChange={(ref) =>
                        updateCompletedCols({
                          entryTimestamp: ref,
                          entryDate: null,
                          entryTime: null,
                        })
                      }
                    />
                  ) : (
                    <>
                      <ColumnRefField
                        label="Entry Date"
                        ariaLabel="Column: Entry Date"
                        value={profile.columns.entryDate}
                        required
                        hasHeader={profile.csv.hasHeader}
                        inspectedHasColumns={inspectedHasColumns}
                    columnOptions={columnOptions}
                        disabled={disabled}
                        onChange={(ref) =>
                          updateCompletedCols({
                            entryTimestamp: null,
                            entryDate: ref,
                          })
                        }
                      />
                      <ColumnRefField
                        label="Entry Time"
                        ariaLabel="Column: Entry Time"
                        value={profile.columns.entryTime}
                        required
                        hasHeader={profile.csv.hasHeader}
                        inspectedHasColumns={inspectedHasColumns}
                    columnOptions={columnOptions}
                        disabled={disabled}
                        onChange={(ref) =>
                          updateCompletedCols({
                            entryTimestamp: null,
                            entryTime: ref,
                          })
                        }
                      />
                    </>
                  )}

                  {!completedExitSeparate ? (
                    <ColumnRefField
                      label="Exit Timestamp"
                      ariaLabel="Column: Exit Timestamp"
                      value={profile.columns.exitTimestamp}
                      required
                      hasHeader={profile.csv.hasHeader}
                      inspectedHasColumns={inspectedHasColumns}
                    columnOptions={columnOptions}
                      disabled={disabled}
                      onChange={(ref) =>
                        updateCompletedCols({
                          exitTimestamp: ref,
                          exitDate: null,
                          exitTime: null,
                        })
                      }
                    />
                  ) : (
                    <>
                      <ColumnRefField
                        label="Exit Date"
                        ariaLabel="Column: Exit Date"
                        value={profile.columns.exitDate}
                        required
                        hasHeader={profile.csv.hasHeader}
                        inspectedHasColumns={inspectedHasColumns}
                    columnOptions={columnOptions}
                        disabled={disabled}
                        onChange={(ref) =>
                          updateCompletedCols({
                            exitTimestamp: null,
                            exitDate: ref,
                          })
                        }
                      />
                      <ColumnRefField
                        label="Exit Time"
                        ariaLabel="Column: Exit Time"
                        value={profile.columns.exitTime}
                        required
                        hasHeader={profile.csv.hasHeader}
                        inspectedHasColumns={inspectedHasColumns}
                    columnOptions={columnOptions}
                        disabled={disabled}
                        onChange={(ref) =>
                          updateCompletedCols({
                            exitTimestamp: null,
                            exitTime: ref,
                          })
                        }
                      />
                    </>
                  )}

                  <ColumnRefField
                    label="Account ID"
                    ariaLabel="Column: Account ID"
                    value={profile.columns.accountId}
                    hint={
                      defaultAccountId
                        ? `Unmapped/blank rows use target account ${defaultAccountId}.`
                        : "Optional if a Target Account is selected above."
                    }
                    hasHeader={profile.csv.hasHeader}
                    inspectedHasColumns={inspectedHasColumns}
                    columnOptions={columnOptions}
                    disabled={disabled}
                    onChange={(ref) => updateCompletedCols({ accountId: ref })}
                  />
                  <ColumnRefField
                    label="Contract / Symbol"
                    ariaLabel="Column: Contract"
                    value={profile.columns.contract}
                    hasHeader={profile.csv.hasHeader}
                    inspectedHasColumns={inspectedHasColumns}
                    columnOptions={columnOptions}
                    disabled={disabled}
                    onChange={(ref) => updateCompletedCols({ contract: ref })}
                  />
                  <ColumnRefField
                    label="Trade ID"
                    ariaLabel="Column: Trade ID"
                    value={profile.columns.tradeId}
                    hasHeader={profile.csv.hasHeader}
                    inspectedHasColumns={inspectedHasColumns}
                    columnOptions={columnOptions}
                    disabled={disabled}
                    onChange={(ref) => updateCompletedCols({ tradeId: ref })}
                  />
                  <ColumnRefField
                    label="Timezone"
                    ariaLabel="Column: Timezone"
                    value={profile.columns.timezone}
                    hasHeader={profile.csv.hasHeader}
                    inspectedHasColumns={inspectedHasColumns}
                    columnOptions={columnOptions}
                    disabled={disabled}
                    onChange={(ref) => updateCompletedCols({ timezone: ref })}
                  />

                  {!completedSeparateCommission ? (
                    <ColumnRefField
                      label="Commission (Round-Trip)"
                      ariaLabel="Column: Commission"
                      value={profile.columns.commission}
                      hasHeader={profile.csv.hasHeader}
                      inspectedHasColumns={inspectedHasColumns}
                    columnOptions={columnOptions}
                      disabled={disabled}
                      onChange={(ref) =>
                        updateCompletedCols({
                          commission: ref,
                          entryCommission: null,
                          exitCommission: null,
                        })
                      }
                    />
                  ) : (
                    <>
                      <ColumnRefField
                        label="Entry Commission"
                        ariaLabel="Column: Entry Commission"
                        value={profile.columns.entryCommission}
                        hasHeader={profile.csv.hasHeader}
                        inspectedHasColumns={inspectedHasColumns}
                    columnOptions={columnOptions}
                        disabled={disabled}
                        onChange={(ref) =>
                          updateCompletedCols({
                            commission: null,
                            entryCommission: ref,
                          })
                        }
                      />
                      <ColumnRefField
                        label="Exit Commission"
                        ariaLabel="Column: Exit Commission"
                        value={profile.columns.exitCommission}
                        hasHeader={profile.csv.hasHeader}
                        inspectedHasColumns={inspectedHasColumns}
                    columnOptions={columnOptions}
                        disabled={disabled}
                        onChange={(ref) =>
                          updateCompletedCols({
                            commission: null,
                            exitCommission: ref,
                          })
                        }
                      />
                    </>
                  )}

                  {!completedSeparateFee ? (
                    <ColumnRefField
                      label="Fee (Round-Trip)"
                      ariaLabel="Column: Fee"
                      value={profile.columns.fee}
                      hasHeader={profile.csv.hasHeader}
                      inspectedHasColumns={inspectedHasColumns}
                    columnOptions={columnOptions}
                      disabled={disabled}
                      onChange={(ref) =>
                        updateCompletedCols({
                          fee: ref,
                          entryFee: null,
                          exitFee: null,
                        })
                      }
                    />
                  ) : (
                    <>
                      <ColumnRefField
                        label="Entry Fee"
                        ariaLabel="Column: Entry Fee"
                        value={profile.columns.entryFee}
                        hasHeader={profile.csv.hasHeader}
                        inspectedHasColumns={inspectedHasColumns}
                    columnOptions={columnOptions}
                        disabled={disabled}
                        onChange={(ref) =>
                          updateCompletedCols({ fee: null, entryFee: ref })
                        }
                      />
                      <ColumnRefField
                        label="Exit Fee"
                        ariaLabel="Column: Exit Fee"
                        value={profile.columns.exitFee}
                        hasHeader={profile.csv.hasHeader}
                        inspectedHasColumns={inspectedHasColumns}
                    columnOptions={columnOptions}
                        disabled={disabled}
                        onChange={(ref) =>
                          updateCompletedCols({ fee: null, exitFee: ref })
                        }
                      />
                    </>
                  )}
                </div>
              </>
            )}
          </div>

          <details className="mapping-details" open>
            <summary>CSV Format, Exact Decimal &amp; Timestamp Rules</summary>
            <div className="mapping-grid">
              <label className="field-group">
                <span>Delimiter</span>
                <select
                  aria-label="CSV Delimiter"
                  value={delimiterPresetValue}
                  onChange={(event) => {
                    const val = event.target.value;
                    if (val !== "custom") {
                      handleDelimiterChange(val, false);
                    }
                  }}
                  disabled={disabled}
                >
                  <option value=",">Comma (,)</option>
                  <option value=";">Semicolon (;)</option>
                  <option value={"\t"}>Tab (\t)</option>
                  <option value="|">Pipe (|)</option>
                  {delimiterPresetValue === "custom" && (
                    <option value="custom">
                      Custom ({profile.csv.delimiter})
                    </option>
                  )}
                </select>
              </label>

              <label className="field-group">
                <span>Quote Character</span>
                <input
                  aria-label="CSV Quote Character"
                  type="text"
                  maxLength={1}
                  value={profile.csv.quoteChar}
                  onChange={(event) =>
                    commitProfile({
                      ...profile,
                      csv: { ...profile.csv, quoteChar: event.target.value },
                    })
                  }
                  disabled={disabled}
                />
              </label>

              <label className="field-group">
                <span>Skip Preamble Rows</span>
                <input
                  aria-label="Skip preamble rows"
                  type="number"
                  min={0}
                  value={profile.csv.skipRows}
                  onChange={(event) => {
                    const parsed = Number.parseInt(event.target.value, 10);
                    commitProfile({
                      ...profile,
                      csv: {
                        ...profile.csv,
                        skipRows:
                          Number.isInteger(parsed) && parsed >= 0 ? parsed : 0,
                      },
                    });
                  }}
                  disabled={disabled}
                />
              </label>

              <label className="field-group">
                <span>Comment Prefix (Optional)</span>
                <input
                  aria-label="Comment prefix"
                  type="text"
                  placeholder="e.g. #"
                  value={profile.csv.commentPrefix ?? ""}
                  onChange={(event) =>
                    commitProfile({
                      ...profile,
                      csv: {
                        ...profile.csv,
                        commentPrefix: event.target.value.trim()
                          ? event.target.value
                          : null,
                      },
                    })
                  }
                  disabled={disabled}
                />
              </label>

              <label className="field-group">
                <span>Decimal Separator</span>
                <select
                  aria-label="Decimal Separator"
                  value={profile.numberFormat.decimalSeparator}
                  onChange={(event) => {
                    const nextDec = event.target.value as DecimalSeparator;
                    const nextThousands =
                      profile.numberFormat.thousandsSeparator === nextDec
                        ? null
                        : profile.numberFormat.thousandsSeparator;
                    commitProfile({
                      ...profile,
                      numberFormat: {
                        ...profile.numberFormat,
                        decimalSeparator: nextDec,
                        thousandsSeparator: nextThousands,
                      },
                    });
                  }}
                  disabled={disabled}
                >
                  <option value=".">Dot (1234.56)</option>
                  <option value=",">Comma (1234,56)</option>
                </select>
              </label>

              <label className="field-group">
                <span>Thousands Separator</span>
                <select
                  aria-label="Thousands Separator"
                  value={profile.numberFormat.thousandsSeparator ?? ""}
                  onChange={(event) => {
                    const raw = event.target.value;
                    commitProfile({
                      ...profile,
                      numberFormat: {
                        ...profile.numberFormat,
                        thousandsSeparator: raw
                          ? (raw as ThousandsSeparator)
                          : null,
                      },
                    });
                  }}
                  disabled={disabled}
                >
                  <option value="">None</option>
                  {profile.numberFormat.decimalSeparator !== "," && (
                    <option value=",">Comma (1,234.56)</option>
                  )}
                  {profile.numberFormat.decimalSeparator !== "." && (
                    <option value=".">Dot (1.234,56)</option>
                  )}
                  <option value=" ">Space (1 234.56)</option>
                  <option value="'">Apostrophe (1&apos;234.56)</option>
                  <option value="_">Underscore (1_234.56)</option>
                </select>
              </label>

              <label className="field-group">
                <span>Cost Sign Convention</span>
                <select
                  aria-label="Cost Sign Convention"
                  value={profile.numberFormat.costSignConvention}
                  onChange={(event) =>
                    commitProfile({
                      ...profile,
                      numberFormat: {
                        ...profile.numberFormat,
                        costSignConvention: event.target
                          .value as CostSignConvention,
                      },
                    })
                  }
                  disabled={disabled}
                >
                  <option value="nonNegative">Non-negative (1.25)</option>
                  <option value="negativeAsCost">
                    Negative as cost (-1.25)
                  </option>
                  <option value="absolute">Absolute magnitude</option>
                </select>
              </label>

              <label className="field-group">
                <span>Currency Symbols (comma-separated)</span>
                <BufferedListField
                  key="currency-symbols"
                  ariaLabel="Currency Symbols"
                  mode="comma"
                  placeholder="e.g. $, €, EUR"
                  values={profile.numberFormat.currencySymbols}
                  onCommit={(nextValues) =>
                    commitProfile({
                      ...profile,
                      numberFormat: {
                        ...profile.numberFormat,
                        currencySymbols: nextValues,
                      },
                    })
                  }
                  disabled={disabled}
                />
              </label>

              <label className="field-group">
                <span>Timestamp Format Preset</span>
                <select
                  aria-label="Timestamp Format Preset"
                  value=""
                  onChange={(event) => {
                    const preset = COMMON_TIMESTAMP_FORMAT_PRESETS.find(
                      (item) => item.label === event.target.value,
                    );
                    if (preset) {
                      commitProfile({
                        ...profile,
                        timestamp: {
                          ...profile.timestamp,
                          formats: [...preset.formats],
                        },
                      });
                    }
                  }}
                  disabled={disabled}
                >
                  <option value="">Apply timestamp preset...</option>
                  {COMMON_TIMESTAMP_FORMAT_PRESETS.map((preset) => (
                    <option key={preset.label} value={preset.label}>
                      {preset.label}
                    </option>
                  ))}
                </select>
              </label>

              <label className="field-group">
                <span>Naive Timezone Policy</span>
                <select
                  aria-label="Naive Timezone Policy"
                  value={profile.timestamp.timezone.mode}
                  onChange={(event) => {
                    const mode = event.target.value;
                    let nextTz: TimezoneConfig = { mode: "requireExplicit" };
                    if (mode === "iana") {
                      nextTz = { mode: "iana", timezone: "UTC" };
                    } else if (mode === "fixedOffset") {
                      nextTz = { mode: "fixedOffset", offset: "+00:00" };
                    }
                    commitProfile({
                      ...profile,
                      timestamp: { ...profile.timestamp, timezone: nextTz },
                    });
                  }}
                  disabled={disabled}
                >
                  <option value="requireExplicit">
                    Ask user if timezone missing
                  </option>
                  <option value="iana">IANA Timezone</option>
                  <option value="fixedOffset">Fixed UTC Offset</option>
                </select>
              </label>

              {profile.timestamp.timezone.mode === "iana" && (
                <label className="field-group">
                  <span>IANA Timezone</span>
                  <input
                    aria-label="Mapping IANA Timezone"
                    type="text"
                    placeholder="e.g. America/New_York or UTC"
                    value={profile.timestamp.timezone.timezone}
                    onChange={(event) =>
                      commitProfile({
                        ...profile,
                        timestamp: {
                          ...profile.timestamp,
                          timezone: {
                            mode: "iana",
                            timezone: event.target.value,
                          },
                        },
                      })
                    }
                    disabled={disabled}
                  />
                </label>
              )}

              {profile.timestamp.timezone.mode === "fixedOffset" && (
                <label className="field-group">
                  <span>Fixed UTC Offset</span>
                  <input
                    aria-label="Mapping Fixed Offset"
                    type="text"
                    placeholder="e.g. +02:00 or -05:00"
                    value={profile.timestamp.timezone.offset}
                    onChange={(event) =>
                      commitProfile({
                        ...profile,
                        timestamp: {
                          ...profile.timestamp,
                          timezone: {
                            mode: "fixedOffset",
                            offset: event.target.value,
                          },
                        },
                      })
                    }
                    disabled={disabled}
                  />
                </label>
              )}

              {profile.rowMode === "completedTrade" && (
                <label className="field-group">
                  <span>Round-Trip Cost Allocation</span>
                  <select
                    aria-label="Completed Trade Cost Allocation"
                    value={profile.costAllocation}
                    onChange={(event) =>
                      commitProfile({
                        ...profile,
                        costAllocation: event.target
                          .value as CompletedTradeCostAllocation,
                      })
                    }
                    disabled={disabled}
                  >
                    <option value="splitEvenly">
                      Split evenly (exact base-10 conservation)
                    </option>
                    <option value="entryOnly">Entry fill only</option>
                    <option value="exitOnly">Exit fill only</option>
                  </select>
                </label>
              )}
            </div>

            <div className="mapping-toggles-bar">
              <label className="checkbox-label">
                <input
                  aria-label="CSV has header row"
                  type="checkbox"
                  checked={profile.csv.hasHeader}
                  onChange={(event) =>
                    commitProfile(
                      convertColumnRefsForHeaderMode(
                        profile,
                        event.target.checked,
                        inspectResult,
                      ),
                    )
                  }
                  disabled={disabled}
                />
                CSV has header row
              </label>
              <label className="checkbox-label">
                <input
                  type="checkbox"
                  checked={profile.csv.trimFields}
                  onChange={(event) =>
                    commitProfile({
                      ...profile,
                      csv: { ...profile.csv, trimFields: event.target.checked },
                    })
                  }
                  disabled={disabled}
                />
                Trim whitespace
              </label>
              <label className="checkbox-label">
                <input
                  type="checkbox"
                  checked={profile.numberFormat.allowParenthesesNegative}
                  onChange={(event) =>
                    commitProfile({
                      ...profile,
                      numberFormat: {
                        ...profile.numberFormat,
                        allowParenthesesNegative: event.target.checked,
                      },
                    })
                  }
                  disabled={disabled}
                />
                Allow accounting parentheses (1.25)
              </label>
            </div>

            <div className="mapping-grid">
              <label className="field-group">
                <span>Timestamp Formats (one per line)</span>
                <BufferedListField
                  key="timestamp-formats"
                  ariaLabel="Timestamp Formats"
                  mode="lines"
                  rows={3}
                  placeholder="e.g. %Y-%m-%d %H:%M:%S"
                  values={profile.timestamp.formats}
                  onCommit={(nextFormats) =>
                    commitProfile({
                      ...profile,
                      timestamp: {
                        ...profile.timestamp,
                        formats: nextFormats,
                      },
                    })
                  }
                  disabled={disabled}
                />
              </label>

              {profile.rowMode === "execution" ? (
                <>
                  <label className="field-group">
                    <span>Buy Side Tokens (comma-separated)</span>
                    <BufferedListField
                      key="side-buy"
                      ariaLabel="Buy Side Tokens"
                      mode="comma"
                      values={profile.sideValues.buy}
                      onCommit={(nextTokens) =>
                        commitProfile({
                          ...profile,
                          sideValues: {
                            ...profile.sideValues,
                            buy: nextTokens,
                          },
                        })
                      }
                      disabled={disabled}
                    />
                  </label>
                  <label className="field-group">
                    <span>Sell Side Tokens (comma-separated)</span>
                    <BufferedListField
                      key="side-sell"
                      ariaLabel="Sell Side Tokens"
                      mode="comma"
                      values={profile.sideValues.sell}
                      onCommit={(nextTokens) =>
                        commitProfile({
                          ...profile,
                          sideValues: {
                            ...profile.sideValues,
                            sell: nextTokens,
                          },
                        })
                      }
                      disabled={disabled}
                    />
                  </label>
                </>
              ) : (
                <>
                  <label className="field-group">
                    <span>Long Direction Tokens (comma-separated)</span>
                    <BufferedListField
                      key="dir-long"
                      ariaLabel="Long Direction Tokens"
                      mode="comma"
                      values={profile.directionValues.long}
                      onCommit={(nextTokens) =>
                        commitProfile({
                          ...profile,
                          directionValues: {
                            ...profile.directionValues,
                            long: nextTokens,
                          },
                        })
                      }
                      disabled={disabled}
                    />
                  </label>
                  <label className="field-group">
                    <span>Short Direction Tokens (comma-separated)</span>
                    <BufferedListField
                      key="dir-short"
                      ariaLabel="Short Direction Tokens"
                      mode="comma"
                      values={profile.directionValues.short}
                      onCommit={(nextTokens) =>
                        commitProfile({
                          ...profile,
                          directionValues: {
                            ...profile.directionValues,
                            short: nextTokens,
                          },
                        })
                      }
                      disabled={disabled}
                    />
                  </label>
                </>
              )}
            </div>
          </details>

          <div className="mapping-save-bar">
            <span className="muted-line">
              Saving validates this declarative JSON profile in Rust and stores
              it in SQLite (<code>import_mappings</code>).
            </span>
            <button
              type="button"
              className="primary-button"
              onClick={onSaveMapping}
              disabled={
                disabled ||
                !mappingJsonDraft.trim() ||
                !profile.mappingId.trim() ||
                !profile.name.trim()
              }
            >
              Save Mapping
            </button>
          </div>
        </>
      )}

      <div className="editor-block">
        <label className="field-group">
          <span>Declarative JSON Column Mapping</span>
          <textarea
            aria-label="Mapping JSON"
            rows={8}
            value={mappingJsonDraft}
            onChange={(event) => onMappingJsonChange(event.target.value)}
            disabled={disabled}
          />
        </label>
        <div className="actions">
          <button
            type="button"
            className="secondary-button"
            onClick={onSaveMapping}
            disabled={disabled || !mappingJsonDraft.trim()}
          >
            Save Mapping JSON
          </button>
        </div>
      </div>
    </div>
  );
}
