import { useState } from "react";
import {
  CurrencyReport,
  GroupBarGeometry,
  MonetaryAmount,
  RMultiple,
  RealizedResultCurve,
  ReportMetrics,
  ReportSection,
  TagFilterMode,
  TagRecord,
  TradeReport,
  TradeStatus,
  WinRate,
  decimalSign,
  formatMonetaryAmount,
  formatRMultiple,
  formatWinRate,
} from "../ipc";

export type ReportGroupingTab = "instrument" | "tag" | "account" | "day";

export interface ReportsFilterSummary {
  accountId: string;
  instrument: string;
  status: TradeStatus | "";
  dateFrom: string;
  dateTo: string;
  tagIds: number[];
  tagMatchMode: TagFilterMode;
}

export interface ReportsSectionProps {
  report: TradeReport | null;
  reportError: string | null;
  loading: boolean;
  separateSimulationAccounts: boolean;
  activeFilters: ReportsFilterSummary;
  tags: TagRecord[];
  onToggleSeparateSimulation: (separate: boolean) => void;
  onRefresh: () => void;
}

const GROUPING_TABS: Array<{ id: ReportGroupingTab; label: string }> = [
  { id: "instrument", label: "By Instrument" },
  { id: "tag", label: "By Tag" },
  { id: "account", label: "By Account" },
  { id: "day", label: "By Day" },
];

const CURVE_VIEW_WIDTH = 640;
const CURVE_VIEW_HEIGHT = 220;
const CURVE_PAD_LEFT = 96;
const CURVE_PAD_RIGHT = 20;
const CURVE_PAD_TOP = 18;
const CURVE_PAD_BOTTOM = 28;
const CURVE_PLOT_WIDTH = CURVE_VIEW_WIDTH - CURVE_PAD_LEFT - CURVE_PAD_RIGHT;
const CURVE_PLOT_HEIGHT = CURVE_VIEW_HEIGHT - CURVE_PAD_TOP - CURVE_PAD_BOTTOM;

const BAR_VIEW_WIDTH = 640;
const BAR_ROW_HEIGHT = 30;
const BAR_PAD_TOP = 12;
const BAR_PAD_BOTTOM = 12;
const BAR_CENTER_X = 330;
const BAR_MAX_HALF_WIDTH = 132;
const BAR_HEIGHT = 16;

function projectCurveX(permille: number): number {
  return CURVE_PAD_LEFT + (permille / 1000) * CURVE_PLOT_WIDTH;
}

function projectCurveY(permille: number): number {
  return CURVE_PAD_TOP + (permille / 1000) * CURVE_PLOT_HEIGHT;
}

function pnlToneClass(value: string): string {
  const sign = decimalSign(value);
  if (sign === "positive") {
    return "value-positive";
  }
  if (sign === "negative") {
    return "value-negative";
  }
  return "value-neutral";
}

function monetaryToneClass(
  amount: MonetaryAmount,
  colorBySign: boolean,
): string {
  if (amount.state === "unknown") {
    return "value-unknown";
  }
  if (!colorBySign) {
    return "";
  }
  return pnlToneClass(amount.value);
}

function rToneClass(r: RMultiple): string {
  if (r.state === "unknown") {
    return "value-unknown";
  }
  if (r.state === "notCalculable") {
    return "value-muted";
  }
  return pnlToneClass(r.value);
}

function winRateToneClass(winRate: WinRate): string {
  if (winRate.state === "unknown") {
    return "value-unknown";
  }
  if (winRate.state === "notCalculable") {
    return "value-muted";
  }
  return "value-neutral";
}

interface ChartableGroupRow {
  key: string;
  label: string;
  sublabel?: string;
  badge?: string;
  badgeClass?: string;
  metrics: ReportMetrics;
  chart: GroupBarGeometry;
}

