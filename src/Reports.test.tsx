import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import App from "./App";
import {
  AccountRecord,
  CurrencyReport,
  IPC_API_VERSION,
  InstrumentRecord,
  RMultiple,
  ReportMetrics,
  ReportSection,
  TagRecord,
  TradeLogEntry,
  TradeLogQuery,
  TradeReport,
  TradeReportQuery,
  WinRate,
  formatWinRate,
} from "./ipc";

const invokeMock = vi.fn();

vi.mock("@tauri-apps/api/core", () => ({
  invoke: (...args: unknown[]) => invokeMock(...args),
}));

const SYNTHETIC_ACCOUNTS: AccountRecord[] = [
  {
    accountId: "LIVE-A",
    displayName: "Live Alpha",
    accountKind: "live",
    baseCurrency: "USD",
    broker: "Synthetic Broker",
    isArchived: false,
    notes: null,
    createdAtUtc: "2026-01-05T10:00:00Z",
    updatedAtUtc: "2026-01-05T10:00:00Z",
  },
  {
    accountId: "SIM-A",
    displayName: "Sim Alpha",
    accountKind: "sim",
    baseCurrency: "USD",
    broker: "Synthetic Broker",
    isArchived: false,
    notes: null,
    createdAtUtc: "2026-01-05T10:00:00Z",
    updatedAtUtc: "2026-01-05T10:00:00Z",
  },
  {
    accountId: "DEMO-EUR",
    displayName: "Demo Euro",
    accountKind: "demo",
    baseCurrency: "EUR",
    broker: "Synthetic Broker",
    isArchived: false,
    notes: null,
    createdAtUtc: "2026-01-05T10:00:00Z",
    updatedAtUtc: "2026-01-05T10:00:00Z",
  },
];

const SYNTHETIC_INSTRUMENTS: InstrumentRecord[] = [
  {
    symbol: "SYN-IDX-H6",
    rootSymbol: "SYN-IDX",
    name: "Synthetic Index March",
    assetClass: "future",
    currency: "USD",
    multiplier: "5",
    tickSize: "0.25",
    createdAtUtc: "2026-01-05T10:00:00Z",
    updatedAtUtc: "2026-01-05T10:00:00Z",
  },
  {
    symbol: "SYN-IDX-M6",
    rootSymbol: "SYN-IDX",
    name: "Synthetic Index June",
    assetClass: "future",
    currency: "USD",
    multiplier: "5",
    tickSize: "0.25",
    createdAtUtc: "2026-01-05T10:00:00Z",
    updatedAtUtc: "2026-01-05T10:00:00Z",
  },
  {
    symbol: "SYN-MET",
    rootSymbol: "SYN-MET",
    name: "Synthetic Metals",
    assetClass: "commodity",
    currency: "USD",
    multiplier: "10",
    tickSize: "0.1",
    createdAtUtc: "2026-01-05T10:00:00Z",
    updatedAtUtc: "2026-01-05T10:00:00Z",
  },
  {
    symbol: "SYN-EUR",
    rootSymbol: "SYN-EUR",
    name: "Synthetic Euro Future",
    assetClass: "future",
    currency: "EUR",
    multiplier: "10",
    tickSize: "0.5",
    createdAtUtc: "2026-01-05T10:00:00Z",
    updatedAtUtc: "2026-01-05T10:00:00Z",
  },
];

const SYNTHETIC_TAGS: TagRecord[] = [
  {
    tagId: 1,
    name: "Breakout",
    tradeCount: 2,
    createdAtUtc: "2026-01-05T10:00:00Z",
    updatedAtUtc: "2026-01-05T10:00:00Z",
  },
  {
    tagId: 2,
    name: "Morning",
    tradeCount: 2,
    createdAtUtc: "2026-01-05T10:00:00Z",
    updatedAtUtc: "2026-01-05T10:00:00Z",
  },
];

const TRADE_LIVE_1: TradeLogEntry = {
  tradeId: "LIVE-A:SYN-IDX-H6:1",
  accountId: "LIVE-A",
  contract: "SYN-IDX-H6",
  instrument: "SYN-IDX",
  currency: "USD",
  contractMultiplier: "5",
  side: "long",
  status: "closed",
  openedAt: "2026-01-05T14:30:00Z",
  closedAt: "2026-01-05T15:00:00Z",
  openingFillId: "L1-1",
  tradeIdentity: {
    accountId: "LIVE-A",
    contract: "SYN-IDX-H6",
    openingFillId: "L1-1",
    openingSide: "long",
    openingRole: "open",
    openingQuantity: "2",
    currency: "USD",
  },
  entryQuantity: "2",
  exitQuantity: "2",
  openQuantity: "0",
  maxQuantity: "2",
  averageEntryPrice: "100",
  openAverageEntryPrice: null,
  averageExitPrice: "110",
  entryNotional: "1000",
  exitNotional: "1100",
  realizedGrossPnl: "100",
  realizedCommission: { state: "known", value: "2" },
  realizedFee: { state: "known", value: "1" },
  realizedCost: { state: "known", value: "3" },
  realizedNetPnl: { state: "known", value: "97" },
  openCommission: { state: "known", value: "0" },
  openFee: { state: "known", value: "0" },
  openCost: { state: "known", value: "0" },
  initialRisk: "48.5",
  rMultiple: { state: "calculated", value: "2" },
  hasMissingFee: false,
  hasMissingCost: false,
  executionCount: 2,
  tags: [
    { tagId: 1, name: "Breakout" },
    { tagId: 2, name: "Morning" },
  ],
  hasNote: false,
};

const TRADE_LIVE_2: TradeLogEntry = {
  tradeId: "LIVE-A:SYN-IDX-M6:1",
  accountId: "LIVE-A",
  contract: "SYN-IDX-M6",
  instrument: "SYN-IDX",
  currency: "USD",
  contractMultiplier: "5",
  side: "short",
  status: "closed",
  openedAt: "2026-01-06T14:00:00Z",
  closedAt: "2026-01-06T14:30:00Z",
  openingFillId: "L2-1",
  tradeIdentity: {
    accountId: "LIVE-A",
    contract: "SYN-IDX-M6",
    openingFillId: "L2-1",
    openingSide: "short",
    openingRole: "open",
    openingQuantity: "1",
    currency: "USD",
  },
  entryQuantity: "1",
  exitQuantity: "1",
  openQuantity: "0",
  maxQuantity: "1",
  averageEntryPrice: "100",
  openAverageEntryPrice: null,
  averageExitPrice: "108",
  entryNotional: "500",
  exitNotional: "540",
  realizedGrossPnl: "-40",
  realizedCommission: { state: "known", value: "2" },
  realizedFee: { state: "known", value: "1" },
  realizedCost: { state: "known", value: "3" },
  realizedNetPnl: { state: "known", value: "-43" },
  openCommission: { state: "known", value: "0" },
  openFee: { state: "known", value: "0" },
  openCost: { state: "known", value: "0" },
  initialRisk: "43",
  rMultiple: { state: "calculated", value: "-1" },
  hasMissingFee: false,
  hasMissingCost: false,
  executionCount: 2,
  tags: [{ tagId: 1, name: "Breakout" }],
  hasNote: false,
};

