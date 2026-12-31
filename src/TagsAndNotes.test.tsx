import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import App from "./App";
import { TradeDetailView } from "./components/TradeDetailView";
import {
  IPC_API_VERSION,
  TagRecord,
  Trade,
  TradeAnnotations,
  TradeIdentity,
  TradeLogEntry,
  TradeLogQuery,
  TradeNoteRecord,
  tradeIdentitiesEqual,
  tradeIdentityFromTrade,
  tradeIdentityKey,
} from "./ipc";
import { sanitizeSafeMarkdownUrl } from "./safeMarkdown";

const invokeMock = vi.fn();

vi.mock("@tauri-apps/api/core", () => ({
  invoke: (...args: unknown[]) => invokeMock(...args),
}));

const TRADE_ONE: Trade = {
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
  entryQuantity: "2",
  exitQuantity: "2",
  openQuantity: "0",
  maxQuantity: "2",
  averageEntryPrice: "4200",
  openAverageEntryPrice: null,
  averageExitPrice: "4205",
  entryNotional: "42000",
  exitNotional: "42050",
  realizedGrossPnl: "50",
  realizedCommission: { state: "known", value: "2.00" },
  realizedFee: { state: "known", value: "1.00" },
  realizedCost: { state: "known", value: "3.00" },
  realizedNetPnl: { state: "known", value: "47.00" },
  openCommission: { state: "known", value: "0" },
  openFee: { state: "known", value: "0" },
  openCost: { state: "known", value: "0" },
  initialRisk: "23.50",
  rMultiple: { state: "calculated", value: "2" },
  hasMissingFee: false,
  hasMissingCost: false,
  legs: [
    {
      fillId: "T1-OPEN",
      orderId: "ORD-1",
      sequence: 1,
      timestampUtc: "2026-01-05T14:30:00Z",
      side: "buy",
      role: "open",
      quantity: "2",
      fillQuantity: "2",
      price: "4200",
      notionalValue: "42000",
      matchedEntryPrice: null,
      positionQuantityAfter: "2",
      positionAverageEntryPriceAfter: "4200",
      commission: "1.00",
      fee: "0.50",
      allocatedCommission: { state: "known", value: "1.00" },
      allocatedFee: { state: "known", value: "0.50" },
      allocatedCost: { state: "known", value: "1.50" },
      matchedEntryCost: null,
      realizedGrossPnl: null,
      realizedCost: null,
      realizedNetPnl: null,
    },
    {
      fillId: "T1-CLOSE",
      orderId: "ORD-2",
      sequence: 2,
      timestampUtc: "2026-01-05T14:40:00Z",
      side: "sell",
      role: "close",
      quantity: "2",
      fillQuantity: "2",
      price: "4205",
      notionalValue: "42050",
      matchedEntryPrice: "4200",
      positionQuantityAfter: "0",
      positionAverageEntryPriceAfter: null,
      commission: "1.00",
      fee: "0.50",
      allocatedCommission: { state: "known", value: "1.00" },
      allocatedFee: { state: "known", value: "0.50" },
      allocatedCost: { state: "known", value: "1.50" },
      matchedEntryCost: { state: "known", value: "1.50" },
      realizedGrossPnl: "50",
      realizedCost: { state: "known", value: "3.00" },
      realizedNetPnl: { state: "known", value: "47.00" },
    },
  ],
};

const TRADE_TWO: Trade = {
  ...TRADE_ONE,
  tradeId: "DEMO-B:SYN-IDX:1",
  accountId: "DEMO-B",
  openedAt: "2026-01-05T15:00:00Z",
  closedAt: "2026-01-05T15:10:00Z",
  realizedGrossPnl: "25",
  realizedNetPnl: { state: "known", value: "22.00" },
  legs: [
    { ...TRADE_ONE.legs[0], fillId: "T2-OPEN", timestampUtc: "2026-01-05T15:00:00Z" },
    { ...TRADE_ONE.legs[1], fillId: "T2-CLOSE", timestampUtc: "2026-01-05T15:10:00Z" },
  ],
};

function makeLogEntry(
  trade: Trade,
  tags: Array<{ tagId: number; name: string }> = [],
  hasNote = false,
): TradeLogEntry {
  const identity = tradeIdentityFromTrade(trade);
  if (!identity) {
    throw new Error("trade missing opening leg");
  }
  return {
    tradeId: trade.tradeId,
    accountId: trade.accountId,
    contract: trade.contract,
    instrument: trade.instrument,
    currency: trade.currency,
    contractMultiplier: trade.contractMultiplier,
    side: trade.side,
    status: trade.status,
    openedAt: trade.openedAt,
    closedAt: trade.closedAt,
    openingFillId: identity.openingFillId,
    tradeIdentity: identity,
    entryQuantity: trade.entryQuantity,
    exitQuantity: trade.exitQuantity,
    openQuantity: trade.openQuantity,
    maxQuantity: trade.maxQuantity,
    averageEntryPrice: trade.averageEntryPrice,
    openAverageEntryPrice: trade.openAverageEntryPrice,
    averageExitPrice: trade.averageExitPrice,
    entryNotional: trade.entryNotional,
    exitNotional: trade.exitNotional,
    realizedGrossPnl: trade.realizedGrossPnl,
    realizedCommission: trade.realizedCommission,
    realizedFee: trade.realizedFee,
    realizedCost: trade.realizedCost,
    realizedNetPnl: trade.realizedNetPnl,
    openCommission: trade.openCommission,
    openFee: trade.openFee,
    openCost: trade.openCost,
    initialRisk: trade.initialRisk,
    rMultiple: trade.rMultiple,
    hasMissingFee: trade.hasMissingFee,
    hasMissingCost: trade.hasMissingCost,
    executionCount: trade.legs.length,
    tags,
    hasNote,
  };
}