function RealizedCurveChart({
  curve,
  currency,
  sectionLabel,
}: {
  curve: RealizedResultCurve;
  currency: string;
  sectionLabel: string;
}) {
  if (curve.points.length === 0) {
    return (
      <div className="report-chart-card">
        <div className="report-chart-header">
          <h4>Realized Result Curve ({currency})</h4>
        </div>
        <p className="empty-state">
          No realized exits yet in {currency} for the active filter.
        </p>
      </div>
    );
  }

  const originX = projectCurveX(0);
  const zeroY = projectCurveY(curve.zeroYPermille);

  const grossPolylinePoints = [
    `${originX.toFixed(1)},${zeroY.toFixed(1)}`,
    ...curve.points.map(
      (pt) =>
        `${projectCurveX(pt.xPermille).toFixed(1)},${projectCurveY(pt.grossYPermille).toFixed(1)}`,
    ),
  ].join(" ");

  const leadingKnownNetPoints = [];
  for (const pt of curve.points) {
    if (pt.netYPermille === null) {
      break;
    }
    leadingKnownNetPoints.push(pt);
  }

  const netPolylinePoints =
    leadingKnownNetPoints.length > 0
      ? [
          `${originX.toFixed(1)},${zeroY.toFixed(1)}`,
          ...leadingKnownNetPoints.map(
            (pt) =>
              `${projectCurveX(pt.xPermille).toFixed(1)},${projectCurveY(pt.netYPermille as number).toFixed(1)}`,
          ),
        ].join(" ")
      : null;

  const firstPoint = curve.points[0];
  const lastPoint = curve.points[curve.points.length - 1];
  const showTopLabel = curve.maxValue !== "0" && curve.zeroYPermille > 70;
  const showBottomLabel = curve.minValue !== "0" && curve.zeroYPermille < 930;

  return (
    <div className="report-chart-card">
      <div className="report-chart-header">
        <h4>Realized Result Curve ({currency})</h4>
        <div className="chart-legend" aria-label="Chart legend">
          <span className="legend-item">
            <span className="legend-swatch legend-swatch-net" />
            Cumulative Net P&amp;L
          </span>
          <span className="legend-item">
            <span className="legend-swatch legend-swatch-gross" />
            Cumulative Gross P&amp;L
          </span>
        </div>
      </div>

      {curve.hasUnknownNetSegment && (
        <p className="warning-banner" role="status">
          Missing execution costs make cumulative net P&amp;L Unknown from the
          first missing-cost trade onward. Cumulative gross P&amp;L remains
          plotted for all realized trades.
        </p>
      )}

      <div className="svg-chart-frame">
        <svg
          className="report-svg-chart"
          viewBox={`0 0 ${CURVE_VIEW_WIDTH} ${CURVE_VIEW_HEIGHT}`}
          role="img"
          aria-label={`Realized result curve for ${sectionLabel} (${currency})`}
        >
          {/* Plot border lines */}
          <line
            x1={CURVE_PAD_LEFT}
            y1={CURVE_PAD_TOP}
            x2={CURVE_VIEW_WIDTH - CURVE_PAD_RIGHT}
            y2={CURVE_PAD_TOP}
            className="chart-grid-line"
          />
          <line
            x1={CURVE_PAD_LEFT}
            y1={CURVE_PAD_TOP + CURVE_PLOT_HEIGHT}
            x2={CURVE_VIEW_WIDTH - CURVE_PAD_RIGHT}
            y2={CURVE_PAD_TOP + CURVE_PLOT_HEIGHT}
            className="chart-grid-line"
          />
          {/* Zero baseline */}
          <line
            x1={CURVE_PAD_LEFT}
            y1={zeroY}
            x2={CURVE_VIEW_WIDTH - CURVE_PAD_RIGHT}
            y2={zeroY}
            className="chart-zero-line"
          />

          {/* Y-axis exact labels from Rust */}
          {showTopLabel && (
            <text
              x={CURVE_PAD_LEFT - 8}
              y={CURVE_PAD_TOP + 4}
              textAnchor="end"
              className="chart-axis-label"
            >
              {curve.maxValue} {currency}
            </text>
          )}
          <text
            x={CURVE_PAD_LEFT - 8}
            y={zeroY + 4}
            textAnchor="end"
            className="chart-axis-label chart-axis-zero"
          >
            0 {currency}
          </text>
          {showBottomLabel && (
            <text
              x={CURVE_PAD_LEFT - 8}
              y={CURVE_PAD_TOP + CURVE_PLOT_HEIGHT + 4}
              textAnchor="end"
              className="chart-axis-label"
            >
              {curve.minValue} {currency}
            </text>
          )}

          {/* Cumulative gross P&L line */}
          <polyline
            fill="none"
            points={grossPolylinePoints}
            className="chart-line-gross"
          />

          {/* Cumulative net P&L line (strictly where known) */}
          {netPolylinePoints && (
            <polyline
              fill="none"
              points={netPolylinePoints}
              className="chart-line-net"
            />
          )}

          {/* Origin marker */}
          <circle cx={originX} cy={zeroY} r={3} className="chart-dot-origin" />

          {/* Trade realization points */}
          {curve.points.map((pt) => {
            const cx = projectCurveX(pt.xPermille);
            const grossCy = projectCurveY(pt.grossYPermille);
            const netCy =
              pt.netYPermille !== null ? projectCurveY(pt.netYPermille) : null;
            const fillSuffix =
              pt.fillId && pt.fillId !== pt.tradeId ? ` / ${pt.fillId}` : "";
            const tooltip = `#${pt.pointIndex} ${pt.tradeId}${fillSuffix} (${pt.dayUtc}) — Cum Gross: ${pt.cumulativeRealizedGrossPnl} ${currency}, Cum Net: ${formatMonetaryAmount(pt.cumulativeRealizedNetPnl, currency)}`;
            return (
              <g key={`${pt.pointIndex}:${pt.tradeId}:${pt.fillId ?? ""}`}>
                <circle
                  cx={cx}
                  cy={grossCy}
                  r={3.5}
                  className={
                    pt.hasMissingCost
                      ? "chart-dot-missing"
                      : "chart-dot-gross"
                  }
                >
                  <title>{tooltip}</title>
                </circle>
                {netCy !== null && (
                  <circle cx={cx} cy={netCy} r={3.5} className="chart-dot-net">
                    <title>{tooltip}</title>
                  </circle>
                )}
              </g>
            );
          })}

          {/* X-axis start/end labels */}
          <text
            x={CURVE_PAD_LEFT}
            y={CURVE_VIEW_HEIGHT - 8}
            textAnchor="start"
            className="chart-axis-label"
          >
            Start (0) · {firstPoint.dayUtc}
          </text>
          <text
            x={CURVE_VIEW_WIDTH - CURVE_PAD_RIGHT}
            y={CURVE_VIEW_HEIGHT - 8}
            textAnchor="end"
            className="chart-axis-label"
          >
            {lastPoint.dayUtc} ({curve.points.length} realized)
          </text>
        </svg>
      </div>

      <div className="curve-footer-stats">
        <span className="muted-line">
          Points: <strong>{curve.points.length}</strong>
        </span>
        <span className="muted-line">
          Latest Cumulative Gross:{" "}
          <strong className={pnlToneClass(lastPoint.cumulativeRealizedGrossPnl)}>
            {lastPoint.cumulativeRealizedGrossPnl} {currency}
          </strong>
        </span>
        <span className="muted-line">
          Latest Cumulative Net:{" "}
          <strong
            className={monetaryToneClass(
              lastPoint.cumulativeRealizedNetPnl,
              true,
            )}
          >
            {formatMonetaryAmount(lastPoint.cumulativeRealizedNetPnl, currency)}
          </strong>
        </span>
      </div>
    </div>
  );
}