const TRADE_SIM_MISSING_FEE: TradeLogEntry = {
  tradeId: "SIM-A:SYN-MET:1",
  accountId: "SIM-A",
  contract: "SYN-MET",
  instrument: "SYN-MET",
  currency: "USD",
  contractMultiplier: "10",
  side: "long",
  status: "closed",
  openedAt: "2026-01-06T16:00:00Z",
  closedAt: "2026-01-06T16:30:00Z",
  openingFillId: "S1-1",
  tradeIdentity: {
    accountId: "SIM-A",
    contract: "SYN-MET",
    openingFillId: "S1-1",
    openingSide: "long",
    openingRole: "open",
    openingQuantity: "2",
    currency: "USD",
  },
  entryQuantity: "2",
  exitQuantity: "2",
  openQuantity: "0",
  maxQuantity: "2",
  averageEntryPrice: "200",
  openAverageEntryPrice: null,
  averageExitPrice: "204",
  entryNotional: "4000",
  exitNotional: "4080",
  realizedGrossPnl: "80",
  realizedCommission: { state: "known", value: "4" },
  realizedFee: { state: "unknown" },
  realizedCost: { state: "unknown" },
  realizedNetPnl: { state: "unknown" },
  openCommission: { state: "known", value: "0" },
  openFee: { state: "known", value: "0" },
  openCost: { state: "known", value: "0" },
  initialRisk: "40",
  rMultiple: { state: "unknown" },
  hasMissingFee: true,
  hasMissingCost: true,
  executionCount: 2,
  tags: [{ tagId: 2, name: "Morning" }],
  hasNote: false,
};

const TRADE_DEMO_EUR: TradeLogEntry = {
  tradeId: "DEMO-EUR:SYN-EUR:1",
  accountId: "DEMO-EUR",
  contract: "SYN-EUR",
  instrument: "SYN-EUR",
  currency: "EUR",
  contractMultiplier: "10",
  side: "long",
  status: "closed",
  openedAt: "2026-01-07T09:00:00Z",
  closedAt: "2026-01-07T09:45:00Z",
  openingFillId: "E1-1",
  tradeIdentity: {
    accountId: "DEMO-EUR",
    contract: "SYN-EUR",
    openingFillId: "E1-1",
    openingSide: "long",
    openingRole: "open",
    openingQuantity: "1",
    currency: "EUR",
  },
  entryQuantity: "1",
  exitQuantity: "1",
  openQuantity: "0",
  maxQuantity: "1",
  averageEntryPrice: "300",
  openAverageEntryPrice: null,
  averageExitPrice: "306",
  entryNotional: "3000",
  exitNotional: "3060",
  realizedGrossPnl: "60",
  realizedCommission: { state: "known", value: "1.5" },
  realizedFee: { state: "known", value: "0.5" },
  realizedCost: { state: "known", value: "2" },
  realizedNetPnl: { state: "known", value: "58" },
  openCommission: { state: "known", value: "0" },
  openFee: { state: "known", value: "0" },
  openCost: { state: "known", value: "0" },
  initialRisk: "29",
  rMultiple: { state: "calculated", value: "2" },
  hasMissingFee: false,
  hasMissingCost: false,
  executionCount: 2,
  tags: [],
  hasNote: false,
};

const ALL_SYNTHETIC_TRADES: TradeLogEntry[] = [
  TRADE_LIVE_1,
  TRADE_LIVE_2,
  TRADE_SIM_MISSING_FEE,
  TRADE_DEMO_EUR,
];

/**
 * Pure test-oracle simulating the Rust backend for our synthetic fixture so
 * UI tests can verify that the Reports UI displays Rust-provided values
 * verbatim and matches the Trade Log UI under every shared filter.
 */
function filterSyntheticTrades(
  query: Pick<
    TradeLogQuery,
    | "accountId"
    | "instrument"
    | "status"
    | "dateFrom"
    | "dateTo"
    | "tagIds"
    | "tagMatchMode"
  >,
): TradeLogEntry[] {
  return ALL_SYNTHETIC_TRADES.filter((entry) => {
    if (query.accountId && entry.accountId !== query.accountId) {
      return false;
    }
    if (
      query.instrument &&
      entry.contract !== query.instrument &&
      entry.instrument !== query.instrument
    ) {
      return false;
    }
    if (query.status && entry.status !== query.status) {
      return false;
    }
    const day = entry.openedAt.slice(0, 10);
    if (query.dateFrom && day < query.dateFrom) {
      return false;
    }
    if (query.dateTo && day > query.dateTo) {
      return false;
    }
    const reqTagIds = query.tagIds ?? [];
    if (reqTagIds.length > 0) {
      const entryTagIds = new Set((entry.tags ?? []).map((t) => t.tagId));
      const mode = query.tagMatchMode ?? "all";
      const ok =
        mode === "all"
          ? reqTagIds.every((id) => entryTagIds.has(id))
          : reqTagIds.some((id) => entryTagIds.has(id));
      if (!ok) {
        return false;
      }
    }
    return true;
  });
}

function buildMetricsFromFixtures(entries: TradeLogEntry[]): ReportMetrics {
  let closed = 0;
  let open = 0;
  let wins = 0;
  let losses = 0;
  let be = 0;
  let unknownOutcomes = 0;
  let grossTotal = 0;
  let commTotal: number | null = 0;
  let feeTotal: number | null = 0;
  let costTotal: number | null = 0;
  let netTotal: number | null = 0;
  let rCalc = 0;
  let rUnknown = 0;
  let rNotCalc = 0;
  let rSum = 0;
  let missingCost = 0;
  let missingFee = 0;
  let missingRealized = 0;

  for (const t of entries) {
    if (t.status === "closed") {
      closed += 1;
      if (t.realizedNetPnl.state === "unknown") {
        unknownOutcomes += 1;
      } else {
        const net = Number(t.realizedNetPnl.value);
        if (net > 0) wins += 1;
        else if (net < 0) losses += 1;
        else be += 1;
      }
    } else {
      open += 1;
    }
    grossTotal += Number(t.realizedGrossPnl);
    commTotal =
      commTotal !== null && t.realizedCommission.state === "known"
        ? commTotal + Number(t.realizedCommission.value)
        : null;
    feeTotal =
      feeTotal !== null && t.realizedFee.state === "known"
        ? feeTotal + Number(t.realizedFee.value)
        : null;
    costTotal =
      costTotal !== null && t.realizedCost.state === "known"
        ? costTotal + Number(t.realizedCost.value)
        : null;
    netTotal =
      netTotal !== null && t.realizedNetPnl.state === "known"
        ? netTotal + Number(t.realizedNetPnl.value)
        : null;

    if (t.rMultiple.state === "calculated") {
      rCalc += 1;
      rSum += Number(t.rMultiple.value);
    } else if (t.rMultiple.state === "unknown") {
      rUnknown += 1;
    } else {
      rNotCalc += 1;
    }

    if (t.hasMissingCost) missingCost += 1;
    if (t.hasMissingFee) missingFee += 1;
    if (t.realizedCost.state === "unknown") missingRealized += 1;
  }

  const winRate: WinRate =
    closed === 0
      ? { state: "notCalculable" }
      : unknownOutcomes > 0
        ? { state: "unknown" }
        : { state: "calculated", value: String((wins * 100) / closed) };

  const totalR: RMultiple =
    rUnknown > 0
      ? { state: "unknown" }
      : rCalc === 0
        ? { state: "notCalculable" }
        : { state: "calculated", value: String(rSum) };

  const averageR: RMultiple =
    rUnknown > 0
      ? { state: "unknown" }
      : rCalc === 0
        ? { state: "notCalculable" }
        : { state: "calculated", value: String(rSum / rCalc) };

  return {
    tradeCount: entries.length,
    closedTradeCount: closed,
    openTradeCount: open,
    winningTradeCount: wins,
    losingTradeCount: losses,
    breakevenTradeCount: be,
    unknownOutcomeTradeCount: unknownOutcomes,
    winRate,
    realizedGrossPnl: String(grossTotal),
    realizedCommission:
      commTotal === null
        ? { state: "unknown" }
        : { state: "known", value: String(commTotal) },
    realizedFee:
      feeTotal === null
        ? { state: "unknown" }
        : { state: "known", value: String(feeTotal) },
    realizedCost:
      costTotal === null
        ? { state: "unknown" }
        : { state: "known", value: String(costTotal) },
    realizedNetPnl:
      netTotal === null
        ? { state: "unknown" }
        : { state: "known", value: String(netTotal) },
    openCommission: { state: "known", value: "0" },
    openFee: { state: "known", value: "0" },
    openCost: { state: "known", value: "0" },
    rCalculatedTradeCount: rCalc,
    rUnknownTradeCount: rUnknown,
    rNotCalculableTradeCount: rNotCalc,
    totalR,
    averageR,
    missingCostTradeCount: missingCost,
    missingFeeTradeCount: missingFee,
    missingRealizedCostTradeCount: missingRealized,
    missingOpenCostTradeCount: 0,
  };
}