describe("Phase 12 Tags, Notes, and Safe Rendering", () => {
  beforeEach(() => {
    invokeMock.mockReset();
    delete (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__;
    delete (window as unknown as Record<string, unknown>).__filljournalXss;
  });

  afterEach(() => {
    delete (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__;
    delete (window as unknown as Record<string, unknown>).__filljournalXss;
  });

  it("sanitizes Markdown link URLs strictly to http and https", () => {
    expect(sanitizeSafeMarkdownUrl("https://example.com/checklist")).toBe(
      "https://example.com/checklist",
    );
    expect(sanitizeSafeMarkdownUrl("http://example.com/notes")).toBe(
      "http://example.com/notes",
    );
    expect(sanitizeSafeMarkdownUrl("javascript:alert(1)")).toBeNull();
    expect(sanitizeSafeMarkdownUrl("JaVaScRiPt:alert(1)")).toBeNull();
    expect(sanitizeSafeMarkdownUrl("java\tscript:alert(1)")).toBeNull();
    expect(
      sanitizeSafeMarkdownUrl("data:text/html,<script>alert(1)</script>"),
    ).toBeNull();
    expect(sanitizeSafeMarkdownUrl("vbscript:msgbox(1)")).toBeNull();
    expect(sanitizeSafeMarkdownUrl("file:///etc/passwd")).toBeNull();
    expect(sanitizeSafeMarkdownUrl("//example.invalid/evil")).toBeNull();
    expect(sanitizeSafeMarkdownUrl("/relative/path")).toBeNull();
  });

  it("renders malicious HTML and script note payloads safely without executing code in plain text (default) and safe Markdown modes", async () => {
    const maliciousNote = [
      `## Trade Review`,
      `<script>window.__filljournalXss = "script";</script>`,
      `<img src="x" onerror="window.__filljournalXss = 'img'" />`,
      `<svg onload="window.__filljournalXss = 'svg'"></svg>`,
      `<iframe src="javascript:window.__filljournalXss='iframe'"></iframe>`,
      `[Evil JS Link](javascript:window.__filljournalXss='js-link')`,
      `[Evil Data Link](data:text/html,<script>window.__filljournalXss='data-link'</script>)`,
      `![Blocked Tracker](https://example.invalid/track.png)`,
      `- Followed **stop** rule on \`SYN-IDX\``,
      `[Safe Reference](https://example.com/checklist)`,
    ].join("\n");

    let savedNote: TradeNoteRecord | null = null;
    const tradeOneId = tradeIdentityFromTrade(TRADE_ONE)!;

    invokeMock.mockImplementation(
      (cmd: string, args?: Record<string, unknown>) => {
        if (cmd === "v1_query_trades") {
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 4,
            data: {
              items: [makeLogEntry(TRADE_ONE, [], savedNote !== null)],
              page: 1,
              pageSize: 25,
              totalItems: 1,
              totalPages: 1,
              hasPreviousPage: false,
              hasNextPage: false,
              accountIds: ["DEMO-A"],
              instruments: ["SYN-IDX"],
            },
          });
        }
        if (cmd === "v1_get_trade_by_identity") {
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 4,
            data: TRADE_ONE,
          });
        }
        if (cmd === "v1_get_trade_annotations") {
          const data: TradeAnnotations = {
            tradeIdentity: tradeOneId,
            tags: [],
            note: savedNote,
          };
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 4,
            data,
          });
        }
        if (cmd === "v1_set_trade_note") {
          const input = args?.input as {
            expectedIdentity: TradeIdentity;
            body: string;
          };
          expect(
            tradeIdentitiesEqual(input.expectedIdentity, tradeOneId),
          ).toBe(true);
          savedNote = {
            accountId: tradeOneId.accountId,
            contract: tradeOneId.contract,
            openingFillId: tradeOneId.openingFillId,
            body: input.body,
            createdAtUtc: "2026-01-05T14:45:00Z",
            updatedAtUtc: "2026-01-05T14:45:00Z",
          };
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 4,
            data: savedNote,
          });
        }
        return Promise.reject(new Error(`unexpected command ${cmd}`));
      },
    );

    const user = userEvent.setup();
    render(<App />);

    await user.click(screen.getByRole("button", { name: "Load Trade Log" }));
    await user.click(
      await screen.findByRole("button", {
        name: "Inspect trade DEMO-A:SYN-IDX:1",
      }),
    );

    const noteRegion = await screen.findByRole("region", {
      name: "Trade note",
    });

    // Default mode MUST be React-escaped Plain text.
    const plainBtn = within(noteRegion).getByRole("button", {
      name: "Plain text",
    });
    const markdownBtn = within(noteRegion).getByRole("button", {
      name: "Safe Markdown",
    });
    expect(plainBtn).toHaveAttribute("aria-pressed", "true");
    expect(markdownBtn).toHaveAttribute("aria-pressed", "false");

    const noteTextarea = within(noteRegion).getByLabelText("Trade note");
    fireEvent.change(noteTextarea, { target: { value: maliciousNote } });
    await user.click(
      within(noteRegion).getByRole("button", { name: "Save Note" }),
    );

    const noteDisplay = await within(noteRegion).findByTestId(
      "trade-note-display",
    );
    await waitFor(() => {
      expect(noteDisplay.textContent).toContain(
        `<script>window.__filljournalXss = "script";</script>`,
      );
    });

    // Plain text mode: zero script execution and zero dangerous HTML elements created.
    expect(
      (window as unknown as Record<string, unknown>).__filljournalXss,
    ).toBeUndefined();
    expect(
      noteDisplay.querySelectorAll("script, img, svg, iframe, a").length,
    ).toBe(0);
    expect(noteDisplay.textContent).toContain(
      `<img src="x" onerror="window.__filljournalXss = 'img'" />`,
    );

    // Switch to Safe Markdown mode: safe elements render, raw HTML stays escaped text,
    // images are never rendered, and javascript:/data: links are neutralized.
    await user.click(markdownBtn);
    expect(markdownBtn).toHaveAttribute("aria-pressed", "true");
    expect(plainBtn).toHaveAttribute("aria-pressed", "false");

    expect(
      (window as unknown as Record<string, unknown>).__filljournalXss,
    ).toBeUndefined();
    expect(
      noteDisplay.querySelectorAll("script, img, svg, iframe").length,
    ).toBe(0);
    expect(noteDisplay.textContent).toContain(
      `<script>window.__filljournalXss = "script";</script>`,
    );
    expect(noteDisplay.textContent).toContain(
      `<svg onload="window.__filljournalXss = 'svg'"></svg>`,
    );
    expect(noteDisplay.querySelector("h5")?.textContent).toBe("Trade Review");
    expect(noteDisplay.querySelector("strong")?.textContent).toBe("stop");
    expect(noteDisplay.querySelector("code")?.textContent).toBe("SYN-IDX");

    const links = noteDisplay.querySelectorAll("a");
    expect(links.length).toBe(1);
    expect(links[0].getAttribute("href")).toBe("https://example.com/checklist");
    expect(links[0].getAttribute("rel")).toBe("noopener noreferrer");
    expect(links[0].getAttribute("target")).toBe("_blank");
    expect(noteDisplay.textContent).toContain(
      "[Evil JS Link](javascript:window.__filljournalXss='js-link')",
    );
  });

  it("creates, renames, attaches, detaches, filters by tags (all/any), deletes tags, and clears notes", async () => {
    let nextTagId = 1;
    let storedTags: TagRecord[] = [];
    const attachmentsByKey = new Map<string, number[]>();
    const notesByKey = new Map<string, TradeNoteRecord>();
    const trades = [TRADE_ONE, TRADE_TWO];
    const recordedQueries: TradeLogQuery[] = [];

    function tagsForTrade(trade: Trade) {
      const id = tradeIdentityFromTrade(trade)!;
      const attachedIds = attachmentsByKey.get(tradeIdentityKey(id)) ?? [];
      return storedTags
        .filter((t) => attachedIds.includes(t.tagId))
        .map((t) => ({ tagId: t.tagId, name: t.name }));
    }

    function recomputeCounts() {
      storedTags = storedTags.map((tag) => {
        let count = 0;
        for (const attached of attachmentsByKey.values()) {
          if (attached.includes(tag.tagId)) {
            count += 1;
          }
        }
        return { ...tag, tradeCount: count };
      });
    }

    invokeMock.mockImplementation(
      (cmd: string, args?: Record<string, unknown>) => {
        if (cmd === "v1_list_tags") {
          recomputeCounts();
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 4,
            data: storedTags,
          });
        }
        if (cmd === "v1_list_backups") {
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 4,
            data: [],
          });
        }
        if (cmd === "v1_create_tag") {
          const input = args?.input as { name: string };
          const created: TagRecord = {
            tagId: nextTagId++,
            name: input.name,
            tradeCount: 0,
            createdAtUtc: "2026-01-05T14:00:00Z",
            updatedAtUtc: "2026-01-05T14:00:00Z",
          };
          storedTags = [...storedTags, created];
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 4,
            data: created,
          });
        }
        if (cmd === "v1_rename_tag") {
          const input = args?.input as { tagId: number; name: string };
          storedTags = storedTags.map((tag) =>
            tag.tagId === input.tagId
              ? { ...tag, name: input.name, updatedAtUtc: "2026-01-05T14:05:00Z" }
              : tag,
          );
          recomputeCounts();
          const updated = storedTags.find((t) => t.tagId === input.tagId)!;
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 4,
            data: updated,
          });
        }
        if (cmd === "v1_delete_tag") {
          const tagId = args?.tagId as number;
          storedTags = storedTags.filter((t) => t.tagId !== tagId);
          for (const [k, ids] of attachmentsByKey.entries()) {
            attachmentsByKey.set(
              k,
              ids.filter((id) => id !== tagId),
            );
          }
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 4,
            data: { deleted: true },
          });
        }
        if (cmd === "v1_query_trades") {
          const q = (args?.query as TradeLogQuery) ?? {};
          recordedQueries.push(q);
          const entries = trades
            .map((t) =>
              makeLogEntry(
                t,
                tagsForTrade(t),
                notesByKey.has(tradeIdentityKey(tradeIdentityFromTrade(t)!)),
              ),
            )
            .filter((entry) => {
              const reqTags = q.tagIds ?? [];
              if (reqTags.length === 0) {
                return true;
              }
              const entryTagIds = (entry.tags ?? []).map((t) => t.tagId);
              if (q.tagMatchMode === "any") {
                return reqTags.some((id) => entryTagIds.includes(id));
              }
              return reqTags.every((id) => entryTagIds.includes(id));
            });
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 4,
            data: {
              items: entries,
              page: 1,
              pageSize: 25,
              totalItems: entries.length,
              totalPages: entries.length > 0 ? 1 : 0,
              hasPreviousPage: false,
              hasNextPage: false,
              accountIds: Array.from(new Set(entries.map((e) => e.accountId))),
              instruments: ["SYN-IDX"],
            },
          });
        }
        if (cmd === "v1_get_trade_by_identity") {
          const expected = args?.expectedIdentity as TradeIdentity;
          const found = trades.find((t) =>
            tradeIdentitiesEqual(tradeIdentityFromTrade(t), expected),
          );
          if (!found) {
            return Promise.reject({
              apiVersion: IPC_API_VERSION,
              code: "TRADE_NOT_FOUND",
              message: "trade not found",
            });
          }
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 4,
            data: found,
          });
        }
        if (cmd === "v1_get_trade_annotations") {
          const expected = args?.expectedIdentity as TradeIdentity;
          const found = trades.find((t) =>
            tradeIdentitiesEqual(tradeIdentityFromTrade(t), expected),
          )!;
          const key = tradeIdentityKey(expected);
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 4,
            data: {
              tradeIdentity: expected,
              tags: tagsForTrade(found),
              note: notesByKey.get(key) ?? null,
            },
          });
        }
        if (cmd === "v1_attach_trade_tag") {
          const input = args?.input as {
            expectedIdentity: TradeIdentity;
            tagId: number;
          };
          const key = tradeIdentityKey(input.expectedIdentity);
          const existing = attachmentsByKey.get(key) ?? [];
          if (!existing.includes(input.tagId)) {
            attachmentsByKey.set(key, [...existing, input.tagId]);
          }
          const found = trades.find((t) =>
            tradeIdentitiesEqual(tradeIdentityFromTrade(t), input.expectedIdentity),
          )!;
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 4,
            data: {
              tradeIdentity: input.expectedIdentity,
              tags: tagsForTrade(found),
              note: notesByKey.get(key) ?? null,
            },
          });
        }
        if (cmd === "v1_detach_trade_tag") {
          const input = args?.input as {
            expectedIdentity: TradeIdentity;
            tagId: number;
          };
          const key = tradeIdentityKey(input.expectedIdentity);
          attachmentsByKey.set(
            key,
            (attachmentsByKey.get(key) ?? []).filter((id) => id !== input.tagId),
          );
          const found = trades.find((t) =>
            tradeIdentitiesEqual(tradeIdentityFromTrade(t), input.expectedIdentity),
          )!;
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 4,
            data: {
              tradeIdentity: input.expectedIdentity,
              tags: tagsForTrade(found),
              note: notesByKey.get(key) ?? null,
            },
          });
        }
        if (cmd === "v1_set_trade_note") {
          const input = args?.input as {
            expectedIdentity: TradeIdentity;
            body: string;
          };
          const key = tradeIdentityKey(input.expectedIdentity);
          const rec: TradeNoteRecord = {
            accountId: input.expectedIdentity.accountId,
            contract: input.expectedIdentity.contract,
            openingFillId: input.expectedIdentity.openingFillId,
            body: input.body,
            createdAtUtc: "2026-01-05T14:45:00Z",
            updatedAtUtc: "2026-01-05T14:45:00Z",
          };
          notesByKey.set(key, rec);
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 4,
            data: rec,
          });
        }
        if (cmd === "v1_delete_trade_note") {
          const expected = args?.expectedIdentity as TradeIdentity;
          notesByKey.delete(tradeIdentityKey(expected));
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 4,
            data: { deleted: true },
          });
        }
        return Promise.reject(new Error(`unexpected command ${cmd}`));
      },
    );

    const user = userEvent.setup();
    render(<App />);

    const tagsSection = screen.getByRole("region", { name: "Tag management" });
    const tradeLogSection = screen.getByRole("region", { name: "Trade log" });

    // 1. Create two tags and rename the first.
    fireEvent.change(within(tagsSection).getByLabelText("New tag name"), {
      target: { value: "Breakout" },
    });
    await user.click(
      within(tagsSection).getByRole("button", { name: "Create Tag" }),
    );
    expect(await within(tagsSection).findByText("Breakout")).toBeInTheDocument();

    fireEvent.change(within(tagsSection).getByLabelText("New tag name"), {
      target: { value: "Rules Followed" },
    });
    await user.click(
      within(tagsSection).getByRole("button", { name: "Create Tag" }),
    );
    expect(
      await within(tagsSection).findByText("Rules Followed"),
    ).toBeInTheDocument();

    await user.click(
      within(tagsSection).getByRole("button", { name: "Rename tag Breakout" }),
    );
    fireEvent.change(within(tagsSection).getByLabelText("Edit tag name"), {
      target: { value: "ORB Setup" },
    });
    await user.click(within(tagsSection).getByRole("button", { name: "Save" }));
    expect(
      await within(tagsSection).findByText("ORB Setup"),
    ).toBeInTheDocument();

    // 2. Load Trade Log, inspect Trade 1, attach ORB Setup, and save a note.
    await user.click(
      within(tradeLogSection).getByRole("button", { name: "Load Trade Log" }),
    );
    await user.click(
      await within(tradeLogSection).findByRole("button", {
        name: "Inspect trade DEMO-A:SYN-IDX:1",
      }),
    );

    const tradeTagsRegion = await screen.findByRole("region", {
      name: "Trade tags",
    });
    await user.selectOptions(
      within(tradeTagsRegion).getByLabelText("Add tag to trade"),
      "1",
    );
    await user.click(
      within(tradeTagsRegion).getByRole("button", { name: "Attach Tag" }),
    );
    expect(
      await within(tradeTagsRegion).findByRole("button", {
        name: "Remove tag ORB Setup",
      }),
    ).toBeInTheDocument();

    const tradeNoteRegion = screen.getByRole("region", { name: "Trade note" });
    fireEvent.change(within(tradeNoteRegion).getByLabelText("Trade note"), {
      target: { value: "Clean opening range entry" },
    });
    await user.click(
      within(tradeNoteRegion).getByRole("button", { name: "Save Note" }),
    );
    const savedNoteDisplay = within(tradeNoteRegion).getByTestId(
      "trade-note-display",
    );
    expect(
      await within(savedNoteDisplay).findByText("Clean opening range entry"),
    ).toBeInTheDocument();

    // Inspect Trade 2 and attach Rules Followed.
    await user.click(
      within(tradeLogSection).getByRole("button", {
        name: "Inspect trade DEMO-B:SYN-IDX:1",
      }),
    );
    const trade2TagsRegion = await screen.findByRole("region", {
      name: "Trade tags",
    });
    await user.selectOptions(
      within(trade2TagsRegion).getByLabelText("Add tag to trade"),
      "2",
    );
    await user.click(
      within(trade2TagsRegion).getByRole("button", { name: "Attach Tag" }),
    );
    expect(
      await within(trade2TagsRegion).findByRole("button", {
        name: "Remove tag Rules Followed",
      }),
    ).toBeInTheDocument();

    // 3. Filter Trade Log by tags: single tag, then 2 tags with All vs Any.
    const tagFilterRegion = within(tradeLogSection).getByRole("region", {
      name: "Filter by tags",
    });
    await user.click(
      within(tagFilterRegion).getByRole("button", { name: "ORB Setup" }),
    );
    await waitFor(() => {
      expect(
        within(tradeLogSection).getByText("Showing 1–1 of 1 trade(s)"),
      ).toBeInTheDocument();
    });
    expect(recordedQueries[recordedQueries.length - 1]).toMatchObject({
      tagIds: [1],
      tagMatchMode: "all",
    });

    await user.click(
      within(tagFilterRegion).getByRole("button", { name: "Rules Followed" }),
    );
    await waitFor(() => {
      expect(
        within(tradeLogSection).getByText("0 matching trades"),
      ).toBeInTheDocument();
    });
    await user.selectOptions(
      within(tagFilterRegion).getByLabelText("Tag match mode"),
      "any",
    );
    await waitFor(() => {
      expect(
        within(tradeLogSection).getByText("Showing 1–2 of 2 trade(s)"),
      ).toBeInTheDocument();
    });
    expect(recordedQueries[recordedQueries.length - 1]).toMatchObject({
      tagIds: [1, 2],
      tagMatchMode: "any",
    });

    // 4. Delete tag "Rules Followed" -> removed from active tag filter & detached from Trade 2.
    await user.click(
      within(tagsSection).getByRole("button", {
        name: "Delete tag Rules Followed",
      }),
    );
    await waitFor(() => {
      expect(
        within(tagsSection).queryByText("Rules Followed"),
      ).not.toBeInTheDocument();
    });
    await waitFor(() => {
      expect(
        within(tradeLogSection).getByText("Showing 1–1 of 1 trade(s)"),
      ).toBeInTheDocument();
    });

    // 5. Inspect Trade 1, detach ORB Setup, and clear the saved note.
    await user.click(
      within(tradeLogSection).getByRole("button", {
        name: "Clear Filters",
      }),
    );
    await user.click(
      await within(tradeLogSection).findByRole("button", {
        name: "Inspect trade DEMO-A:SYN-IDX:1",
      }),
    );
    await user.click(
      await screen.findByRole("button", { name: "Remove tag ORB Setup" }),
    );
    await user.click(
      await screen.findByRole("button", { name: "Clear Note" }),
    );
    expect(
      await screen.findByText("No note saved for this trade yet."),
    ).toBeInTheDocument();
  });

  it("closes trade detail and discards stale note draft when Rust rejects a stale trade identity", async () => {
    const tradeOneId = tradeIdentityFromTrade(TRADE_ONE)!;
    let staleOnWrite = false;

    invokeMock.mockImplementation((cmd: string) => {
      if (cmd === "v1_query_trades") {
        return Promise.resolve({
          apiVersion: IPC_API_VERSION,
          schemaVersion: 4,
          data: {
            items: [makeLogEntry(TRADE_ONE)],
            page: 1,
            pageSize: 25,
            totalItems: 1,
            totalPages: 1,
            hasPreviousPage: false,
            hasNextPage: false,
            accountIds: ["DEMO-A"],
            instruments: ["SYN-IDX"],
          },
        });
      }
      if (cmd === "v1_get_trade_by_identity") {
        return Promise.resolve({
          apiVersion: IPC_API_VERSION,
          schemaVersion: 4,
          data: TRADE_ONE,
        });
      }
      if (cmd === "v1_get_trade_annotations") {
        return Promise.resolve({
          apiVersion: IPC_API_VERSION,
          schemaVersion: 4,
          data: {
            tradeIdentity: tradeOneId,
            tags: [],
            note: null,
          },
        });
      }
      if (cmd === "v1_set_trade_note") {
        if (staleOnWrite) {
          return Promise.reject({
            apiVersion: IPC_API_VERSION,
            code: "TRADE_IDENTITY_MISMATCH",
            message: "trade opening identity changed before note save",
          });
        }
      }
      return Promise.reject(new Error(`unexpected command ${cmd}`));
    });

    const user = userEvent.setup();
    render(<App />);

    await user.click(screen.getByRole("button", { name: "Load Trade Log" }));
    await user.click(
      await screen.findByRole("button", {
        name: "Inspect trade DEMO-A:SYN-IDX:1",
      }),
    );

    const noteRegion = await screen.findByRole("region", {
      name: "Trade note",
    });
    fireEvent.change(within(noteRegion).getByLabelText("Trade note"), {
      target: { value: "Stale draft before undo" },
    });

    staleOnWrite = true;
    await user.click(
      within(noteRegion).getByRole("button", { name: "Save Note" }),
    );

    expect(
      await screen.findByText(/\[TRADE_IDENTITY_MISMATCH\]/),
    ).toBeInTheDocument();
    expect(
      screen.queryByRole("region", { name: "Trade detail" }),
    ).not.toBeInTheDocument();
  });

  it("ignores delayed note save responses after switching to another trade so another trade's editor and saved note are never overwritten", async () => {
    const idA = tradeIdentityFromTrade(TRADE_ONE)!;
    const idB = tradeIdentityFromTrade(TRADE_TWO)!;
    const keyA = tradeIdentityKey(idA);
    const keyB = tradeIdentityKey(idB);
    const trades = [TRADE_ONE, TRADE_TWO];

    const notesByKey = new Map<string, TradeNoteRecord>([
      [
        keyB,
        {
          accountId: idB.accountId,
          contract: idB.contract,
          openingFillId: idB.openingFillId,
          body: "DEMO-B original note",
          createdAtUtc: "2026-01-05T15:12:00Z",
          updatedAtUtc: "2026-01-05T15:12:00Z",
        },
      ],
    ]);

    let resolveDelayedSaveA: (() => void) | null = null;
    const recordedNoteSaves: Array<{
      expectedIdentity: TradeIdentity;
      body: string;
    }> = [];

    invokeMock.mockImplementation(
      (cmd: string, args?: Record<string, unknown>) => {
        if (cmd === "v1_query_trades") {
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 4,
            data: {
              items: trades.map((t) =>
                makeLogEntry(
                  t,
                  [],
                  notesByKey.has(tradeIdentityKey(tradeIdentityFromTrade(t)!)),
                ),
              ),
              page: 1,
              pageSize: 25,
              totalItems: 2,
              totalPages: 1,
              hasPreviousPage: false,
              hasNextPage: false,
              accountIds: ["DEMO-A", "DEMO-B"],
              instruments: ["SYN-IDX"],
            },
          });
        }
        if (cmd === "v1_get_trade_by_identity") {
          const expected = args?.expectedIdentity as TradeIdentity;
          const found = trades.find((t) =>
            tradeIdentitiesEqual(tradeIdentityFromTrade(t), expected),
          )!;
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 4,
            data: found,
          });
        }
        if (cmd === "v1_get_trade_annotations") {
          const expected = args?.expectedIdentity as TradeIdentity;
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 4,
            data: {
              tradeIdentity: expected,
              tags: [],
              note: notesByKey.get(tradeIdentityKey(expected)) ?? null,
            },
          });
        }
        if (cmd === "v1_set_trade_note") {
          const input = args?.input as {
            expectedIdentity: TradeIdentity;
            body: string;
          };
          recordedNoteSaves.push(input);
          const key = tradeIdentityKey(input.expectedIdentity);
          const record: TradeNoteRecord = {
            accountId: input.expectedIdentity.accountId,
            contract: input.expectedIdentity.contract,
            openingFillId: input.expectedIdentity.openingFillId,
            body: input.body,
            createdAtUtc: "2026-01-05T15:20:00Z",
            updatedAtUtc: "2026-01-05T15:20:00Z",
          };
          if (key === keyA) {
            return new Promise((resolve) => {
              resolveDelayedSaveA = () => {
                notesByKey.set(keyA, record);
                resolve({
                  apiVersion: IPC_API_VERSION,
                  schemaVersion: 4,
                  data: record,
                });
              };
            });
          }
          notesByKey.set(key, record);
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 4,
            data: record,
          });
        }
        return Promise.reject(new Error(`unexpected command ${cmd}`));
      },
    );

    const user = userEvent.setup();
    render(<App />);

    await user.click(screen.getByRole("button", { name: "Load Trade Log" }));
    await user.click(
      await screen.findByRole("button", {
        name: "Inspect trade DEMO-A:SYN-IDX:1",
      }),
    );

    // Start saving "A private note" on DEMO-A (remains pending).
    const noteRegionA = await screen.findByRole("region", {
      name: "Trade note",
    });
    fireEvent.change(within(noteRegionA).getByLabelText("Trade note"), {
      target: { value: "A private note" },
    });
    await user.click(
      within(noteRegionA).getByRole("button", { name: "Save Note" }),
    );
    expect(resolveDelayedSaveA).not.toBeNull();

    // Switch to DEMO-B before DEMO-A's note save resolves.
    await user.click(
      screen.getByRole("button", {
        name: "Inspect trade DEMO-B:SYN-IDX:1",
      }),
    );
    expect(
      await screen.findByText("Trade Detail — DEMO-B · SYN-IDX"),
    ).toBeInTheDocument();
    const noteRegionB = screen.getByRole("region", { name: "Trade note" });
    const displayB = within(noteRegionB).getByTestId("trade-note-display");
    const textareaB = within(noteRegionB).getByLabelText(
      "Trade note",
    ) as HTMLTextAreaElement;
    expect(displayB.textContent).toContain("DEMO-B original note");
    expect(textareaB.value).toBe("DEMO-B original note");

    // Resolve DEMO-A's delayed save while DEMO-B is displayed.
    resolveDelayedSaveA!();
    await waitFor(() => {
      expect(notesByKey.get(keyA)?.body).toBe("A private note");
    });

    // DEMO-B must retain its own note and editor contents without leaking DEMO-A's note.
    expect(displayB.textContent).toContain("DEMO-B original note");
    expect(displayB.textContent).not.toContain("A private note");
    expect(textareaB.value).toBe("DEMO-B original note");

    // Saving again on DEMO-B must write DEMO-B's own content under DEMO-B's identity.
    await user.click(
      within(noteRegionB).getByRole("button", { name: "Save Note" }),
    );
    await waitFor(() => {
      expect(recordedNoteSaves).toHaveLength(2);
    });
    expect(recordedNoteSaves[0]).toEqual({
      expectedIdentity: idA,
      body: "A private note",
    });
    expect(recordedNoteSaves[1]).toEqual({
      expectedIdentity: idB,
      body: "DEMO-B original note",
    });
    expect(notesByKey.get(keyB)?.body).toBe("DEMO-B original note");
    expect(notesByKey.get(keyA)?.body).toBe("A private note");
  });

  it("ignores delayed tag attach, tag detach, and note deletion responses after switching to another trade", async () => {
    const idA = tradeIdentityFromTrade(TRADE_ONE)!;
    const idB = tradeIdentityFromTrade(TRADE_TWO)!;
    const keyA = tradeIdentityKey(idA);
    const keyB = tradeIdentityKey(idB);
    const trades = [TRADE_ONE, TRADE_TWO];

    const storedTags: TagRecord[] = [
      {
        tagId: 1,
        name: "Breakout",
        tradeCount: 1,
        createdAtUtc: "2026-01-05T14:00:00Z",
        updatedAtUtc: "2026-01-05T14:00:00Z",
      },
      {
        tagId: 2,
        name: "Rules Followed",
        tradeCount: 1,
        createdAtUtc: "2026-01-05T14:00:00Z",
        updatedAtUtc: "2026-01-05T14:00:00Z",
      },
    ];
    const attachmentsByKey = new Map<string, number[]>([
      [keyA, []],
      [keyB, [2]],
    ]);
    const notesByKey = new Map<string, TradeNoteRecord>([
      [
        keyA,
        {
          accountId: idA.accountId,
          contract: idA.contract,
          openingFillId: idA.openingFillId,
          body: "DEMO-A note to delete",
          createdAtUtc: "2026-01-05T14:45:00Z",
          updatedAtUtc: "2026-01-05T14:45:00Z",
        },
      ],
      [
        keyB,
        {
          accountId: idB.accountId,
          contract: idB.contract,
          openingFillId: idB.openingFillId,
          body: "DEMO-B note must stay",
          createdAtUtc: "2026-01-05T15:15:00Z",
          updatedAtUtc: "2026-01-05T15:15:00Z",
        },
      ],
    ]);

    function tagSummariesFor(key: string) {
      const ids = attachmentsByKey.get(key) ?? [];
      return storedTags
        .filter((t) => ids.includes(t.tagId))
        .map((t) => ({ tagId: t.tagId, name: t.name }));
    }

    let resolveDelayedAttachA: (() => void) | null = null;
    let resolveDelayedDetachA: (() => void) | null = null;
    let resolveDelayedDeleteNoteA: (() => void) | null = null;

    invokeMock.mockImplementation(
      (cmd: string, args?: Record<string, unknown>) => {
        if (cmd === "v1_list_tags") {
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 4,
            data: storedTags,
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
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 4,
            data: {
              items: trades.map((t) => {
                const k = tradeIdentityKey(tradeIdentityFromTrade(t)!);
                return makeLogEntry(t, tagSummariesFor(k), notesByKey.has(k));
              }),
              page: 1,
              pageSize: 25,
              totalItems: 2,
              totalPages: 1,
              hasPreviousPage: false,
              hasNextPage: false,
              accountIds: ["DEMO-A", "DEMO-B"],
              instruments: ["SYN-IDX"],
            },
          });
        }
        if (cmd === "v1_get_trade_by_identity") {
          const expected = args?.expectedIdentity as TradeIdentity;
          const found = trades.find((t) =>
            tradeIdentitiesEqual(tradeIdentityFromTrade(t), expected),
          )!;
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 4,
            data: found,
          });
        }
        if (cmd === "v1_get_trade_annotations") {
          const expected = args?.expectedIdentity as TradeIdentity;
          const k = tradeIdentityKey(expected);
          return Promise.resolve({
            apiVersion: IPC_API_VERSION,
            schemaVersion: 4,
            data: {
              tradeIdentity: expected,
              tags: tagSummariesFor(k),
              note: notesByKey.get(k) ?? null,
            },
          });
        }
        if (cmd === "v1_attach_trade_tag") {
          const input = args?.input as {
            expectedIdentity: TradeIdentity;
            tagId: number;
          };
          const k = tradeIdentityKey(input.expectedIdentity);
          return new Promise((resolve) => {
            resolveDelayedAttachA = () => {
              attachmentsByKey.set(k, [
                ...(attachmentsByKey.get(k) ?? []),
                input.tagId,
              ]);
              resolve({
                apiVersion: IPC_API_VERSION,
                schemaVersion: 4,
                data: {
                  tradeIdentity: input.expectedIdentity,
                  tags: tagSummariesFor(k),
                  note: notesByKey.get(k) ?? null,
                },
              });
            };
          });
        }
        if (cmd === "v1_detach_trade_tag") {
          const input = args?.input as {
            expectedIdentity: TradeIdentity;
            tagId: number;
          };
          const k = tradeIdentityKey(input.expectedIdentity);
          return new Promise((resolve) => {
            resolveDelayedDetachA = () => {
              attachmentsByKey.set(
                k,
                (attachmentsByKey.get(k) ?? []).filter(
                  (id) => id !== input.tagId,
                ),
              );
              resolve({
                apiVersion: IPC_API_VERSION,
                schemaVersion: 4,
                data: {
                  tradeIdentity: input.expectedIdentity,
                  tags: tagSummariesFor(k),
                  note: notesByKey.get(k) ?? null,
                },
              });
            };
          });
        }
        if (cmd === "v1_delete_trade_note") {
          const expected = args?.expectedIdentity as TradeIdentity;
          const k = tradeIdentityKey(expected);
          return new Promise((resolve) => {
            resolveDelayedDeleteNoteA = () => {
              notesByKey.delete(k);
              resolve({
                apiVersion: IPC_API_VERSION,
                schemaVersion: 4,
                data: { deleted: true },
              });
            };
          });
        }
        return Promise.reject(new Error(`unexpected command ${cmd}`));
      },
    );

    const user = userEvent.setup();
    render(<App />);

    await user.click(screen.getByRole("button", { name: "Load Tags" }));
    await user.click(screen.getByRole("button", { name: "Load Trade Log" }));

    // 1. Delayed tag attach on DEMO-A while switched to DEMO-B.
    await user.click(
      await screen.findByRole("button", {
        name: "Inspect trade DEMO-A:SYN-IDX:1",
      }),
    );
    const tagsA1 = await screen.findByRole("region", { name: "Trade tags" });
    await user.selectOptions(
      within(tagsA1).getByLabelText("Add tag to trade"),
      "1",
    );
    await user.click(
      within(tagsA1).getByRole("button", { name: "Attach Tag" }),
    );
    expect(resolveDelayedAttachA).not.toBeNull();

    await user.click(
      screen.getByRole("button", {
        name: "Inspect trade DEMO-B:SYN-IDX:1",
      }),
    );
    expect(
      await screen.findByText("Trade Detail — DEMO-B · SYN-IDX"),
    ).toBeInTheDocument();

    resolveDelayedAttachA!();
    await waitFor(() => {
      expect(attachmentsByKey.get(keyA)).toEqual([1]);
    });

    const tagsB1 = screen.getByRole("region", { name: "Trade tags" });
    expect(
      within(tagsB1).getByRole("button", { name: "Remove tag Rules Followed" }),
    ).toBeInTheDocument();
    expect(
      within(tagsB1).queryByRole("button", { name: "Remove tag Breakout" }),
    ).not.toBeInTheDocument();

    // 2. Delayed tag detach on DEMO-A while switched to DEMO-B (where DEMO-B also has tag 1).
    attachmentsByKey.set(keyB, [1, 2]);
    await user.click(
      screen.getByRole("button", {
        name: "Inspect trade DEMO-A:SYN-IDX:1",
      }),
    );
    await user.click(
      await screen.findByRole("button", { name: "Remove tag Breakout" }),
    );
    expect(resolveDelayedDetachA).not.toBeNull();

    await user.click(
      screen.getByRole("button", {
        name: "Inspect trade DEMO-B:SYN-IDX:1",
      }),
    );
    expect(
      await screen.findByRole("button", { name: "Remove tag Breakout" }),
    ).toBeInTheDocument();

    resolveDelayedDetachA!();
    await waitFor(() => {
      expect(attachmentsByKey.get(keyA)).toEqual([]);
    });

    const tagsB2 = screen.getByRole("region", { name: "Trade tags" });
    expect(
      within(tagsB2).getByRole("button", { name: "Remove tag Breakout" }),
    ).toBeInTheDocument();
    expect(
      within(tagsB2).getByRole("button", { name: "Remove tag Rules Followed" }),
    ).toBeInTheDocument();

    // 3. Delayed note deletion on DEMO-A while switched to DEMO-B.
    await user.click(
      screen.getByRole("button", {
        name: "Inspect trade DEMO-A:SYN-IDX:1",
      }),
    );
    await user.click(
      await screen.findByRole("button", { name: "Clear Note" }),
    );
    expect(resolveDelayedDeleteNoteA).not.toBeNull();

    await user.click(
      screen.getByRole("button", {
        name: "Inspect trade DEMO-B:SYN-IDX:1",
      }),
    );
    expect(
      await screen.findByText("Trade Detail — DEMO-B · SYN-IDX"),
    ).toBeInTheDocument();

    resolveDelayedDeleteNoteA!();
    await waitFor(() => {
      expect(notesByKey.has(keyA)).toBe(false);
    });

    const noteRegionB = screen.getByRole("region", { name: "Trade note" });
    expect(
      within(noteRegionB).getByTestId("trade-note-display").textContent,
    ).toContain("DEMO-B note must stay");
    expect(
      (
        within(noteRegionB).getByLabelText("Trade note") as HTMLTextAreaElement
      ).value,
    ).toBe("DEMO-B note must stay");
  });

  it("refuses to display or save mismatched trade annotations passed to TradeDetailView", () => {
    const idA = tradeIdentityFromTrade(TRADE_ONE)!;
    const idB = tradeIdentityFromTrade(TRADE_TWO)!;
    const onSaveNote = vi.fn().mockResolvedValue(undefined);

    render(
      <TradeDetailView
        trade={TRADE_TWO}
        expectedIdentity={idB}
        annotations={{
          tradeIdentity: idA,
          tags: [{ tagId: 1, name: "Leaked Tag" }],
          note: {
            accountId: idA.accountId,
            contract: idA.contract,
            openingFillId: idA.openingFillId,
            body: "A private note",
            createdAtUtc: "2026-01-05T14:45:00Z",
            updatedAtUtc: "2026-01-05T14:45:00Z",
          },
        }}
        annotationsLoading={false}
        availableTags={[]}
        loading={false}
        savingRisk={false}
        mutatingAnnotations={false}
        onClose={vi.fn()}
        onSetTradeRisk={vi.fn().mockResolvedValue(undefined)}
        onDeleteTradeRisk={vi.fn().mockResolvedValue(undefined)}
        onAttachTag={vi.fn().mockResolvedValue(undefined)}
        onDetachTag={vi.fn().mockResolvedValue(undefined)}
        onSaveNote={onSaveNote}
        onDeleteNote={vi.fn().mockResolvedValue(undefined)}
      />,
    );

    const noteRegion = screen.getByRole("region", { name: "Trade note" });
    expect(
      within(noteRegion).getByTestId("trade-note-display").textContent,
    ).not.toContain("A private note");
    expect(
      (within(noteRegion).getByLabelText("Trade note") as HTMLTextAreaElement)
        .value,
    ).toBe("");
    expect(
      screen.queryByRole("button", { name: "Remove tag Leaked Tag" }),
    ).not.toBeInTheDocument();
    expect(
      within(noteRegion).getByRole("button", { name: "Save Note" }),
    ).toBeDisabled();
    fireEvent.submit(
      within(noteRegion).getByRole("form", { name: "Trade note editor" }),
    );
    expect(onSaveNote).not.toHaveBeenCalled();
  });
});