function GroupedPnlBarChart({
  rows,
  currency,
  groupTitle,
  sectionLabel,
}: {
  rows: ChartableGroupRow[];
  currency: string;
  groupTitle: string;
  sectionLabel: string;
}) {
  if (rows.length === 0) {
    return null;
  }

  const svgHeight = BAR_PAD_TOP + rows.length * BAR_ROW_HEIGHT + BAR_PAD_BOTTOM;

  return (
    <div className="report-chart-card">
      <div className="report-chart-header">
        <h4>
          {groupTitle} Realized Result ({currency})
        </h4>
        <span className="muted-line">
          Bars plot Rust-calculated realized net P&amp;L (or gross outline when
          costs are missing)
        </span>
      </div>

      <div className="svg-chart-frame">
        <svg
          className="report-svg-chart"
          viewBox={`0 0 ${BAR_VIEW_WIDTH} ${svgHeight}`}
          role="img"
          aria-label={`${groupTitle} realized P&L chart for ${sectionLabel} (${currency})`}
        >
          {/* Zero center line */}
          <line
            x1={BAR_CENTER_X}
            y1={BAR_PAD_TOP - 4}
            x2={BAR_CENTER_X}
            y2={svgHeight - BAR_PAD_BOTTOM + 4}
            className="chart-zero-line"
          />

          {rows.map((row, index) => {
            const rowTop = BAR_PAD_TOP + index * BAR_ROW_HEIGHT;
            const barY = rowTop + (BAR_ROW_HEIGHT - BAR_HEIGHT) / 2;
            const textY = rowTop + BAR_ROW_HEIGHT / 2 + 4;
            const net = row.metrics.realizedNetPnl;

            let rectX: number;
            let rectW: number;
            let barClass: string;
            let valueText: string;

            if (
              net.state === "known" &&
              row.chart.netMagnitudePermille !== null
            ) {
              const sign = decimalSign(net.value);
              const scaledWidth =
                (row.chart.netMagnitudePermille / 1000) * BAR_MAX_HALF_WIDTH;
              valueText = `${net.value} ${currency}`;
              if (sign === "positive") {
                rectX = BAR_CENTER_X;
                rectW = Math.max(2, scaledWidth);
                barClass = "report-bar-positive";
              } else if (sign === "negative") {
                rectW = Math.max(2, scaledWidth);
                rectX = BAR_CENTER_X - rectW;
                barClass = "report-bar-negative";
              } else {
                rectX = BAR_CENTER_X - 1;
                rectW = 2;
                barClass = "report-bar-neutral";
              }
            } else {
              const grossSign = decimalSign(row.metrics.realizedGrossPnl);
              const scaledWidth =
                (row.chart.grossMagnitudePermille / 1000) * BAR_MAX_HALF_WIDTH;
              valueText = `Unknown (Gross ${row.metrics.realizedGrossPnl} ${currency})`;
              barClass = "report-bar-unknown";
              if (grossSign === "positive") {
                rectX = BAR_CENTER_X;
                rectW = Math.max(2, scaledWidth);
              } else if (grossSign === "negative") {
                rectW = Math.max(2, scaledWidth);
                rectX = BAR_CENTER_X - rectW;
              } else {
                rectX = BAR_CENTER_X - 1;
                rectW = 2;
              }
            }

            const truncatedLabel =
              row.label.length > 22 ? `${row.label.slice(0, 21)}…` : row.label;

            return (
              <g key={row.key}>
                <text
                  x={10}
                  y={textY}
                  textAnchor="start"
                  className="chart-bar-label"
                >
                  {truncatedLabel}
                  <title>{row.label}</title>
                </text>
                <rect
                  x={rectX}
                  y={barY}
                  width={rectW}
                  height={BAR_HEIGHT}
                  rx={3}
                  className={barClass}
                >
                  <title>
                    {row.label}: Net {formatMonetaryAmount(net, currency)} ·
                    Gross {row.metrics.realizedGrossPnl} {currency}
                  </title>
                </rect>
                <text
                  x={BAR_VIEW_WIDTH - 8}
                  y={textY}
                  textAnchor="end"
                  className="chart-bar-value"
                >
                  {valueText}
                </text>
              </g>
            );
          })}
        </svg>
      </div>
    </div>
  );
}