function buildCurrencyReportFromFixtures(
  currency: string,
  entries: TradeLogEntry[],
): CurrencyReport {
  const summary = buildMetricsFromFixtures(entries);
  const sorted = [...entries].sort((a, b) =>
    (a.closedAt ?? a.openedAt).localeCompare(b.closedAt ?? b.openedAt),
  );

  let cumGross = 0;
  let cumCost: number | null = 0;
  let cumNet: number | null = 0;
  let minVal = 0;
  let maxVal = 0;
  let hasUnknownNetSegment = false;

  const rawPts = sorted.map((t, idx) => {
    cumGross += Number(t.realizedGrossPnl);
    cumCost =
      cumCost !== null && t.realizedCost.state === "known"
        ? cumCost + Number(t.realizedCost.value)
        : null;
    cumNet =
      cumNet !== null && t.realizedNetPnl.state === "known"
        ? cumNet + Number(t.realizedNetPnl.value)
        : null;
    minVal = Math.min(minVal, cumGross);
    maxVal = Math.max(maxVal, cumGross);
    if (cumNet !== null) {
      minVal = Math.min(minVal, cumNet);
      maxVal = Math.max(maxVal, cumNet);
    } else {
      hasUnknownNetSegment = true;
    }
    return {
      trade: t,
      pointIndex: idx + 1,
      cumGross,
      cumCost,
      cumNet,
    };
  });

  const span = maxVal - minVal;
  const scaleY = (v: number) =>
    span === 0 ? 500 : Math.round(((maxVal - v) / span) * 1000);

  const byInstrumentMap = new Map<string, TradeLogEntry[]>();
  const byTagMap = new Map<string, { tagId: number | null; name: string; isUntagged: boolean; items: TradeLogEntry[] }>();
  const byAccountMap = new Map<string, TradeLogEntry[]>();
  const byDayMap = new Map<string, TradeLogEntry[]>();
  let hasMultiTagOverlap = false;

  for (const t of entries) {
    byInstrumentMap.set(t.instrument, [...(byInstrumentMap.get(t.instrument) ?? []), t]);
    byAccountMap.set(t.accountId, [...(byAccountMap.get(t.accountId) ?? []), t]);
    const day = (t.closedAt ?? t.openedAt).slice(0, 10);
    byDayMap.set(day, [...(byDayMap.get(day) ?? []), t]);

    const tags = t.tags ?? [];
    if (tags.length > 1) hasMultiTagOverlap = true;
    if (tags.length === 0) {
      const existing = byTagMap.get("untagged");
      byTagMap.set("untagged", {
        tagId: null,
        name: "Untagged",
        isUntagged: true,
        items: [...(existing?.items ?? []), t],
      });
    } else {
      for (const tg of tags) {
        const key = String(tg.tagId);
        const existing = byTagMap.get(key);
        byTagMap.set(key, {
          tagId: tg.tagId,
          name: tg.name,
          isUntagged: false,
          items: [...(existing?.items ?? []), t],
        });
      }
    }
  }

  const accById = new Map(SYNTHETIC_ACCOUNTS.map((a) => [a.accountId, a]));

  return {
    currency,
    summary,
    realizedCurve: {
      points: rawPts.map((pt) => ({
        pointIndex: pt.pointIndex,
        tradeId: pt.trade.tradeId,
        accountId: pt.trade.accountId,
        contract: pt.trade.contract,
        instrument: pt.trade.instrument,
        timestampUtc: pt.trade.closedAt ?? pt.trade.openedAt,
        dayUtc: (pt.trade.closedAt ?? pt.trade.openedAt).slice(0, 10),
        tradeRealizedGrossPnl: pt.trade.realizedGrossPnl,
        tradeRealizedCost: pt.trade.realizedCost,
        tradeRealizedNetPnl: pt.trade.realizedNetPnl,
        cumulativeRealizedGrossPnl: String(pt.cumGross),
        cumulativeRealizedCost:
          pt.cumCost === null
            ? { state: "unknown" }
            : { state: "known", value: String(pt.cumCost) },
        cumulativeRealizedNetPnl:
          pt.cumNet === null
            ? { state: "unknown" }
            : { state: "known", value: String(pt.cumNet) },
        hasMissingCost: pt.trade.hasMissingCost,
        xPermille: Math.round((pt.pointIndex / rawPts.length) * 1000),
        grossYPermille: scaleY(pt.cumGross),
        netYPermille: pt.cumNet === null ? null : scaleY(pt.cumNet),
      })),
      minValue: String(minVal),
      maxValue: String(maxVal),
      zeroYPermille: scaleY(0),
      hasUnknownNetSegment,
    },
    byInstrument: Array.from(byInstrumentMap.entries())
      .sort(([a], [b]) => a.localeCompare(b))
      .map(([instrument, items]) => {
        const metrics = buildMetricsFromFixtures(items);
        return {
          instrument,
          contracts: Array.from(new Set(items.map((i) => i.contract))).sort(),
          metrics,
          chart: {
            grossMagnitudePermille: 1000,
            netMagnitudePermille:
              metrics.realizedNetPnl.state === "known" ? 1000 : null,
          },
        };
      }),
    byTag: Array.from(byTagMap.values())
      .sort((a, b) => {
        if (a.isUntagged !== b.isUntagged) return a.isUntagged ? 1 : -1;
        return a.name.toLowerCase().localeCompare(b.name.toLowerCase());
      })
      .map((entry) => {
        const metrics = buildMetricsFromFixtures(entry.items);
        return {
          tagId: entry.tagId,
          tagName: entry.name,
          isUntagged: entry.isUntagged,
          metrics,
          chart: {
            grossMagnitudePermille: 1000,
            netMagnitudePermille:
              metrics.realizedNetPnl.state === "known" ? 1000 : null,
          },
        };
      }),
    byAccount: Array.from(byAccountMap.entries())
      .sort(([a], [b]) => a.localeCompare(b))
      .map(([accountId, items]) => {
        const acc = accById.get(accountId)!;
        const metrics = buildMetricsFromFixtures(items);
        const isSim =
          acc.accountKind === "sim" ||
          acc.accountKind === "demo" ||
          acc.accountKind === "paper";
        return {
          accountId,
          displayName: acc.displayName,
          accountKind: acc.accountKind,
          isSimulation: isSim,
          metrics,
          chart: {
            grossMagnitudePermille: 1000,
            netMagnitudePermille:
              metrics.realizedNetPnl.state === "known" ? 1000 : null,
          },
        };
      }),
    byDay: Array.from(byDayMap.entries())
      .sort(([a], [b]) => a.localeCompare(b))
      .map(([dayUtc, items]) => {
        const metrics = buildMetricsFromFixtures(items);
        return {
          dayUtc,
          metrics,
          chart: {
            grossMagnitudePermille: 1000,
            netMagnitudePermille:
              metrics.realizedNetPnl.state === "known" ? 1000 : null,
          },
        };
      }),
    hasMultiTagOverlap,
  };
}