function CurrencyReportPanel({
  currencyReport,
  sectionLabel,
  activeGrouping,
}: {
  currencyReport: CurrencyReport;
  sectionLabel: string;
  activeGrouping: ReportGroupingTab;
}) {
  const { currency, summary, realizedCurve } = currencyReport;

  const groupRows: ChartableGroupRow[] =
    activeGrouping === "instrument"
      ? currencyReport.byInstrument.map((row) => ({
          key: `inst:${row.instrument}`,
          label: row.instrument,
          sublabel:
            row.contracts.length > 1 ||
            (row.contracts.length === 1 && row.contracts[0] !== row.instrument)
              ? row.contracts.join(", ")
              : undefined,
          metrics: row.metrics,
          chart: row.chart,
        }))
      : activeGrouping === "tag"
        ? currencyReport.byTag.map((row) => ({
            key: `tag:${row.tagId ?? "untagged"}`,
            label: row.tagName,
            badge: row.isUntagged ? "untagged" : undefined,
            badgeClass: row.isUntagged ? "pill-muted" : undefined,
            metrics: row.metrics,
            chart: row.chart,
          }))
        : activeGrouping === "account"
          ? currencyReport.byAccount.map((row) => ({
              key: `acc:${row.accountId}`,
              label: row.accountId,
              sublabel:
                row.displayName !== row.accountId ? row.displayName : undefined,
              badge: row.accountKind,
              badgeClass: row.isSimulation ? "pill-sim" : "pill-live",
              metrics: row.metrics,
              chart: row.chart,
            }))
          : currencyReport.byDay.map((row) => ({
              key: `day:${row.dayUtc}`,
              label: row.dayUtc,
              metrics: row.metrics,
              chart: row.chart,
            }));

  const groupTitle =
    activeGrouping === "instrument"
      ? "Instrument"
      : activeGrouping === "tag"
        ? "Tag"
        : activeGrouping === "account"
          ? "Account"
          : "UTC Day";

  const hasOpenCostToShow =
    summary.openTradeCount > 0 ||
    summary.openCost.state === "unknown" ||
    decimalSign(summary.openCost.value) !== "zero";

  return (
    <div
      className="currency-report-card"
      role="region"
      aria-label={`Currency report: ${sectionLabel} ${currency}`}
    >
      <div className="currency-report-header">
        <div className="detail-badges">
          <h3 className="currency-report-title">{currency} Summary</h3>
          <span className="pill">{currency}</span>
          <span className="pill pill-muted">
            {summary.tradeCount} trade(s) ({summary.closedTradeCount} closed,{" "}
            {summary.openTradeCount} open)
          </span>
          {summary.missingCostTradeCount > 0 && (
            <span className="pill pill-warning-badge">
              {summary.missingCostTradeCount} missing cost(s)
            </span>
          )}
        </div>
      </div>

      {summary.missingCostTradeCount > 0 && (
        <div role="status" className="panel panel-warning detail-callout">
          <strong>Missing costs in {currency}:</strong>{" "}
          {summary.missingCostTradeCount} trade(s) have missing execution costs
          ({summary.missingFeeTradeCount} missing fee,{" "}
          {summary.missingRealizedCostTradeCount} affecting realized results,{" "}
          {summary.missingOpenCostTradeCount} affecting open carrying costs).
          Missing costs are never coerced to zero.
        </div>
      )}

      <div className="report-kpi-grid" aria-label={`${currency} key metrics`}>
        <div className="summary-card report-kpi-card">
          <span className="report-kpi-label">Trades</span>
          <strong className="report-kpi-value mono-cell">
            {summary.tradeCount}
          </strong>
          <span className="field-hint">
            {summary.closedTradeCount} closed · {summary.openTradeCount} open
          </span>
        </div>

        <div className="summary-card report-kpi-card">
          <span className="report-kpi-label">Win Rate (Closed Net)</span>
          <strong
            className={`report-kpi-value mono-cell decimal-wrap-cell ${winRateToneClass(summary.winRate)}`}
          >
            {formatWinRate(summary.winRate)}
          </strong>
          <span className="field-hint">
            {summary.winningTradeCount}W / {summary.losingTradeCount}L /{" "}
            {summary.breakevenTradeCount}BE
            {summary.unknownOutcomeTradeCount > 0
              ? ` · ${summary.unknownOutcomeTradeCount} unknown`
              : ""}
          </span>
        </div>

        <div className="summary-card report-kpi-card">
          <span className="report-kpi-label">Gross Result</span>
          <strong
            className={`report-kpi-value mono-cell decimal-wrap-cell ${pnlToneClass(summary.realizedGrossPnl)}`}
          >
            {summary.realizedGrossPnl} {currency}
          </strong>
          <span className="field-hint">Realized gross P&amp;L</span>
        </div>

        <div className="summary-card report-kpi-card">
          <span className="report-kpi-label">Costs</span>
          <strong
            className={`report-kpi-value mono-cell decimal-wrap-cell ${monetaryToneClass(summary.realizedCost, false)}`}
          >
            {formatMonetaryAmount(summary.realizedCost, currency)}
          </strong>
          <span className="field-hint">
            Comm: {formatMonetaryAmount(summary.realizedCommission, currency)} ·
            Fee: {formatMonetaryAmount(summary.realizedFee, currency)}
            {hasOpenCostToShow
              ? ` · Open: ${formatMonetaryAmount(summary.openCost, currency)}`
              : ""}
          </span>
        </div>

        <div className="summary-card report-kpi-card">
          <span className="report-kpi-label">Net Result</span>
          <strong
            className={`report-kpi-value mono-cell decimal-wrap-cell ${monetaryToneClass(summary.realizedNetPnl, true)}`}
          >
            {formatMonetaryAmount(summary.realizedNetPnl, currency)}
          </strong>
          <span className="field-hint">Realized net P&amp;L</span>
        </div>

        <div className="summary-card report-kpi-card">
          <span className="report-kpi-label">Average R</span>
          <strong
            className={`report-kpi-value mono-cell decimal-wrap-cell ${rToneClass(summary.averageR)}`}
          >
            {formatRMultiple(summary.averageR)}
          </strong>
          <span className="field-hint">
            Total: {formatRMultiple(summary.totalR)} ·{" "}
            {summary.rCalculatedTradeCount} calc
            {summary.rUnknownTradeCount > 0
              ? ` · ${summary.rUnknownTradeCount} unknown`
              : ""}
          </span>
        </div>
      </div>

      <RealizedCurveChart
        curve={realizedCurve}
        currency={currency}
        sectionLabel={sectionLabel}
      />

      <GroupedPnlBarChart
        rows={groupRows}
        currency={currency}
        groupTitle={groupTitle}
        sectionLabel={sectionLabel}
      />

      {activeGrouping === "tag" && currencyReport.hasMultiTagOverlap && (
        <p className="field-hint">
          Note: Trades carrying multiple tags appear under each attached tag, so
          tag row counts can overlap.
        </p>
      )}

      {activeGrouping === "day" && currencyReport.hasMultiDayTradeOverlap && (
        <p className="field-hint">
          Note: Trades with partial exits across multiple UTC days attribute
          realized P&amp;L and costs to each exit&apos;s UTC day, so a multi-day
          trade appears on each day it realized results.
        </p>
      )}

      <div className="table-scroll">
        <table
          className="trades-table report-breakdown-table"
          aria-label={`${groupTitle} breakdown for ${sectionLabel} (${currency})`}
        >
          <thead>
            <tr>
              <th>{groupTitle}</th>
              <th className="num-col">Trades</th>
              <th className="num-col">Win Rate</th>
              <th className="num-col">Gross P&amp;L</th>
              <th className="num-col">Costs</th>
              <th className="num-col">Net P&amp;L</th>
              <th className="num-col">Avg R</th>
              <th className="num-col">Missing Costs</th>
            </tr>
          </thead>
          <tbody>
            {groupRows.map((row) => (
              <tr key={row.key}>
                <td>
                  <div className="report-group-cell">
                    <strong>{row.label}</strong>
                    {row.badge && (
                      <span className={`pill ${row.badgeClass ?? "pill-muted"}`}>
                        {row.badge}
                      </span>
                    )}
                  </div>
                  {row.sublabel && (
                    <div className="cell-subline">{row.sublabel}</div>
                  )}
                </td>
                <td className="num-col mono-cell">
                  {row.metrics.tradeCount}
                  <div className="cell-subline">
                    {row.metrics.closedTradeCount === 0 &&
                    row.metrics.openTradeCount === 0 &&
                    row.metrics.tradeCount > 0
                      ? "partial exit"
                      : `${row.metrics.closedTradeCount}C / ${row.metrics.openTradeCount}O`}
                  </div>
                </td>
                <td
                  className={`num-col mono-cell decimal-wrap-cell ${winRateToneClass(row.metrics.winRate)}`}
                >
                  {formatWinRate(row.metrics.winRate)}
                </td>
                <td
                  className={`num-col mono-cell ${pnlToneClass(row.metrics.realizedGrossPnl)}`}
                >
                  {row.metrics.realizedGrossPnl} {currency}
                </td>
                <td
                  className={`num-col mono-cell ${monetaryToneClass(row.metrics.realizedCost, false)}`}
                >
                  {formatMonetaryAmount(row.metrics.realizedCost, currency)}
                </td>
                <td
                  className={`num-col mono-cell ${monetaryToneClass(row.metrics.realizedNetPnl, true)}`}
                >
                  {formatMonetaryAmount(row.metrics.realizedNetPnl, currency)}
                </td>
                <td
                  className={`num-col mono-cell decimal-wrap-cell ${rToneClass(row.metrics.averageR)}`}
                >
                  {formatRMultiple(row.metrics.averageR)}
                </td>
                <td className="num-col mono-cell">
                  {row.metrics.missingCostTradeCount > 0 ? (
                    <span className="pill pill-warning-badge">
                      {row.metrics.missingCostTradeCount}
                    </span>
                  ) : (
                    <span className="muted-line">0</span>
                  )}
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      </div>
    </div>
  );
}

function ReportSectionBlock({
  section,
  activeGrouping,
}: {
  section: ReportSection;
  activeGrouping: ReportGroupingTab;
}) {
  const scopeBadgeClass =
    section.scope === "simulation"
      ? "pill-sim"
      : section.scope === "live"
        ? "pill-live"
        : "pill-combined";

  return (
    <div
      className="report-scope-block"
      role="region"
      aria-label={`Report section: ${section.label}`}
    >
      <div className="report-scope-header">
        <div className="detail-badges">
          <h3 className="report-scope-title">{section.label}</h3>
          <span className={`pill ${scopeBadgeClass}`}>
            {section.scope === "simulation"
              ? "Simulation"
              : section.scope === "live"
                ? "Live / Non-Sim"
                : "Combined"}
          </span>
          <span className="pill pill-muted">
            {section.tradeCount} trade(s)
          </span>
          <span className="pill pill-muted">
            Accounts: {section.accountIds.join(", ")}
          </span>
        </div>
      </div>

      <div className="currency-reports-stack">
        {section.currencies.map((currencyReport) => (
          <CurrencyReportPanel
            key={`${section.scope}:${currencyReport.currency}`}
            currencyReport={currencyReport}
            sectionLabel={section.label}
            activeGrouping={activeGrouping}
          />
        ))}
      </div>
    </div>
  );
}

export function ReportsSection({
  report,
  reportError,
  loading,
  separateSimulationAccounts,
  activeFilters,
  tags,
  onToggleSeparateSimulation,
  onRefresh,
}: ReportsSectionProps) {
  const [activeGrouping, setActiveGrouping] =
    useState<ReportGroupingTab>("instrument");

  const tagNameById = new Map<number, string>();
  for (const tag of tags) {
    tagNameById.set(tag.tagId, tag.name);
  }

  const filterBadges: string[] = [];
  if (activeFilters.accountId) {
    filterBadges.push(`Account: ${activeFilters.accountId}`);
  }
  if (activeFilters.instrument) {
    filterBadges.push(`Instrument: ${activeFilters.instrument}`);
  }
  if (activeFilters.status) {
    filterBadges.push(`Status: ${activeFilters.status}`);
  }
  if (activeFilters.dateFrom) {
    filterBadges.push(`From: ${activeFilters.dateFrom}`);
  }
  if (activeFilters.dateTo) {
    filterBadges.push(`To: ${activeFilters.dateTo}`);
  }
  if (activeFilters.tagIds.length > 0) {
    const labels = activeFilters.tagIds.map(
      (id) => tagNameById.get(id) ?? `#${id}`,
    );
    filterBadges.push(
      `Tags (${activeFilters.tagMatchMode}): ${labels.join(", ")}`,
    );
  }

  return (
    <section id="reports" aria-label="Reports" className="panel panel-section">
      <div className="section-header">
        <div>
          <h2>Reports</h2>
          <p className="muted-line">
            Aggregated trade performance calculated in Rust from the active
            trade log filters. Simulation accounts are separated by default, and
            currencies are never summed together without conversion.
          </p>
        </div>
        <div className="item-actions">
          <label className="checkbox-label">
            <input
              type="checkbox"
              aria-label="Separate simulation accounts"
              checked={separateSimulationAccounts}
              onChange={(event) =>
                onToggleSeparateSimulation(event.target.checked)
              }
              disabled={loading}
            />
            <span>Separate simulation accounts</span>
          </label>
          <button
            type="button"
            className="primary-button"
            onClick={onRefresh}
            disabled={loading}
          >
            {loading
              ? "Loading..."
              : report || reportError
                ? "Refresh Report"
                : "Load Report"}
          </button>
        </div>
      </div>

      <div
        className="report-filter-summary"
        aria-label="Active report filters"
      >
        <span className="muted-line">Active filters (shared with Trade Log):</span>
        {filterBadges.length === 0 ? (
          <span className="pill pill-muted">All stored trades</span>
        ) : (
          filterBadges.map((badge) => (
            <span key={badge} className="pill pill-account">
              {badge}
            </span>
          ))
        )}
      </div>

      {reportError && !report ? (
        <div role="status" className="panel panel-error">
          <strong>Report query failed:</strong> {reportError}. Adjust or clear
          the filters to calculate the report.
        </div>
      ) : loading && !report ? (
        <div role="status" className="report-empty-panel">
          <p className="empty-state">
            Calculating report for the active filters in Rust...
          </p>
        </div>
      ) : !report ? (
        <p className="empty-state">
          Load the report to view Rust-calculated summary metrics, realized
          result curves, and breakdowns by instrument, tag, account, and day.
        </p>
      ) : report.isEmpty ? (
        <div role="status" className="report-empty-panel">
          <p className="empty-state">
            No trades match the active filters. Import or record fills, or
            adjust filters to generate a report.
          </p>
        </div>
      ) : (
        <div className="reports-content">
          <div className="report-overview-bar">
            <span className="muted-line">
              Matched trades: <strong>{report.totalTradeCount}</strong>
              {report.separateSimulationAccounts
                ? ` (${report.liveTradeCount} live/non-sim, ${report.simulationTradeCount} simulation)`
                : " (live + simulation combined)"}
            </span>
            <div
              className="report-grouping-tabs"
              role="tablist"
              aria-label="Report grouping"
            >
              {GROUPING_TABS.map((tab) => {
                const isActive = activeGrouping === tab.id;
                return (
                  <button
                    key={tab.id}
                    type="button"
                    role="tab"
                    aria-selected={isActive}
                    className={`small-button${isActive ? " is-active-filter" : ""}`}
                    onClick={() => setActiveGrouping(tab.id)}
                  >
                    {tab.label}
                  </button>
                );
              })}
            </div>
          </div>

          {!report.separateSimulationAccounts &&
            report.simulationTradeCount > 0 && (
              <div role="status" className="panel panel-warning detail-callout">
                <strong>Combined account scope:</strong> Simulation accounts are
                currently combined with live accounts. Enable &ldquo;Separate
                simulation accounts&rdquo; to keep them separated.
              </div>
            )}

          {report.currencies.length > 1 && (
            <div role="status" className="report-info-callout">
              <strong>Separate currency reporting:</strong> Currencies (
              {report.currencies.join(", ")}) are reported separately and are
              never summed together without conversion.
            </div>
          )}

          {report.missingCostTradeCount > 0 && (
            <div role="status" className="panel panel-warning detail-callout">
              <strong>Missing costs reported:</strong>{" "}
              {report.missingCostTradeCount} of {report.totalTradeCount}{" "}
              filtered trade(s) have missing commission or fee values (
              {report.missingFeeTradeCount} missing fee). Affected totals show
              Unknown rather than assuming zero cost.
            </div>
          )}

          <div className="report-sections-stack">
            {report.sections.map((section) => (
              <ReportSectionBlock
                key={section.scope}
                section={section}
                activeGrouping={activeGrouping}
              />
            ))}
          </div>
        </div>
      )}
    </section>
  );
}