function buildReportFromFixtures(query: TradeReportQuery): TradeReport {
  const separate = query.separateSimulationAccounts ?? true;
  const matched = filterSyntheticTrades(query);
  if (matched.length === 0) {
    return {
      separateSimulationAccounts: separate,
      isEmpty: true,
      totalTradeCount: 0,
      liveTradeCount: 0,
      simulationTradeCount: 0,
      missingCostTradeCount: 0,
      missingFeeTradeCount: 0,
      currencies: [],
      sections: [],
    };
  }

  const accById = new Map(SYNTHETIC_ACCOUNTS.map((a) => [a.accountId, a]));
  const isSimEntry = (t: TradeLogEntry) => {
    const kind = accById.get(t.accountId)?.accountKind;
    return kind === "sim" || kind === "demo" || kind === "paper";
  };

  const liveEntries = matched.filter((t) => !isSimEntry(t));
  const simEntries = matched.filter((t) => isSimEntry(t));

  const makeSection = (
    scope: ReportSection["scope"],
    label: string,
    isSimulation: boolean,
    items: TradeLogEntry[],
  ): ReportSection => {
    const byCur = new Map<string, TradeLogEntry[]>();
    for (const item of items) {
      byCur.set(item.currency, [...(byCur.get(item.currency) ?? []), item]);
    }
    return {
      scope,
      label,
      isSimulation,
      tradeCount: items.length,
      missingCostTradeCount: items.filter((i) => i.hasMissingCost).length,
      missingFeeTradeCount: items.filter((i) => i.hasMissingFee).length,
      accountIds: Array.from(new Set(items.map((i) => i.accountId))).sort(),
      currencies: Array.from(byCur.entries())
        .sort(([a], [b]) => a.localeCompare(b))
        .map(([cur, curItems]) => buildCurrencyReportFromFixtures(cur, curItems)),
    };
  };

  const sections: ReportSection[] = [];
  if (separate) {
    if (liveEntries.length > 0) {
      sections.push(
        makeSection(
          "live",
          "Live / Non-Simulation Accounts",
          false,
          liveEntries,
        ),
      );
    }
    if (simEntries.length > 0) {
      sections.push(
        makeSection("simulation", "Simulation Accounts", true, simEntries),
      );
    }
  } else {
    sections.push(
      makeSection(
        "combined",
        "All Accounts (Live + Simulation Combined)",
        false,
        matched,
      ),
    );
  }

  return {
    separateSimulationAccounts: separate,
    isEmpty: false,
    totalTradeCount: matched.length,
    liveTradeCount: liveEntries.length,
    simulationTradeCount: simEntries.length,
    missingCostTradeCount: matched.filter((i) => i.hasMissingCost).length,
    missingFeeTradeCount: matched.filter((i) => i.hasMissingFee).length,
    currencies: Array.from(new Set(matched.map((i) => i.currency))).sort(),
    sections,
  };
}

function setupSyncedTauriMock(options?: {
  onTradeLogQuery?: (q: TradeLogQuery) => void;
  onReportQuery?: (q: TradeReportQuery) => void;
  customReportOverride?: (q: TradeReportQuery) => Promise<TradeReport>;
}) {
  invokeMock.mockImplementation(
    (cmd: string, args?: Record<string, unknown>) => {
      if (cmd === "v1_get_journal_info") {
        return Promise.resolve({
          apiVersion: IPC_API_VERSION,
          schemaVersion: 4,
          data: {
            schemaVersion: 4,
            journalMode: "wal",
            foreignKeysEnabled: true,
            accountCount: SYNTHETIC_ACCOUNTS.length,
            instrumentCount: SYNTHETIC_INSTRUMENTS.length,
            fillCount: 8,
            tradeCount: ALL_SYNTHETIC_TRADES.length,
            openPositionCount: 0,
          },
        });
      }
      if (cmd === "v1_list_accounts") {
        return Promise.resolve({
          apiVersion: IPC_API_VERSION,
          schemaVersion: 4,
          data: SYNTHETIC_ACCOUNTS,
        });
      }
      if (cmd === "v1_list_instruments") {
        return Promise.resolve({
          apiVersion: IPC_API_VERSION,
          schemaVersion: 4,
          data: SYNTHETIC_INSTRUMENTS,
        });
      }
      if (cmd === "v1_list_import_mappings") {
        return Promise.resolve({
          apiVersion: IPC_API_VERSION,
          schemaVersion: 4,
          data: [],
        });
      }
      if (cmd === "v1_list_import_batches") {
        return Promise.resolve({
          apiVersion: IPC_API_VERSION,
          schemaVersion: 4,
          data: [],
        });
      }
      if (cmd === "v1_list_tags") {
        return Promise.resolve({
          apiVersion: IPC_API_VERSION,
          schemaVersion: 4,
          data: SYNTHETIC_TAGS,
        });
      }
      if (cmd === "v1_list_backups") {
        return Promise.resolve({
          apiVersion: IPC_API_VERSION,
          schemaVersion: 4,
          data: [],
        });
      }
      if (cmd === "v1_query_trades") {
        const q = (args?.query ?? {}) as TradeLogQuery;
        options?.onTradeLogQuery?.(q);
        const items = filterSyntheticTrades(q);
        return Promise.resolve({
          apiVersion: IPC_API_VERSION,
          schemaVersion: 4,
          data: {
            items,
            page: 1,
            pageSize: 25,
            totalItems: items.length,
            totalPages: items.length > 0 ? 1 : 0,
            hasPreviousPage: false,
            hasNextPage: false,
            accountIds: Array.from(new Set(items.map((i) => i.accountId))).sort(),
            instruments: Array.from(new Set(items.map((i) => i.contract))).sort(),
          },
        });
      }
      if (cmd === "v1_query_report") {
        const q = (args?.query ?? {}) as TradeReportQuery;
        options?.onReportQuery?.(q);
        if (options?.customReportOverride) {
          return options.customReportOverride(q).then((data) => ({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 4,
            data,
          }));
        }
        return Promise.resolve({
          apiVersion: IPC_API_VERSION,
          schemaVersion: 4,
          data: buildReportFromFixtures(q),
        });
      }
      return Promise.reject(new Error(`unexpected command ${cmd}`));
    },
  );
}

describe("Phase 13 Reports UI, Trade Log Parity, and Charts", () => {
  beforeEach(() => {
    invokeMock.mockReset();
    delete (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__;
  });

  afterEach(() => {
    delete (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__;
  });

  it("formats WinRate states without client-side arithmetic", () => {
    expect(formatWinRate({ state: "calculated", value: "62.5" })).toBe("62.5%");
    expect(formatWinRate({ state: "unknown" })).toBe("Unknown");
    expect(formatWinRate({ state: "notCalculable" })).toBe("Not calculable");
  });

  it("keeps Report totals matched with Trade Log totals under the exact same filters, separates simulation accounts by default, and keeps currencies separate", async () => {
    (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__ = {};
    const tradeLogCalls: TradeLogQuery[] = [];
    const reportCalls: TradeReportQuery[] = [];

    setupSyncedTauriMock({
      onTradeLogQuery: (q) => tradeLogCalls.push(q),
      onReportQuery: (q) => reportCalls.push(q),
    });

    render(<App />);

    const tradeLogTable = await screen.findByRole("table", {
      name: "Stored trades",
    });
    const reportsRegion = screen.getByRole("region", { name: "Reports" });

    // Wait for initial separated report to finish loading
    await within(reportsRegion).findByRole("region", {
      name: "Report section: Live / Non-Simulation Accounts",
    });

    // 1. Unfiltered parity: Trade Log shows 4 trades; Report shows 4 matched trades
    //    split cleanly into Live (2 USD) and Simulation (1 USD missing fee + 1 EUR)
    const initialLogRows = within(tradeLogTable).getAllByRole("row").slice(1);
    expect(initialLogRows).toHaveLength(4);
    expect(reportsRegion).toHaveTextContent(
      "Matched trades: 4 (2 live/non-sim, 2 simulation)",
    );

    // Separate simulation accounts is enabled by default
    const separateCheckbox = within(reportsRegion).getByLabelText(
      "Separate simulation accounts",
    ) as HTMLInputElement;
    expect(separateCheckbox.checked).toBe(true);

    // Multi-currency notice and missing-cost notice are both prominently shown
    expect(reportsRegion).toHaveTextContent(
      "Currencies (EUR, USD) are reported separately and are never summed together without conversion.",
    );
    expect(reportsRegion).toHaveTextContent(
      "Missing costs reported: 1 of 4 filtered trade(s)",
    );

    // Verify Live USD totals match LIVE-A Trade Log rows (100 + -40 = 60 gross, 3 + 3 = 6 cost, 97 + -43 = 54 net)
    const liveUsdPanel = within(reportsRegion).getByRole("region", {
      name: "Currency report: Live / Non-Simulation Accounts USD",
    });
    expect(liveUsdPanel).toHaveTextContent("60 USD");
    expect(liveUsdPanel).toHaveTextContent("6 USD");
    expect(liveUsdPanel).toHaveTextContent("54 USD");
    expect(liveUsdPanel).toHaveTextContent("50%");
    expect(liveUsdPanel).toHaveTextContent("0.5R");

    // Verify Simulation USD (missing fee) and EUR are reported in separate currency panels
    const simUsdPanel = within(reportsRegion).getByRole("region", {
      name: "Currency report: Simulation Accounts USD",
    });
    expect(simUsdPanel).toHaveTextContent("80 USD");
    expect(simUsdPanel).toHaveTextContent("Missing costs in USD:");
    expect(simUsdPanel).toHaveTextContent("Unknown");

    const simEurPanel = within(reportsRegion).getByRole("region", {
      name: "Currency report: Simulation Accounts EUR",
    });
    expect(simEurPanel).toHaveTextContent("60 EUR");
    expect(simEurPanel).toHaveTextContent("2 EUR");
    expect(simEurPanel).toHaveTextContent("58 EUR");

    // 2. Apply account filter ("LIVE-A") in Trade Log -> both Trade Log & Reports receive identical filter
    fireEvent.change(screen.getByLabelText("Filter by account"), {
      target: { value: "LIVE-A" },
    });

    await waitFor(() => {
      expect(within(tradeLogTable).getAllByRole("row").slice(1)).toHaveLength(
        2,
      );
      expect(reportsRegion).toHaveTextContent(
        "Matched trades: 2 (2 live/non-sim, 0 simulation)",
      );
    });

    // Verify exact filter parity between the latest Trade Log IPC call and Report IPC call
    const lastLogFilter = tradeLogCalls[tradeLogCalls.length - 1];
    const lastReportFilter = reportCalls[reportCalls.length - 1];
    expect(lastReportFilter).toEqual({
      accountId: lastLogFilter.accountId,
      instrument: lastLogFilter.instrument,
      status: lastLogFilter.status,
      dateFrom: lastLogFilter.dateFrom,
      dateTo: lastLogFilter.dateTo,
      separateSimulationAccounts: true,
    });
    expect(lastReportFilter.accountId).toBe("LIVE-A");

    // Compare Trade Log row values directly against rendered Report summary for LIVE-A!
    const liveRows = within(tradeLogTable).getAllByRole("row").slice(1);
    const liveGrossFromLog = liveRows.reduce(
      (sum, row) =>
        sum + Number(within(row).getAllByRole("cell")[10].textContent!.split(" ")[0]),
      0,
    );
    const liveCostFromLog = liveRows.reduce(
      (sum, row) =>
        sum + Number(within(row).getAllByRole("cell")[11].textContent!.split(" ")[0]),
      0,
    );
    const liveNetFromLog = liveRows.reduce(
      (sum, row) =>
        sum + Number(within(row).getAllByRole("cell")[12].textContent!.split(" ")[0]),
      0,
    );
    const filteredLiveUsd = within(reportsRegion).getByRole("region", {
      name: "Currency report: Live / Non-Simulation Accounts USD",
    });
    expect(filteredLiveUsd).toHaveTextContent(`${liveGrossFromLog} USD`);
    expect(filteredLiveUsd).toHaveTextContent(`${liveCostFromLog} USD`);
    expect(filteredLiveUsd).toHaveTextContent(`${liveNetFromLog} USD`);

    // 3. Clear Filters and filter by tag ("Morning") -> Trade Log (2 rows: LIVE-1 + SIM-1) matches Report (2 trades)
    fireEvent.click(screen.getByRole("button", { name: "Clear Filters" }));
    await waitFor(() => {
      expect(reportsRegion).toHaveTextContent("Matched trades: 4");
    });

    const tagFilterRegion = screen.getByRole("region", {
      name: "Filter by tags",
    });
    fireEvent.click(
      within(tagFilterRegion).getByRole("button", { name: "Morning" }),
    );
    await waitFor(() => {
      expect(within(tradeLogTable).getAllByRole("row").slice(1)).toHaveLength(
        2,
      );
      expect(reportsRegion).toHaveTextContent(
        "Matched trades: 2 (1 live/non-sim, 1 simulation)",
      );
    });
    expect(reportCalls[reportCalls.length - 1].tagIds).toEqual([2]);
    expect(
      within(reportsRegion).getByLabelText("Active report filters"),
    ).toHaveTextContent("Tags (all): Morning");

    // 4. Toggle "Separate simulation accounts" OFF -> combines Live + Sim in one section while still separating currencies
    fireEvent.click(screen.getByRole("button", { name: "Clear Filters" }));
    await waitFor(() => {
      expect(reportsRegion).toHaveTextContent("Matched trades: 4");
    });

    fireEvent.click(separateCheckbox);
    await waitFor(() => {
      expect(
        within(reportsRegion).getByRole("region", {
          name: "Report section: All Accounts (Live + Simulation Combined)",
        }),
      ).toBeInTheDocument();
    });
    expect(reportCalls[reportCalls.length - 1].separateSimulationAccounts).toBe(
      false,
    );
    expect(reportsRegion).toHaveTextContent(
      "Simulation accounts are currently combined with live accounts.",
    );
    // Still separates EUR and USD even when simulation accounts are combined!
    expect(
      within(reportsRegion).getByRole("region", {
        name: "Currency report: All Accounts (Live + Simulation Combined) EUR",
      }),
    ).toBeInTheDocument();
    expect(
      within(reportsRegion).getByRole("region", {
        name: "Currency report: All Accounts (Live + Simulation Combined) USD",
      }),
    ).toHaveTextContent("140 USD");
  });

  it("renders all 4 grouping tabs (instrument, tag, account, day), SVG charts, and Rust values verbatim with zero inline styles", async () => {
    const sentinelReport = buildReportFromFixtures({
      separateSimulationAccounts: true,
    });
    // Inject high-precision repeating decimals from Rust to prove the UI displays
    // Rust strings verbatim without client-side rounding or parallel math.
    sentinelReport.sections[0].currencies[0].summary.winRate = {
      state: "calculated",
      value: "33.333333333333333333333333333",
    };
    sentinelReport.sections[0].currencies[0].summary.averageR = {
      state: "calculated",
      value: "0.3333333333333333333333333333",
    };

    setupSyncedTauriMock({
      customReportOverride: async () => sentinelReport,
    });

    render(<App />);
    const reportsRegion = screen.getByRole("region", { name: "Reports" });
    fireEvent.click(
      within(reportsRegion).getByRole("button", { name: "Load Report" }),
    );

    const liveUsdPanel = await within(reportsRegion).findByRole("region", {
      name: "Currency report: Live / Non-Simulation Accounts USD",
    });

    // Verbatim Rust decimal strings (no rounding/recalculation in JS)
    expect(liveUsdPanel).toHaveTextContent("33.333333333333333333333333333%");
    expect(liveUsdPanel).toHaveTextContent("0.3333333333333333333333333333R");

    // Realized result curve SVG chart is rendered
    expect(
      within(liveUsdPanel).getByRole("img", {
        name: "Realized result curve for Live / Non-Simulation Accounts (USD)",
      }),
    ).toBeInTheDocument();

    // 1. Instrument grouping (default tab)
    expect(
      within(liveUsdPanel).getByRole("table", {
        name: "Instrument breakdown for Live / Non-Simulation Accounts (USD)",
      }),
    ).toHaveTextContent("SYN-IDX");
    expect(liveUsdPanel).toHaveTextContent("SYN-IDX-H6, SYN-IDX-M6");

    // 2. Tag grouping (with multi-tag overlap note)
    fireEvent.click(within(reportsRegion).getByRole("tab", { name: "By Tag" }));
    expect(
      within(liveUsdPanel).getByRole("table", {
        name: "Tag breakdown for Live / Non-Simulation Accounts (USD)",
      }),
    ).toHaveTextContent("Breakout");
    expect(liveUsdPanel).toHaveTextContent("Morning");
    expect(liveUsdPanel).toHaveTextContent(
      "Trades carrying multiple tags appear under each attached tag",
    );

    // 3. Account grouping
    fireEvent.click(
      within(reportsRegion).getByRole("tab", { name: "By Account" }),
    );
    expect(
      within(liveUsdPanel).getByRole("table", {
        name: "Account breakdown for Live / Non-Simulation Accounts (USD)",
      }),
    ).toHaveTextContent("LIVE-A");
    expect(liveUsdPanel).toHaveTextContent("Live Alpha");

    // 4. Day grouping
    fireEvent.click(within(reportsRegion).getByRole("tab", { name: "By Day" }));
    const dayTable = within(liveUsdPanel).getByRole("table", {
      name: "UTC Day breakdown for Live / Non-Simulation Accounts (USD)",
    });
    expect(dayTable).toHaveTextContent("2026-01-05");
    expect(dayTable).toHaveTextContent("2026-01-06");
    expect(
      within(liveUsdPanel).getByRole("img", {
        name: "UTC Day realized P&L chart for Live / Non-Simulation Accounts (USD)",
      }),
    ).toBeInTheDocument();

    // Strict CSP compliance: zero inline style attributes anywhere in #reports
    expect(reportsRegion.querySelectorAll("[style]").length).toBe(0);
  });

  it("shows a clean empty state on empty datasets and displays structured IPC errors on rejected filters", async () => {
    let shouldFail = false;
    setupSyncedTauriMock({
      customReportOverride: async (q) => {
        if (shouldFail) {
          throw {
            apiVersion: IPC_API_VERSION,
            code: "VALIDATION_ERROR",
            message: "date_from must not be after date_to",
          };
        }
        return {
          separateSimulationAccounts: q.separateSimulationAccounts ?? true,
          isEmpty: true,
          totalTradeCount: 0,
          liveTradeCount: 0,
          simulationTradeCount: 0,
          missingCostTradeCount: 0,
          missingFeeTradeCount: 0,
          currencies: [],
          sections: [],
        };
      },
    });

    render(<App />);
    const reportsRegion = screen.getByRole("region", { name: "Reports" });
    fireEvent.click(
      within(reportsRegion).getByRole("button", { name: "Load Report" }),
    );

    expect(
      await within(reportsRegion).findByText(
        "No trades match the active filters. Import or record fills, or adjust filters to generate a report.",
      ),
    ).toBeInTheDocument();

    // Trigger structured IPC error and ensure stale report content is cleared
    shouldFail = true;
    fireEvent.click(
      within(reportsRegion).getByRole("button", { name: "Refresh Report" }),
    );

    expect(
      await within(reportsRegion).findByText(
        /\[VALIDATION_ERROR\] date_from must not be after date_to/,
      ),
    ).toBeInTheDocument();
  });

  it("discards stale out-of-order report responses when filters change rapidly", async () => {
    let resolveSlow!: (val: TradeReport) => void;
    let callCount = 0;

    setupSyncedTauriMock({
      customReportOverride: (q) => {
        callCount += 1;
        if (callCount === 1) {
          return new Promise<TradeReport>((resolve) => {
            resolveSlow = resolve;
          });
        }
        return Promise.resolve(buildReportFromFixtures(q));
      },
    });

    render(<App />);
    const reportsRegion = screen.getByRole("region", { name: "Reports" });

    // Start slow initial load (unfiltered, 4 trades)
    fireEvent.click(
      within(reportsRegion).getByRole("button", { name: "Load Report" }),
    );
    await waitFor(() => {
      expect(callCount).toBe(1);
    });

    // While request #1 is still in flight, narrow the date filter to 2026-01-07 (DEMO-EUR only)
    fireEvent.change(screen.getByLabelText("Filter from date (UTC)"), {
      target: { value: "2026-01-07" },
    });

    await within(reportsRegion).findByRole("region", {
      name: "Currency report: Simulation Accounts EUR",
    });

    // Now resolve the stale slow response (which has LIVE-A USD); UI must keep DEMO-EUR!
    resolveSlow(
      buildReportFromFixtures({
        separateSimulationAccounts: true,
      }),
    );

    await waitFor(() => {
      expect(
        within(reportsRegion).getByRole("region", {
          name: "Currency report: Simulation Accounts EUR",
        }),
      ).toBeInTheDocument();
    });
    expect(
      within(reportsRegion).queryByRole("region", {
        name: "Currency report: Live / Non-Simulation Accounts USD",
      }),
    ).not.toBeInTheDocument();
    expect(reportsRegion).toHaveTextContent(
      "Matched trades: 1 (0 live/non-sim, 1 simulation)",
    );
  });

  it("does not allow delayed startup metadata loading to overwrite active filters with unfiltered results", async () => {
    (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__ = {};
    let resolveStartupInfo!: () => void;
    const tradeLogQueries: TradeLogQuery[] = [];
    const reportQueries: TradeReportQuery[] = [];

    invokeMock.mockImplementation(
      (cmd: string, args?: Record<string, unknown>) => {
        if (cmd === "v1_get_journal_info") {
          return new Promise((resolve) => {
            resolveStartupInfo = () =>
              resolve({
                apiVersion: IPC_API_VERSION,
                schemaVersion: 4,
                data: {
                  schemaVersion: 4,
                  journalMode: "wal",
                  foreignKeysEnabled: true,
                  accountCount: SYNTHETIC_ACCOUNTS.length,
                  instrumentCount: SYNTHETIC_INSTRUMENTS.length,
                  fillCount: 8,
                  tradeCount: ALL_SYNTHETIC_TRADES.length,
                  openPositionCount: 0,
                },
              });
          });
        }
        if (cmd === "v1_list_accounts") {
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 4,
            data: SYNTHETIC_ACCOUNTS,
          });
        }
        if (cmd === "v1_list_instruments") {
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 4,
            data: SYNTHETIC_INSTRUMENTS,
          });
        }
        if (cmd === "v1_list_import_mappings") {
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 4,
            data: [],
          });
        }
        if (cmd === "v1_list_import_batches") {
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 4,
            data: [],
          });
        }
        if (cmd === "v1_list_tags") {
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 4,
            data: SYNTHETIC_TAGS,
          });
        }
        if (cmd === "v1_list_backups") {
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 4,
            data: [],
          });
        }
        if (cmd === "v1_query_trades") {
          const q = (args?.query ?? {}) as TradeLogQuery;
          tradeLogQueries.push(q);
          const items = filterSyntheticTrades(q);
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 4,
            data: {
              items,
              page: 1,
              pageSize: 25,
              totalItems: items.length,
              totalPages: items.length > 0 ? 1 : 0,
              hasPreviousPage: false,
              hasNextPage: false,
              accountIds: Array.from(new Set(items.map((i) => i.accountId))).sort(),
              instruments: Array.from(new Set(items.map((i) => i.contract))).sort(),
            },
          });
        }
        if (cmd === "v1_query_report") {
          const q = (args?.query ?? {}) as TradeReportQuery;
          reportQueries.push(q);
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 4,
            data: buildReportFromFixtures(q),
          });
        }
        return Promise.reject(new Error(`unexpected command ${cmd}`));
      },
    );

    render(<App />);
    await waitFor(() => {
      expect(resolveStartupInfo).toBeDefined();
    });

    // Select From date = 2026-01-07 BEFORE startup metadata resolves (1 matching trade: DEMO-EUR)
    fireEvent.change(screen.getByLabelText("Filter from date (UTC)"), {
      target: { value: "2026-01-07" },
    });

    const tradeLogTable = await screen.findByRole("table", {
      name: "Stored trades",
    });
    expect(within(tradeLogTable).getAllByRole("row").slice(1)).toHaveLength(1);
    expect(tradeLogTable).toHaveTextContent("DEMO-EUR");

    // Now finish delayed startup metadata loading
    resolveStartupInfo();

    const reportsRegion = screen.getByRole("region", { name: "Reports" });
    await within(reportsRegion).findByRole("region", {
      name: "Currency report: Simulation Accounts EUR",
    });

    // Both Trade Log and Reports must remain filtered to 1 matching trade (never overwritten by 4 unfiltered trades)
    expect(within(tradeLogTable).getAllByRole("row").slice(1)).toHaveLength(1);
    expect(reportsRegion).toHaveTextContent(
      "Matched trades: 1 (0 live/non-sim, 1 simulation)",
    );
    expect(
      within(reportsRegion).queryByRole("region", {
        name: "Currency report: Live / Non-Simulation Accounts USD",
      }),
    ).not.toBeInTheDocument();
    expect(tradeLogQueries).toHaveLength(1);
    expect(tradeLogQueries[0].dateFrom).toBe("2026-01-07");
    expect(reportQueries).toHaveLength(1);
    expect(reportQueries[0].dateFrom).toBe("2026-01-07");
  });

  it("hides stale previous report results while a narrowed filter report request is still pending", async () => {
    let holdNextReport = false;
    let resolveDelayedReport: ((val: TradeReport) => void) | null = null;

    setupSyncedTauriMock({
      customReportOverride: (q) => {
        if (holdNextReport) {
          holdNextReport = false;
          return new Promise<TradeReport>((resolve) => {
            resolveDelayedReport = resolve;
          });
        }
        return Promise.resolve(buildReportFromFixtures(q));
      },
    });

    render(<App />);
    const reportsRegion = screen.getByRole("region", { name: "Reports" });

    // Load initial unfiltered report (4 trades)
    fireEvent.click(
      within(reportsRegion).getByRole("button", { name: "Load Report" }),
    );
    await within(reportsRegion).findByRole("region", {
      name: "Currency report: Live / Non-Simulation Accounts USD",
    });
    expect(reportsRegion).toHaveTextContent(
      "Matched trades: 4 (2 live/non-sim, 2 simulation)",
    );

    // Narrow filter to 2026-01-07 while delaying the new report response
    holdNextReport = true;
    fireEvent.change(screen.getByLabelText("Filter from date (UTC)"), {
      target: { value: "2026-01-07" },
    });

    await waitFor(() => {
      expect(resolveDelayedReport).not.toBeNull();
    });

    // While pending: new filter badge is shown, old 4-trade report is hidden, and loading message appears
    expect(
      within(reportsRegion).getByLabelText("Active report filters"),
    ).toHaveTextContent("From: 2026-01-07");
    expect(reportsRegion).toHaveTextContent(
      "Calculating report for the active filters in Rust...",
    );
    expect(reportsRegion).not.toHaveTextContent("Matched trades: 4");
    expect(
      within(reportsRegion).queryByRole("region", {
        name: "Currency report: Live / Non-Simulation Accounts USD",
      }),
    ).not.toBeInTheDocument();

    // Once the filtered response arrives, the matching 1-trade report renders cleanly
    resolveDelayedReport!(
      buildReportFromFixtures({
        dateFrom: "2026-01-07",
        separateSimulationAccounts: true,
      }),
    );

    await within(reportsRegion).findByRole("region", {
      name: "Currency report: Simulation Accounts EUR",
    });
    expect(reportsRegion).toHaveTextContent(
      "Matched trades: 1 (0 live/non-sim, 1 simulation)",
    );
  });

  it("renders multi-day partial-exit daily results and multi-point realized curve verbatim from Rust", async () => {
    const multiDayReport: TradeReport = {
      separateSimulationAccounts: true,
      isEmpty: false,
      totalTradeCount: 1,
      liveTradeCount: 1,
      simulationTradeCount: 0,
      missingCostTradeCount: 0,
      missingFeeTradeCount: 0,
      currencies: ["USD"],
      sections: [
        {
          scope: "live",
          label: "Live / Non-Simulation Accounts",
          isSimulation: false,
          tradeCount: 1,
          missingCostTradeCount: 0,
          missingFeeTradeCount: 0,
          accountIds: ["LIVE-A"],
          currencies: [
            {
              currency: "USD",
              summary: {
                tradeCount: 1,
                closedTradeCount: 1,
                openTradeCount: 0,
                winningTradeCount: 1,
                losingTradeCount: 0,
                breakevenTradeCount: 0,
                unknownOutcomeTradeCount: 0,
                winRate: { state: "calculated", value: "100" },
                realizedGrossPnl: "25",
                realizedCommission: { state: "known", value: "4" },
                realizedFee: { state: "known", value: "2" },
                realizedCost: { state: "known", value: "6" },
                realizedNetPnl: { state: "known", value: "19" },
                openCommission: { state: "known", value: "0" },
                openFee: { state: "known", value: "0" },
                openCost: { state: "known", value: "0" },
                rCalculatedTradeCount: 1,
                rUnknownTradeCount: 0,
                rNotCalculableTradeCount: 0,
                totalR: { state: "calculated", value: "1" },
                averageR: { state: "calculated", value: "1" },
                missingCostTradeCount: 0,
                missingFeeTradeCount: 0,
                missingRealizedCostTradeCount: 0,
                missingOpenCostTradeCount: 0,
              },
              realizedCurve: {
                points: [
                  {
                    pointIndex: 1,
                    tradeId: "LIVE-A:SYN-IDX:1",
                    fillId: "SELL-1",
                    accountId: "LIVE-A",
                    contract: "SYN-IDX",
                    instrument: "SYN-IDX",
                    timestampUtc: "2026-01-05T15:30:00Z",
                    dayUtc: "2026-01-05",
                    tradeRealizedGrossPnl: "50",
                    tradeRealizedCost: { state: "known", value: "3" },
                    tradeRealizedNetPnl: { state: "known", value: "47" },
                    cumulativeRealizedGrossPnl: "50",
                    cumulativeRealizedCost: { state: "known", value: "3" },
                    cumulativeRealizedNetPnl: { state: "known", value: "47" },
                    hasMissingCost: false,
                    xPermille: 500,
                    grossYPermille: 0,
                    netYPermille: 60,
                  },
                  {
                    pointIndex: 2,
                    tradeId: "LIVE-A:SYN-IDX:1",
                    fillId: "SELL-2",
                    accountId: "LIVE-A",
                    contract: "SYN-IDX",
                    instrument: "SYN-IDX",
                    timestampUtc: "2026-01-06T14:30:00Z",
                    dayUtc: "2026-01-06",
                    tradeRealizedGrossPnl: "-25",
                    tradeRealizedCost: { state: "known", value: "3" },
                    tradeRealizedNetPnl: { state: "known", value: "-28" },
                    cumulativeRealizedGrossPnl: "25",
                    cumulativeRealizedCost: { state: "known", value: "6" },
                    cumulativeRealizedNetPnl: { state: "known", value: "19" },
                    hasMissingCost: false,
                    xPermille: 1000,
                    grossYPermille: 500,
                    netYPermille: 620,
                  },
                ],
                minValue: "0",
                maxValue: "50",
                zeroYPermille: 1000,
                hasUnknownNetSegment: false,
              },
              byInstrument: [],
              byTag: [],
              byAccount: [],
              byDay: [
                {
                  dayUtc: "2026-01-05",
                  metrics: {
                    tradeCount: 1,
                    closedTradeCount: 0,
                    openTradeCount: 0,
                    winningTradeCount: 0,
                    losingTradeCount: 0,
                    breakevenTradeCount: 0,
                    unknownOutcomeTradeCount: 0,
                    winRate: { state: "notCalculable" },
                    realizedGrossPnl: "50",
                    realizedCommission: { state: "known", value: "2" },
                    realizedFee: { state: "known", value: "1" },
                    realizedCost: { state: "known", value: "3" },
                    realizedNetPnl: { state: "known", value: "47" },
                    openCommission: { state: "known", value: "0" },
                    openFee: { state: "known", value: "0" },
                    openCost: { state: "known", value: "0" },
                    rCalculatedTradeCount: 0,
                    rUnknownTradeCount: 0,
                    rNotCalculableTradeCount: 0,
                    totalR: { state: "notCalculable" },
                    averageR: { state: "notCalculable" },
                    missingCostTradeCount: 0,
                    missingFeeTradeCount: 0,
                    missingRealizedCostTradeCount: 0,
                    missingOpenCostTradeCount: 0,
                  },
                  chart: {
                    grossMagnitudePermille: 1000,
                    netMagnitudePermille: 940,
                  },
                },
                {
                  dayUtc: "2026-01-06",
                  metrics: {
                    tradeCount: 1,
                    closedTradeCount: 1,
                    openTradeCount: 0,
                    winningTradeCount: 1,
                    losingTradeCount: 0,
                    breakevenTradeCount: 0,
                    unknownOutcomeTradeCount: 0,
                    winRate: { state: "calculated", value: "100" },
                    realizedGrossPnl: "-25",
                    realizedCommission: { state: "known", value: "2" },
                    realizedFee: { state: "known", value: "1" },
                    realizedCost: { state: "known", value: "3" },
                    realizedNetPnl: { state: "known", value: "-28" },
                    openCommission: { state: "known", value: "0" },
                    openFee: { state: "known", value: "0" },
                    openCost: { state: "known", value: "0" },
                    rCalculatedTradeCount: 1,
                    rUnknownTradeCount: 0,
                    rNotCalculableTradeCount: 0,
                    totalR: { state: "calculated", value: "1" },
                    averageR: { state: "calculated", value: "1" },
                    missingCostTradeCount: 0,
                    missingFeeTradeCount: 0,
                    missingRealizedCostTradeCount: 0,
                    missingOpenCostTradeCount: 0,
                  },
                  chart: {
                    grossMagnitudePermille: 500,
                    netMagnitudePermille: 560,
                  },
                },
              ],
              hasMultiTagOverlap: false,
              hasMultiDayTradeOverlap: true,
            },
          ],
        },
      ],
    };

    setupSyncedTauriMock({
      customReportOverride: async () => multiDayReport,
    });

    render(<App />);
    const reportsRegion = screen.getByRole("region", { name: "Reports" });
    fireEvent.click(
      within(reportsRegion).getByRole("button", { name: "Load Report" }),
    );
    const liveUsdPanel = await within(reportsRegion).findByRole("region", {
      name: "Currency report: Live / Non-Simulation Accounts USD",
    });

    expect(liveUsdPanel).toHaveTextContent("Points: 2");
    expect(liveUsdPanel).toHaveTextContent("Latest Cumulative Gross: 25 USD");

    fireEvent.click(within(reportsRegion).getByRole("tab", { name: "By Day" }));
    expect(liveUsdPanel).toHaveTextContent(
      "Trades with partial exits across multiple UTC days attribute realized P&L and costs to each exit's UTC day",
    );
    const dayTable = within(liveUsdPanel).getByRole("table", {
      name: "UTC Day breakdown for Live / Non-Simulation Accounts (USD)",
    });
    expect(dayTable).toHaveTextContent("2026-01-05");
    expect(dayTable).toHaveTextContent("50 USD");
    expect(dayTable).toHaveTextContent("partial exit");
    expect(dayTable).toHaveTextContent("2026-01-06");
    expect(dayTable).toHaveTextContent("-25 USD");
  });
});
