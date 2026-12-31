use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use filljournal_calc::{
    Decimal, LegRole, MonetaryAmount, PositionSide, RMultiple, Side, TradeStatus,
};
use filljournal_demo::{
    generate_default_dataset, AccountKind as DemoAccountKind, AssetClass as DemoAssetClass,
    Side as DemoSide,
};
use filljournal_import::{CsvMappingProfile, ImportInput, ImportPreviewOptions};
use filljournal_storage::{
    sha256_hex, AccountKind, AssetClass, CreateAccountInput, CreateInstrumentInput,
    ImportConfirmationExpectation, JournalStore, NewFillInput, SortDirection, StorageError,
    TradeIdentity, TradeLogQuery, TradeRiskAnchor, TradeRiskInput, TradeSortField,
    UpdateInstrumentInput, MAX_TRADE_LOG_PAGE_SIZE,
};
use rusqlite::{Connection, OpenFlags};
use tempfile::TempDir;

fn open_temp_store() -> (TempDir, std::path::PathBuf, JournalStore) {
    let temp_dir = TempDir::new().expect("create temp dir");
    let db_path = temp_dir.path().join("filljournal.sqlite3");
    let store = JournalStore::open(&db_path).expect("open temp store");
    (temp_dir, db_path, store)
}

fn dec(value: &str) -> Decimal {
    Decimal::from_str_exact(value).expect("valid exact decimal")
}

fn create_account(store: &mut JournalStore, account_id: &str, name: &str, kind: AccountKind) {
    store
        .create_account(&CreateAccountInput {
            account_id: account_id.to_string(),
            display_name: name.to_string(),
            account_kind: kind,
            base_currency: "USD".to_string(),
            broker: Some("Synthetic Broker".to_string()),
            notes: None,
        })
        .expect("create account");
}

fn create_instrument(
    store: &mut JournalStore,
    symbol: &str,
    root_symbol: &str,
    currency: &str,
    multiplier: &str,
) {
    store
        .create_instrument(&CreateInstrumentInput {
            symbol: symbol.to_string(),
            root_symbol: Some(root_symbol.to_string()),
            name: format!("Synthetic {symbol}"),
            asset_class: AssetClass::Future,
            currency: currency.to_string(),
            multiplier: multiplier.to_string(),
            tick_size: Some("0.25".to_string()),
        })
        .expect("create instrument");
}

fn wal_sidecars_exist(db_path: &Path) -> bool {
    let wal = format!("{}-wal", db_path.display());
    let shm = format!("{}-shm", db_path.display());
    let journal = format!("{}-journal", db_path.display());
    Path::new(&wal).exists() || Path::new(&shm).exists() || Path::new(&journal).exists()
}

#[test]
fn paginated_trade_log_keeps_accounts_strictly_separate_and_pages_deterministically() {
    let (_dir, _db_path, mut store) = open_temp_store();

    create_account(&mut store, "DEMO-A", "Demo Primary", AccountKind::Demo);
    create_account(&mut store, "DEMO-B", "Demo Secondary", AccountKind::Demo);
    create_account(&mut store, "PAPER-A", "Paper Account", AccountKind::Paper);
    create_instrument(&mut store, "SYN-IDX", "SYN-IDX", "USD", "5");
    create_instrument(&mut store, "SYN-MET", "SYN-MET", "USD", "10");

    // Seed 5 trades across 3 accounts, including identical contract + opening timestamp on DEMO-A and DEMO-B.
    store
        .insert_fills(&[
            // Trade 1: DEMO-A SYN-IDX (closed long, gross = 50, cost = 3, net = 47)
            NewFillInput {
                fill_id: "F-1".to_string(),
                order_id: Some("O-A1".to_string()),
                sequence: Some(1),
                timestamp_utc: "2026-01-05T14:30:00Z".to_string(),
                account_id: "DEMO-A".to_string(),
                contract: "SYN-IDX".to_string(),
                side: Side::Buy,
                quantity: "2".to_string(),
                price: "4200".to_string(),
                commission: Some("1.00".to_string()),
                fee: Some("0.50".to_string()),
            },
            NewFillInput {
                fill_id: "F-2".to_string(),
                order_id: Some("O-A2".to_string()),
                sequence: Some(2),
                timestamp_utc: "2026-01-05T14:35:00Z".to_string(),
                account_id: "DEMO-A".to_string(),
                contract: "SYN-IDX".to_string(),
                side: Side::Sell,
                quantity: "2".to_string(),
                price: "4205".to_string(),
                commission: Some("1.00".to_string()),
                fee: Some("0.50".to_string()),
            },
            // Trade 2: DEMO-B SYN-IDX at identical opening timestamp (closed short, gross = -20, cost = 1.5, net = -21.5)
            NewFillInput {
                fill_id: "F-1".to_string(),
                order_id: Some("O-B1".to_string()),
                sequence: Some(1),
                timestamp_utc: "2026-01-05T14:30:00Z".to_string(),
                account_id: "DEMO-B".to_string(),
                contract: "SYN-IDX".to_string(),
                side: Side::Sell,
                quantity: "1".to_string(),
                price: "4200".to_string(),
                commission: Some("0.50".to_string()),
                fee: Some("0.25".to_string()),
            },
            NewFillInput {
                fill_id: "F-2".to_string(),
                order_id: Some("O-B2".to_string()),
                sequence: Some(2),
                timestamp_utc: "2026-01-05T14:40:00Z".to_string(),
                account_id: "DEMO-B".to_string(),
                contract: "SYN-IDX".to_string(),
                side: Side::Buy,
                quantity: "1".to_string(),
                price: "4204".to_string(),
                commission: Some("0.50".to_string()),
                fee: Some("0.25".to_string()),
            },
            // Trade 3: PAPER-A SYN-MET (open long)
            NewFillInput {
                fill_id: "P-1".to_string(),
                order_id: Some("O-P1".to_string()),
                sequence: Some(1),
                timestamp_utc: "2026-01-06T10:00:00Z".to_string(),
                account_id: "PAPER-A".to_string(),
                contract: "SYN-MET".to_string(),
                side: Side::Buy,
                quantity: "3".to_string(),
                price: "2450".to_string(),
                commission: Some("1.50".to_string()),
                fee: None,
            },
            // Trade 4: DEMO-A SYN-MET (closed long, gross = 100, missing fee -> Unknown net)
            NewFillInput {
                fill_id: "A-M1".to_string(),
                order_id: None,
                sequence: Some(1),
                timestamp_utc: "2026-01-07T09:15:00Z".to_string(),
                account_id: "DEMO-A".to_string(),
                contract: "SYN-MET".to_string(),
                side: Side::Buy,
                quantity: "1".to_string(),
                price: "2460".to_string(),
                commission: Some("0.75".to_string()),
                fee: None,
            },
            NewFillInput {
                fill_id: "A-M2".to_string(),
                order_id: None,
                sequence: Some(2),
                timestamp_utc: "2026-01-07T09:45:00Z".to_string(),
                account_id: "DEMO-A".to_string(),
                contract: "SYN-MET".to_string(),
                side: Side::Sell,
                quantity: "1".to_string(),
                price: "2470".to_string(),
                commission: Some("0.75".to_string()),
                fee: Some("0.35".to_string()),
            },
            // Trade 5: DEMO-B SYN-MET (closed short, gross = 120, cost = 2.2, net = 117.8)
            NewFillInput {
                fill_id: "B-M1".to_string(),
                order_id: None,
                sequence: Some(1),
                timestamp_utc: "2026-01-08T16:00:00Z".to_string(),
                account_id: "DEMO-B".to_string(),
                contract: "SYN-MET".to_string(),
                side: Side::Sell,
                quantity: "2".to_string(),
                price: "2480".to_string(),
                commission: Some("0.75".to_string()),
                fee: Some("0.35".to_string()),
            },
            NewFillInput {
                fill_id: "B-M2".to_string(),
                order_id: None,
                sequence: Some(2),
                timestamp_utc: "2026-01-08T16:20:00Z".to_string(),
                account_id: "DEMO-B".to_string(),
                contract: "SYN-MET".to_string(),
                side: Side::Buy,
                quantity: "2".to_string(),
                price: "2474".to_string(),
                commission: Some("0.75".to_string()),
                fee: Some("0.35".to_string()),
            },
        ])
        .expect("insert multi-account fills");

    let recalc = store.recalculate_all().expect("recalculate all");
    assert_eq!(recalc.trades.len(), 5);

    // Paginate 2 per page (default sort: openedAt DESC).
    let p1 = store
        .query_trades(&TradeLogQuery {
            page: 1,
            page_size: 2,
            ..Default::default()
        })
        .expect("page 1");
    assert_eq!(p1.total_items, 5);
    assert_eq!(p1.total_pages, 3);
    assert!(!p1.has_previous_page);
    assert!(p1.has_next_page);
    assert_eq!(p1.account_ids, vec!["DEMO-A", "DEMO-B", "PAPER-A"]);
    assert_eq!(p1.instruments, vec!["SYN-IDX", "SYN-MET"]);
    assert_eq!(p1.items.len(), 2);
    assert_eq!(p1.items[0].account_id, "DEMO-B");
    assert_eq!(p1.items[0].contract, "SYN-MET");
    assert_eq!(p1.items[0].execution_count, 2);
    assert_eq!(p1.items[1].account_id, "DEMO-A");
    assert_eq!(p1.items[1].contract, "SYN-MET");

    let p2 = store
        .query_trades(&TradeLogQuery {
            page: 2,
            page_size: 2,
            ..Default::default()
        })
        .expect("page 2");
    assert!(p2.has_previous_page);
    assert!(p2.has_next_page);
    assert_eq!(p2.items.len(), 2);
    assert_eq!(p2.items[0].account_id, "PAPER-A");
    assert_eq!(p2.items[0].execution_count, 1);
    assert_eq!(p2.items[1].account_id, "DEMO-A");
    assert_eq!(p2.items[1].contract, "SYN-IDX");

    let p3 = store
        .query_trades(&TradeLogQuery {
            page: 3,
            page_size: 2,
            ..Default::default()
        })
        .expect("page 3");
    assert!(p3.has_previous_page);
    assert!(!p3.has_next_page);
    assert_eq!(p3.items.len(), 1);
    assert_eq!(p3.items[0].account_id, "DEMO-B");
    assert_eq!(p3.items[0].contract, "SYN-IDX");

    // Page beyond total_pages returns empty items without panicking.
    let p4 = store
        .query_trades(&TradeLogQuery {
            page: 4,
            page_size: 2,
            ..Default::default()
        })
        .expect("page 4");
    assert!(p4.items.is_empty());
    assert!(p4.has_previous_page);
    assert!(!p4.has_next_page);

    // Every trade across pages is unique and accounts are never merged.
    let collected_ids: BTreeSet<String> = p1
        .items
        .iter()
        .chain(&p2.items)
        .chain(&p3.items)
        .map(|t| t.trade_id.clone())
        .collect();
    assert_eq!(collected_ids.len(), 5);
}

#[test]
fn filters_by_account_instrument_root_symbol_status_and_utc_date_bounds() {
    let (_dir, _db_path, mut store) = open_temp_store();

    create_account(&mut store, "DEMO-A", "Demo Primary", AccountKind::Demo);
    create_account(&mut store, "DEMO-B", "Demo Secondary", AccountKind::Demo);
    create_instrument(&mut store, "SYN-IDX-H26", "SYN-IDX", "USD", "5");
    create_instrument(&mut store, "SYN-IDX-M26", "SYN-IDX", "USD", "5");
    create_instrument(&mut store, "SYN-EQ", "SYN-EQ", "USD", "1");

    store
        .insert_fills(&[
            // 2026-01-05T00:00:00Z — DEMO-A SYN-IDX-H26 (closed)
            NewFillInput {
                fill_id: "F-1".to_string(),
                order_id: None,
                sequence: Some(1),
                timestamp_utc: "2026-01-05T00:00:00Z".to_string(),
                account_id: "DEMO-A".to_string(),
                contract: "SYN-IDX-H26".to_string(),
                side: Side::Buy,
                quantity: "1".to_string(),
                price: "4200".to_string(),
                commission: Some("0.50".to_string()),
                fee: Some("0.25".to_string()),
            },
            NewFillInput {
                fill_id: "F-2".to_string(),
                order_id: None,
                sequence: Some(2),
                timestamp_utc: "2026-01-05T01:00:00Z".to_string(),
                account_id: "DEMO-A".to_string(),
                contract: "SYN-IDX-H26".to_string(),
                side: Side::Sell,
                quantity: "1".to_string(),
                price: "4202".to_string(),
                commission: Some("0.50".to_string()),
                fee: Some("0.25".to_string()),
            },
            // 2026-01-05T23:59:59.999999999Z — DEMO-B SYN-IDX-M26 (open)
            NewFillInput {
                fill_id: "F-3".to_string(),
                order_id: None,
                sequence: Some(1),
                timestamp_utc: "2026-01-05T23:59:59.999999999Z".to_string(),
                account_id: "DEMO-B".to_string(),
                contract: "SYN-IDX-M26".to_string(),
                side: Side::Sell,
                quantity: "2".to_string(),
                price: "4210".to_string(),
                commission: Some("1.00".to_string()),
                fee: Some("0.50".to_string()),
            },
            // 2026-01-06T00:00:00Z — DEMO-A SYN-EQ (closed)
            NewFillInput {
                fill_id: "F-4".to_string(),
                order_id: None,
                sequence: Some(1),
                timestamp_utc: "2026-01-06T00:00:00Z".to_string(),
                account_id: "DEMO-A".to_string(),
                contract: "SYN-EQ".to_string(),
                side: Side::Buy,
                quantity: "10".to_string(),
                price: "120".to_string(),
                commission: Some("0.50".to_string()),
                fee: Some("0.10".to_string()),
            },
            NewFillInput {
                fill_id: "F-5".to_string(),
                order_id: None,
                sequence: Some(2),
                timestamp_utc: "2026-01-06T02:00:00Z".to_string(),
                account_id: "DEMO-A".to_string(),
                contract: "SYN-EQ".to_string(),
                side: Side::Sell,
                quantity: "10".to_string(),
                price: "122".to_string(),
                commission: Some("0.50".to_string()),
                fee: Some("0.10".to_string()),
            },
        ])
        .expect("insert filter test fills");

    store.recalculate_all().expect("recalculate");

    // Account filter
    let only_demo_a = store
        .query_trades(&TradeLogQuery {
            account_id: Some("DEMO-A".to_string()),
            ..Default::default()
        })
        .expect("filter DEMO-A");
    assert_eq!(only_demo_a.total_items, 2);
    assert!(only_demo_a.items.iter().all(|t| t.account_id == "DEMO-A"));

    // Instrument filter by root symbol matches both SYN-IDX-H26 and SYN-IDX-M26.
    let by_root = store
        .query_trades(&TradeLogQuery {
            instrument: Some("SYN-IDX".to_string()),
            ..Default::default()
        })
        .expect("filter root SYN-IDX");
    assert_eq!(by_root.total_items, 2);
    assert_eq!(by_root.instruments, vec!["SYN-IDX-H26", "SYN-IDX-M26"]);

    // Instrument filter by exact contract symbol matches only SYN-IDX-H26.
    let by_contract = store
        .query_trades(&TradeLogQuery {
            instrument: Some("SYN-IDX-H26".to_string()),
            ..Default::default()
        })
        .expect("filter contract SYN-IDX-H26");
    assert_eq!(by_contract.total_items, 1);
    assert_eq!(by_contract.items[0].contract, "SYN-IDX-H26");

    // Status filter
    let open_only = store
        .query_trades(&TradeLogQuery {
            status: Some(TradeStatus::Open),
            ..Default::default()
        })
        .expect("filter open");
    assert_eq!(open_only.total_items, 1);
    assert_eq!(open_only.items[0].account_id, "DEMO-B");

    // UTC calendar date range YYYY-MM-DD includes both 00:00:00Z and 23:59:59.999999999Z, excludes next day 00:00:00Z.
    let day_jan_5 = store
        .query_trades(&TradeLogQuery {
            date_from: Some("2026-01-05".to_string()),
            date_to: Some("2026-01-05".to_string()),
            ..Default::default()
        })
        .expect("filter 2026-01-05");
    assert_eq!(day_jan_5.total_items, 2);
    assert_eq!(day_jan_5.account_ids, vec!["DEMO-A", "DEMO-B"]);

    // Exact nanosecond RFC 3339 UTC range excludes 23:59:59.999999999Z when date_to is 23:59:59.999999998Z.
    let exact_ns = store
        .query_trades(&TradeLogQuery {
            date_from: Some("2026-01-05T00:00:00Z".to_string()),
            date_to: Some("2026-01-05T23:59:59.999999998Z".to_string()),
            ..Default::default()
        })
        .expect("filter exact ns");
    assert_eq!(exact_ns.total_items, 1);
    assert_eq!(exact_ns.items[0].contract, "SYN-IDX-H26");

    // Combined filters: account + root instrument + date.
    let combined = store
        .query_trades(&TradeLogQuery {
            account_id: Some("DEMO-B".to_string()),
            instrument: Some("SYN-IDX".to_string()),
            date_from: Some("2026-01-05".to_string()),
            date_to: Some("2026-01-05".to_string()),
            ..Default::default()
        })
        .expect("combined filter");
    assert_eq!(combined.total_items, 1);
    assert_eq!(combined.items[0].contract, "SYN-IDX-M26");
}

#[test]
fn sorts_by_exact_base10_decimals_with_unknown_and_not_calculable_last() {
    let (_dir, _db_path, mut store) = open_temp_store();

    create_account(&mut store, "DEMO-A", "Demo Primary", AccountKind::Demo);
    create_instrument(&mut store, "SYN-A", "SYN-A", "USD", "1");
    create_instrument(&mut store, "SYN-B", "SYN-B", "USD", "1");
    create_instrument(&mut store, "SYN-C", "SYN-C", "USD", "1");
    create_instrument(&mut store, "SYN-D", "SYN-D", "USD", "1");
    create_instrument(&mut store, "SYN-E", "SYN-E", "USD", "1");

    store
        .insert_fills(&[
            // SYN-A: gross = 100, cost = 10, net = 90, risk = 30 -> R = 3
            NewFillInput {
                fill_id: "A1".to_string(),
                order_id: None,
                sequence: Some(1),
                timestamp_utc: "2026-01-05T10:00:00Z".to_string(),
                account_id: "DEMO-A".to_string(),
                contract: "SYN-A".to_string(),
                side: Side::Buy,
                quantity: "1".to_string(),
                price: "100".to_string(),
                commission: Some("5".to_string()),
                fee: Some("0".to_string()),
            },
            NewFillInput {
                fill_id: "A2".to_string(),
                order_id: None,
                sequence: Some(2),
                timestamp_utc: "2026-01-05T10:10:00Z".to_string(),
                account_id: "DEMO-A".to_string(),
                contract: "SYN-A".to_string(),
                side: Side::Sell,
                quantity: "1".to_string(),
                price: "200".to_string(),
                commission: Some("5".to_string()),
                fee: Some("0".to_string()),
            },
            // SYN-B: gross = 20 (lexicographically > "100"!), cost = 2, net = 18, risk = 18 -> R = 1
            NewFillInput {
                fill_id: "B1".to_string(),
                order_id: None,
                sequence: Some(1),
                timestamp_utc: "2026-01-05T11:00:00Z".to_string(),
                account_id: "DEMO-A".to_string(),
                contract: "SYN-B".to_string(),
                side: Side::Buy,
                quantity: "10".to_string(),
                price: "10".to_string(),
                commission: Some("1".to_string()),
                fee: Some("0".to_string()),
            },
            NewFillInput {
                fill_id: "B2".to_string(),
                order_id: None,
                sequence: Some(2),
                timestamp_utc: "2026-01-05T11:10:00Z".to_string(),
                account_id: "DEMO-A".to_string(),
                contract: "SYN-B".to_string(),
                side: Side::Sell,
                quantity: "10".to_string(),
                price: "12".to_string(),
                commission: Some("1".to_string()),
                fee: Some("0".to_string()),
            },
            // SYN-C: gross = -5, cost = 1, net = -6, risk = 0 -> R = NotCalculable
            NewFillInput {
                fill_id: "C1".to_string(),
                order_id: None,
                sequence: Some(1),
                timestamp_utc: "2026-01-05T12:00:00Z".to_string(),
                account_id: "DEMO-A".to_string(),
                contract: "SYN-C".to_string(),
                side: Side::Sell,
                quantity: "5".to_string(),
                price: "50".to_string(),
                commission: Some("0.5".to_string()),
                fee: Some("0".to_string()),
            },
            NewFillInput {
                fill_id: "C2".to_string(),
                order_id: None,
                sequence: Some(2),
                timestamp_utc: "2026-01-05T12:10:00Z".to_string(),
                account_id: "DEMO-A".to_string(),
                contract: "SYN-C".to_string(),
                side: Side::Buy,
                quantity: "5".to_string(),
                price: "51".to_string(),
                commission: Some("0.5".to_string()),
                fee: Some("0".to_string()),
            },
            // SYN-D: gross = 50, missing fee -> cost = Unknown, net = Unknown, risk = 10 -> R = Unknown
            NewFillInput {
                fill_id: "D1".to_string(),
                order_id: None,
                sequence: Some(1),
                timestamp_utc: "2026-01-05T13:00:00Z".to_string(),
                account_id: "DEMO-A".to_string(),
                contract: "SYN-D".to_string(),
                side: Side::Buy,
                quantity: "2".to_string(),
                price: "100".to_string(),
                commission: Some("1".to_string()),
                fee: None,
            },
            NewFillInput {
                fill_id: "D2".to_string(),
                order_id: None,
                sequence: Some(2),
                timestamp_utc: "2026-01-05T13:10:00Z".to_string(),
                account_id: "DEMO-A".to_string(),
                contract: "SYN-D".to_string(),
                side: Side::Sell,
                quantity: "2".to_string(),
                price: "125".to_string(),
                commission: Some("1".to_string()),
                fee: Some("0.5".to_string()),
            },
            // SYN-E: open trade (closed_at = None, gross = 0, cost = 0, net = 0, R = NotCalculable)
            NewFillInput {
                fill_id: "E1".to_string(),
                order_id: None,
                sequence: Some(1),
                timestamp_utc: "2026-01-05T14:00:00Z".to_string(),
                account_id: "DEMO-A".to_string(),
                contract: "SYN-E".to_string(),
                side: Side::Buy,
                quantity: "3".to_string(),
                price: "100".to_string(),
                commission: Some("0.5".to_string()),
                fee: Some("0.25".to_string()),
            },
        ])
        .expect("insert sort fills");

    let initial_sort = store.recalculate_all().expect("initial recalc");
    let id_for = |contract: &str| {
        TradeIdentity::from_trade(
            initial_sort
                .trades
                .iter()
                .find(|t| t.contract == contract)
                .expect("trade exists"),
        )
        .expect("trade identity")
    };

    store
        .upsert_trade_risk(&TradeRiskInput {
            expected_identity: id_for("SYN-A"),
            initial_risk: Some("30".to_string()),
        })
        .expect("risk A");
    store
        .upsert_trade_risk(&TradeRiskInput {
            expected_identity: id_for("SYN-B"),
            initial_risk: Some("18".to_string()),
        })
        .expect("risk B");
    store
        .upsert_trade_risk(&TradeRiskInput {
            expected_identity: id_for("SYN-D"),
            initial_risk: Some("10".to_string()),
        })
        .expect("risk D");
    store.recalculate_all().expect("recalc with risks");

    // Gross P&L DESC: 100 (SYN-A), 50 (SYN-D), 20 (SYN-B), 0 (SYN-E), -5 (SYN-C)
    let gross_desc = store
        .query_trades(&TradeLogQuery {
            sort_by: TradeSortField::RealizedGrossPnl,
            sort_direction: SortDirection::Desc,
            ..Default::default()
        })
        .expect("gross desc");
    let gross_contracts: Vec<&str> = gross_desc
        .items
        .iter()
        .map(|t| t.contract.as_str())
        .collect();
    assert_eq!(
        gross_contracts,
        vec!["SYN-A", "SYN-D", "SYN-B", "SYN-E", "SYN-C"]
    );

    // Net P&L ASC: -6 (SYN-C), 0 (SYN-E), 18 (SYN-B), 90 (SYN-A), Unknown (SYN-D last!)
    let net_asc = store
        .query_trades(&TradeLogQuery {
            sort_by: TradeSortField::RealizedNetPnl,
            sort_direction: SortDirection::Asc,
            ..Default::default()
        })
        .expect("net asc");
    let net_asc_contracts: Vec<&str> = net_asc.items.iter().map(|t| t.contract.as_str()).collect();
    assert_eq!(
        net_asc_contracts,
        vec!["SYN-C", "SYN-E", "SYN-B", "SYN-A", "SYN-D"]
    );

    // Net P&L DESC: 90 (SYN-A), 18 (SYN-B), 0 (SYN-E), -6 (SYN-C), Unknown (SYN-D STILL last!)
    let net_desc = store
        .query_trades(&TradeLogQuery {
            sort_by: TradeSortField::RealizedNetPnl,
            sort_direction: SortDirection::Desc,
            ..Default::default()
        })
        .expect("net desc");
    let net_desc_contracts: Vec<&str> =
        net_desc.items.iter().map(|t| t.contract.as_str()).collect();
    assert_eq!(
        net_desc_contracts,
        vec!["SYN-A", "SYN-B", "SYN-E", "SYN-C", "SYN-D"]
    );

    // R-Multiple ASC: 1 (SYN-B), 3 (SYN-A), Unknown (SYN-D), NotCalculable (SYN-C, SYN-E)
    let r_asc = store
        .query_trades(&TradeLogQuery {
            sort_by: TradeSortField::RMultiple,
            sort_direction: SortDirection::Asc,
            ..Default::default()
        })
        .expect("r asc");
    let r_asc_contracts: Vec<&str> = r_asc.items.iter().map(|t| t.contract.as_str()).collect();
    assert_eq!(
        r_asc_contracts,
        vec!["SYN-B", "SYN-A", "SYN-D", "SYN-C", "SYN-E"]
    );

    // R-Multiple DESC: 3 (SYN-A), 1 (SYN-B), Unknown (SYN-D), NotCalculable (SYN-C, SYN-E)
    let r_desc = store
        .query_trades(&TradeLogQuery {
            sort_by: TradeSortField::RMultiple,
            sort_direction: SortDirection::Desc,
            ..Default::default()
        })
        .expect("r desc");
    let r_desc_contracts: Vec<&str> = r_desc.items.iter().map(|t| t.contract.as_str()).collect();
    assert_eq!(
        r_desc_contracts,
        vec!["SYN-A", "SYN-B", "SYN-D", "SYN-C", "SYN-E"]
    );

    // ClosedAt ASC & DESC: open trade SYN-E (closed_at = None) is ALWAYS last.
    for dir in [SortDirection::Asc, SortDirection::Desc] {
        let closed_sorted = store
            .query_trades(&TradeLogQuery {
                sort_by: TradeSortField::ClosedAt,
                sort_direction: dir,
                ..Default::default()
            })
            .expect("closed_at sort");
        assert_eq!(
            closed_sorted.items.last().expect("last").contract,
            "SYN-E",
            "open trade must always sort last by closedAt ({dir:?})"
        );
    }

    // EntryQuantity DESC: 10 (SYN-B), 5 (SYN-C), 3 (SYN-E), 2 (SYN-D), 1 (SYN-A)
    let qty_desc = store
        .query_trades(&TradeLogQuery {
            sort_by: TradeSortField::EntryQuantity,
            sort_direction: SortDirection::Desc,
            ..Default::default()
        })
        .expect("qty desc");
    let qty_contracts: Vec<&str> = qty_desc.items.iter().map(|t| t.contract.as_str()).collect();
    assert_eq!(
        qty_contracts,
        vec!["SYN-B", "SYN-C", "SYN-E", "SYN-D", "SYN-A"]
    );

    // Side & Status sorts work deterministically.
    let side_desc = store
        .query_trades(&TradeLogQuery {
            sort_by: TradeSortField::Side,
            sort_direction: SortDirection::Desc,
            ..Default::default()
        })
        .expect("side desc");
    assert_eq!(side_desc.items[0].side, PositionSide::Short);

    let status_desc = store
        .query_trades(&TradeLogQuery {
            sort_by: TradeSortField::Status,
            sort_direction: SortDirection::Desc,
            ..Default::default()
        })
        .expect("status desc");
    assert_eq!(status_desc.items[0].status, TradeStatus::Open);
}

#[test]
fn get_trade_returns_full_executions_pnl_costs_and_r_and_queries_stay_strictly_readonly() {
    let (_dir, db_path, mut store) = open_temp_store();

    create_account(&mut store, "DEMO-A", "Demo Primary", AccountKind::Demo);
    create_instrument(&mut store, "SYN-REV", "SYN-REV", "USD", "1");

    // Reversal trade: Buy 2 @ 100, Sell 3 @ 104, Buy 1 @ 101.
    store
        .insert_fills(&[
            NewFillInput {
                fill_id: "R-1".to_string(),
                order_id: Some("O-1".to_string()),
                sequence: Some(1),
                timestamp_utc: "2026-01-05T14:30:00Z".to_string(),
                account_id: "DEMO-A".to_string(),
                contract: "SYN-REV".to_string(),
                side: Side::Buy,
                quantity: "2".to_string(),
                price: "100".to_string(),
                commission: Some("0.12".to_string()),
                fee: Some("0.08".to_string()),
            },
            NewFillInput {
                fill_id: "R-2".to_string(),
                order_id: Some("O-2".to_string()),
                sequence: Some(2),
                timestamp_utc: "2026-01-05T14:31:00Z".to_string(),
                account_id: "DEMO-A".to_string(),
                contract: "SYN-REV".to_string(),
                side: Side::Sell,
                quantity: "3".to_string(),
                price: "104".to_string(),
                commission: Some("0.18".to_string()),
                fee: Some("0.12".to_string()),
            },
            NewFillInput {
                fill_id: "R-3".to_string(),
                order_id: Some("O-3".to_string()),
                sequence: Some(3),
                timestamp_utc: "2026-01-05T14:32:00Z".to_string(),
                account_id: "DEMO-A".to_string(),
                contract: "SYN-REV".to_string(),
                side: Side::Buy,
                quantity: "1".to_string(),
                price: "101".to_string(),
                commission: Some("0.06".to_string()),
                fee: Some("0.04".to_string()),
            },
        ])
        .expect("insert reversal fills");

    let initial_rev = store.recalculate_all().expect("initial recalc");
    store
        .upsert_trade_risk(&TradeRiskInput {
            expected_identity: TradeIdentity::from_trade(&initial_rev.trades[0])
                .expect("R-1 identity"),
            initial_risk: Some("2.00".to_string()),
        })
        .expect("upsert risk");
    let expected = store.recalculate_all().expect("recalc with risk");
    assert_eq!(expected.trades.len(), 2);

    let changes_before = store.total_changes();
    let page = store
        .query_trades(&TradeLogQuery {
            sort_by: TradeSortField::OpenedAt,
            sort_direction: SortDirection::Asc,
            ..Default::default()
        })
        .expect("query trades");
    assert_eq!(page.total_items, 2);

    for (idx, expected_trade) in expected.trades.iter().enumerate() {
        let fetched = store
            .get_trade(&page.items[idx].trade_id)
            .expect("get trade")
            .expect("trade exists");
        assert_eq!(&fetched, expected_trade);
        assert_eq!(fetched.legs.len(), 2);
    }
    assert_eq!(
        store.get_trade("NO-SUCH-TRADE").expect("missing trade"),
        None
    );
    assert_eq!(
        store.total_changes(),
        changes_before,
        "query_trades and get_trade must perform zero writes"
    );

    drop(store);

    // Phase 7 open_readonly must also support query_trades and get_trade without touching bytes or sidecars.
    let bytes_before = fs::read(&db_path).expect("read bytes before");
    let hash_before = sha256_hex(&bytes_before);
    assert!(!wal_sidecars_exist(&db_path));

    let readonly = JournalStore::open_readonly(&db_path).expect("open readonly");
    let ro_page = readonly
        .query_trades(&TradeLogQuery::default())
        .expect("readonly query");
    assert_eq!(ro_page.total_items, 2);
    let ro_detail = readonly
        .get_trade(&expected.trades[0].trade_id)
        .expect("readonly detail")
        .expect("exists");
    assert_eq!(ro_detail, expected.trades[0]);
    assert_eq!(ro_detail.realized_gross_pnl, dec("8"));
    assert_eq!(ro_detail.realized_cost, MonetaryAmount::Known(dec("0.4")));
    assert_eq!(
        ro_detail.realized_net_pnl,
        MonetaryAmount::Known(dec("7.6"))
    );
    assert_eq!(ro_detail.r_multiple, RMultiple::Calculated(dec("3.8")));
    drop(readonly);

    let bytes_after = fs::read(&db_path).expect("read bytes after");
    assert_eq!(sha256_hex(&bytes_after), hash_before);
    assert_eq!(bytes_after, bytes_before);
    assert!(!wal_sidecars_exist(&db_path));
}

#[test]
fn rejects_invalid_query_parameters_with_structured_errors() {
    let (_dir, _db_path, store) = open_temp_store();

    assert!(matches!(
        store.query_trades(&TradeLogQuery {
            page: 0,
            ..Default::default()
        }),
        Err(StorageError::Validation { field: "page", .. })
    ));
    assert!(matches!(
        store.query_trades(&TradeLogQuery {
            page_size: 0,
            ..Default::default()
        }),
        Err(StorageError::Validation {
            field: "page_size",
            ..
        })
    ));
    assert!(matches!(
        store.query_trades(&TradeLogQuery {
            page_size: MAX_TRADE_LOG_PAGE_SIZE + 1,
            ..Default::default()
        }),
        Err(StorageError::Validation {
            field: "page_size",
            ..
        })
    ));
    assert!(matches!(
        store.query_trades(&TradeLogQuery {
            date_from: Some("2026-02-29".to_string()),
            ..Default::default()
        }),
        Err(StorageError::TimestampParse {
            field: "date_from",
            ..
        })
    ));
    assert!(matches!(
        store.query_trades(&TradeLogQuery {
            date_to: Some("2026-01-05T14:30:00+02:00".to_string()),
            ..Default::default()
        }),
        Err(StorageError::TimestampParse {
            field: "date_to",
            ..
        })
    ));
    assert!(matches!(
        store.query_trades(&TradeLogQuery {
            date_from: Some("2026-01-10".to_string()),
            date_to: Some("2026-01-05".to_string()),
            ..Default::default()
        }),
        Err(StorageError::Validation {
            field: "date_from",
            ..
        })
    ));
    assert!(matches!(
        store.query_trades(&TradeLogQuery {
            account_id: Some("   ".to_string()),
            ..Default::default()
        }),
        Err(StorageError::Validation {
            field: "account_id",
            ..
        })
    ));
    assert!(matches!(
        store.get_trade("  "),
        Err(StorageError::Validation {
            field: "trade_id",
            ..
        })
    ));

    let bad_json = serde_json::json!({
        "page": 1,
        "unknownFilter": "bad"
    });
    assert!(
        serde_json::from_value::<TradeLogQuery>(bad_json).is_err(),
        "TradeLogQuery must reject unknown fields"
    );
}

#[test]
fn seeded_demo_dataset_queries_and_details_match_calc_engine_verbatim() {
    let (_dir, db_path, mut store) = open_temp_store();
    let dataset = generate_default_dataset();

    for account in &dataset.accounts {
        let kind = match account.kind {
            DemoAccountKind::Demo => AccountKind::Demo,
            DemoAccountKind::Paper => AccountKind::Paper,
        };
        store
            .create_account(&CreateAccountInput {
                account_id: account.account_id.clone(),
                display_name: account.label.clone(),
                account_kind: kind,
                base_currency: account.currency.clone(),
                broker: Some("Synthetic Demo".to_string()),
                notes: None,
            })
            .expect("create demo account");
    }

    for inst in &dataset.instruments {
        let asset_class = match inst.asset_class {
            DemoAssetClass::SyntheticFuture => AssetClass::Future,
            DemoAssetClass::SyntheticCommodity => AssetClass::Commodity,
            DemoAssetClass::SyntheticEquity => AssetClass::Equity,
        };
        let multiplier = Decimal::new(inst.point_value_cents, 2).to_string();
        let tick_size = Decimal::new(inst.tick_size_cents, 2).to_string();
        store
            .create_instrument(&CreateInstrumentInput {
                symbol: inst.symbol.clone(),
                root_symbol: Some(inst.symbol.clone()),
                name: inst.name.clone(),
                asset_class,
                currency: inst.currency.clone(),
                multiplier,
                tick_size: Some(tick_size),
            })
            .expect("create demo instrument");
    }

    let fill_inputs: Vec<NewFillInput> = dataset
        .fills
        .iter()
        .enumerate()
        .map(|(idx, fill)| NewFillInput {
            fill_id: fill.fill_id.clone(),
            order_id: Some(fill.order_id.clone()),
            sequence: Some(u64::try_from(idx + 1).expect("seq")),
            timestamp_utc: fill.timestamp_utc.clone(),
            account_id: fill.account_id.clone(),
            contract: fill.instrument.clone(),
            side: match fill.side {
                DemoSide::Buy => Side::Buy,
                DemoSide::Sell => Side::Sell,
            },
            quantity: Decimal::from(fill.fill_quantity).to_string(),
            price: Decimal::new(fill.price_cents, 2).to_string(),
            commission: Some(Decimal::new(fill.commission_cents, 2).to_string()),
            fee: fill.fee_cents.map(|c| Decimal::new(c, 2).to_string()),
        })
        .collect();
    store.insert_fills(&fill_inputs).expect("insert demo fills");

    let initial = store.recalculate_all().expect("recalculate demo");
    assert!(initial.trades.len() >= 6);

    // Attach risk to the first known-cost trade and the first missing-cost trade to exercise all R states.
    if let Some(known_trade) = initial.trades.iter().find(|t| !t.has_missing_cost) {
        store
            .upsert_trade_risk(&TradeRiskInput {
                expected_identity: TradeIdentity::from_trade(known_trade).expect("known id"),
                initial_risk: Some("50.00".to_string()),
            })
            .expect("set known trade risk");
    }
    if let Some(missing_trade) = initial.trades.iter().find(|t| t.has_missing_cost) {
        store
            .upsert_trade_risk(&TradeRiskInput {
                expected_identity: TradeIdentity::from_trade(missing_trade).expect("missing id"),
                initial_risk: Some("50.00".to_string()),
            })
            .expect("set missing cost trade risk");
    }

    let final_calc = store
        .recalculate_all()
        .expect("recalculate demo with risks");

    // Walk all pages with page_size = 3 and verify every entry + detail matches filljournal-calc verbatim.
    let mut page_num = 1_u32;
    let mut seen_ids = BTreeSet::new();
    loop {
        let page = store
            .query_trades(&TradeLogQuery {
                page: page_num,
                page_size: 3,
                ..Default::default()
            })
            .expect("query demo page");
        assert_eq!(page.account_ids, vec!["DEMO-A", "DEMO-B", "PAPER-A"]);
        for entry in &page.items {
            assert!(seen_ids.insert(entry.trade_id.clone()));
            let detail = store
                .get_trade(&entry.trade_id)
                .expect("get demo detail")
                .expect("detail exists");
            let calc_trade = final_calc
                .trades
                .iter()
                .find(|t| t.trade_id == entry.trade_id)
                .expect("calc trade");
            assert_eq!(&detail, calc_trade);
            assert_eq!(
                entry.execution_count,
                u64::try_from(calc_trade.legs.len()).expect("len")
            );
        }
        if !page.has_next_page {
            break;
        }
        page_num += 1;
    }
    assert_eq!(seen_ids.len(), final_calc.trades.len());

    // Verify zero REAL columns exist in the SQLite schema.
    drop(store);
    let raw = Connection::open_with_flags(&db_path, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .expect("open raw readonly");
    let mut tbl_stmt = raw
        .prepare(
            "SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%';",
        )
        .expect("tables");
    let tables: Vec<String> = tbl_stmt
        .query_map([], |row| row.get(0))
        .expect("query tables")
        .map(|r| r.expect("table"))
        .collect();
    for table in tables {
        let mut info = raw
            .prepare(&format!("PRAGMA table_info({table});"))
            .expect("table_info");
        let types: Vec<String> = info
            .query_map([], |row| row.get(2))
            .expect("col types")
            .map(|r| r.expect("col type"))
            .collect();
        for col_type in types {
            let upper = col_type.to_ascii_uppercase();
            assert!(!upper.contains("REAL") && !upper.contains("FLOA") && !upper.contains("DOUB"));
        }
    }
}

#[test]
fn instrument_multiplier_and_risk_updates_recalculate_stored_trades_atomically() {
    let (_dir, _db_path, mut store) = open_temp_store();

    create_account(&mut store, "DEMO-A", "Demo Primary", AccountKind::Demo);
    create_account(&mut store, "DEMO-B", "Demo Secondary", AccountKind::Demo);
    create_instrument(&mut store, "SYN-IDX", "SYN-IDX", "USD", "5");
    create_instrument(&mut store, "SYN-MET", "SYN-MET", "USD", "2");

    // Buy 1 SYN-IDX @ 100, sell 1 @ 110 -> multiplier 5 gives gross P&L = 50.
    store
        .insert_fills(&[
            NewFillInput {
                fill_id: "A-1".to_string(),
                order_id: None,
                sequence: Some(1),
                timestamp_utc: "2026-01-05T14:30:00Z".to_string(),
                account_id: "DEMO-A".to_string(),
                contract: "SYN-IDX".to_string(),
                side: Side::Buy,
                quantity: "1".to_string(),
                price: "100".to_string(),
                commission: Some("0".to_string()),
                fee: Some("0".to_string()),
            },
            NewFillInput {
                fill_id: "A-2".to_string(),
                order_id: None,
                sequence: Some(2),
                timestamp_utc: "2026-01-05T14:35:00Z".to_string(),
                account_id: "DEMO-A".to_string(),
                contract: "SYN-IDX".to_string(),
                side: Side::Sell,
                quantity: "1".to_string(),
                price: "110".to_string(),
                commission: Some("0".to_string()),
                fee: Some("0".to_string()),
            },
            // Unrelated trade on DEMO-B / SYN-MET (gross = 20)
            NewFillInput {
                fill_id: "B-1".to_string(),
                order_id: None,
                sequence: Some(1),
                timestamp_utc: "2026-01-05T14:30:00Z".to_string(),
                account_id: "DEMO-B".to_string(),
                contract: "SYN-MET".to_string(),
                side: Side::Buy,
                quantity: "1".to_string(),
                price: "50".to_string(),
                commission: Some("0".to_string()),
                fee: Some("0".to_string()),
            },
            NewFillInput {
                fill_id: "B-2".to_string(),
                order_id: None,
                sequence: Some(2),
                timestamp_utc: "2026-01-05T14:35:00Z".to_string(),
                account_id: "DEMO-B".to_string(),
                contract: "SYN-MET".to_string(),
                side: Side::Sell,
                quantity: "1".to_string(),
                price: "60".to_string(),
                commission: Some("0".to_string()),
                fee: Some("0".to_string()),
            },
        ])
        .expect("insert fills");
    store.recalculate_all().expect("initial recalc");

    let anchor_a = TradeRiskAnchor {
        account_id: "DEMO-A".to_string(),
        contract: "SYN-IDX".to_string(),
        opening_fill_id: "A-1".to_string(),
    };
    let before = store
        .get_trade_by_anchor(&anchor_a)
        .expect("get before")
        .expect("trade A exists");
    assert_eq!(before.realized_gross_pnl, dec("50"));
    assert_eq!(before.realized_net_pnl, MonetaryAmount::Known(dec("50")));

    // Update multiplier from 5 to 10 WITHOUT calling recalculate_all().
    // Stored trades must immediately reflect gross/net P&L = 100 in the same transaction.
    store
        .update_instrument(&UpdateInstrumentInput {
            symbol: "SYN-IDX".to_string(),
            root_symbol: "SYN-IDX-ROOT".to_string(),
            name: "Synthetic Index Updated".to_string(),
            asset_class: AssetClass::Future,
            currency: "EUR".to_string(),
            multiplier: "10".to_string(),
            tick_size: Some("0.25".to_string()),
        })
        .expect("update multiplier, root_symbol, and currency");

    let log_after = store
        .query_trades(&TradeLogQuery {
            account_id: Some("DEMO-A".to_string()),
            ..Default::default()
        })
        .expect("query after instrument update");
    assert_eq!(log_after.total_items, 1);
    assert_eq!(log_after.items[0].realized_gross_pnl, dec("100"));
    assert_eq!(
        log_after.items[0].realized_net_pnl,
        MonetaryAmount::Known(dec("100"))
    );
    assert_eq!(log_after.items[0].contract_multiplier, dec("10"));
    assert_eq!(log_after.items[0].instrument, "SYN-IDX-ROOT");
    assert_eq!(log_after.items[0].currency, "EUR");

    let detail_after = store
        .get_trade_by_anchor(&anchor_a)
        .expect("detail after")
        .expect("trade exists");
    assert_eq!(detail_after.realized_gross_pnl, dec("100"));
    assert_eq!(detail_after.currency, "EUR");

    // Unrelated account DEMO-B was unaffected.
    let demo_b = store
        .query_trades(&TradeLogQuery {
            account_id: Some("DEMO-B".to_string()),
            ..Default::default()
        })
        .expect("query DEMO-B");
    assert_eq!(demo_b.items[0].realized_gross_pnl, dec("20"));

    let identity_a_eur = TradeIdentity::from_trade(&detail_after).expect("identity EUR");
    assert_eq!(log_after.items[0].trade_identity, identity_a_eur);

    // Upserting risk immediately updates stored trade R without a separate recalculate call.
    store
        .upsert_trade_risk(&TradeRiskInput {
            expected_identity: identity_a_eur.clone(),
            initial_risk: Some("50".to_string()),
        })
        .expect("set risk 50");
    let detail_r2 = store
        .get_trade_by_identity(&identity_a_eur)
        .expect("get r2")
        .expect("exists");
    assert_eq!(detail_r2.initial_risk, Some(dec("50")));
    assert_eq!(detail_r2.r_multiple, RMultiple::Calculated(dec("2")));

    // Editing risk to 25 immediately updates stored trade to 4R.
    store
        .upsert_trade_risk(&TradeRiskInput {
            expected_identity: identity_a_eur.clone(),
            initial_risk: Some("25".to_string()),
        })
        .expect("set risk 25");
    let detail_r4 = store
        .get_trade_by_identity(&identity_a_eur)
        .expect("get r4")
        .expect("exists");
    assert_eq!(detail_r4.initial_risk, Some(dec("25")));
    assert_eq!(detail_r4.r_multiple, RMultiple::Calculated(dec("4")));

    // Deleting risk immediately resets stored trade to NotCalculable.
    store
        .delete_trade_risk(&identity_a_eur)
        .expect("delete risk");
    let detail_cleared = store
        .get_trade_by_identity(&identity_a_eur)
        .expect("get cleared")
        .expect("exists");
    assert_eq!(detail_cleared.initial_risk, None);
    assert_eq!(detail_cleared.r_multiple, RMultiple::NotCalculable);
}

#[test]
fn get_trade_by_anchor_survives_renumbering_and_rejects_removed_trade_after_batch_undo() {
    let (_dir, db_path, mut store) = open_temp_store();

    create_account(&mut store, "DEMO-A", "Demo Primary", AccountKind::Demo);
    create_instrument(&mut store, "SYN-IDX", "SYN-IDX", "USD", "5");

    let mapping = CsvMappingProfile::from_json_str(
        &store
            .get_import_mapping("generic-executions-iso")
            .expect("get mapping")
            .expect("builtin mapping")
            .mapping_json,
    )
    .expect("parse mapping");
    let opts = ImportPreviewOptions::default();

    // Batch 1: first round trip opened by FILL-1 -> DEMO-A:SYN-IDX:1
    let csv_batch_1 = concat!(
        "fill_id,timestamp,account_id,contract,side,quantity,price,commission,fee\n",
        "FILL-1,2026-01-05T14:30:00Z,DEMO-A,SYN-IDX,buy,1,4200,0,0\n",
        "FILL-2,2026-01-05T14:35:00Z,DEMO-A,SYN-IDX,sell,1,4204,0,0\n",
    );
    let p1 = store
        .preview_csv_import(
            ImportInput::Bytes {
                label: "batch1.csv",
                bytes: csv_batch_1.as_bytes(),
            },
            &mapping,
            &opts,
        )
        .expect("preview batch 1");
    let exp1 = ImportConfirmationExpectation::from_preview(&p1).expect("expect 1");
    let c1 = store
        .confirm_csv_import(
            ImportInput::Bytes {
                label: "batch1.csv",
                bytes: csv_batch_1.as_bytes(),
            },
            &mapping,
            &opts,
            &exp1,
        )
        .expect("confirm batch 1");
    let batch1_id = c1.batch.expect("batch 1").batch_id;

    // Batch 2: second round trip opened by FILL-3 -> DEMO-A:SYN-IDX:2
    let csv_batch_2 = concat!(
        "fill_id,timestamp,account_id,contract,side,quantity,price,commission,fee\n",
        "FILL-3,2026-01-05T15:00:00Z,DEMO-A,SYN-IDX,buy,1,4210,0,0\n",
        "FILL-4,2026-01-05T15:10:00Z,DEMO-A,SYN-IDX,sell,1,4220,0,0\n",
    );
    let p2 = store
        .preview_csv_import(
            ImportInput::Bytes {
                label: "batch2.csv",
                bytes: csv_batch_2.as_bytes(),
            },
            &mapping,
            &opts,
        )
        .expect("preview batch 2");
    let exp2 = ImportConfirmationExpectation::from_preview(&p2).expect("expect 2");
    store
        .confirm_csv_import(
            ImportInput::Bytes {
                label: "batch2.csv",
                bytes: csv_batch_2.as_bytes(),
            },
            &mapping,
            &opts,
            &exp2,
        )
        .expect("confirm batch 2");

    let anchor_1 = TradeRiskAnchor {
        account_id: "DEMO-A".to_string(),
        contract: "SYN-IDX".to_string(),
        opening_fill_id: "FILL-1".to_string(),
    };
    let anchor_2 = TradeRiskAnchor {
        account_id: "DEMO-A".to_string(),
        contract: "SYN-IDX".to_string(),
        opening_fill_id: "FILL-3".to_string(),
    };

    assert_eq!(
        store
            .get_trade_by_anchor(&anchor_1)
            .expect("get anchor 1")
            .expect("trade 1")
            .trade_id,
        "DEMO-A:SYN-IDX:1"
    );
    assert_eq!(
        store
            .get_trade_by_anchor(&anchor_2)
            .expect("get anchor 2")
            .expect("trade 2")
            .trade_id,
        "DEMO-A:SYN-IDX:2"
    );

    // Undo Batch 1: Batch 2's trade (FILL-3) is renumbered to positional ID DEMO-A:SYN-IDX:1.
    store.undo_import_batch(&batch1_id).expect("undo batch 1");

    // Positional ID DEMO-A:SYN-IDX:1 now belongs to FILL-3, NOT FILL-1.
    let by_pos = store
        .get_trade("DEMO-A:SYN-IDX:1")
        .expect("get by pos")
        .expect("renumbered trade");
    assert_eq!(by_pos.legs[0].fill_id, "FILL-3");

    // Stable anchor lookup for removed FILL-1 returns None (never silently switches to FILL-3!).
    let changes_before = store.total_changes();
    assert_eq!(
        store.get_trade_by_anchor(&anchor_1).expect("anchor 1 gone"),
        None
    );
    // Stable anchor lookup for surviving FILL-3 resolves the renumbered trade cleanly.
    let surviving = store
        .get_trade_by_anchor(&anchor_2)
        .expect("anchor 2 survives")
        .expect("trade 2 exists");
    assert_eq!(surviving.trade_id, "DEMO-A:SYN-IDX:1");
    assert_eq!(surviving.legs[0].fill_id, "FILL-3");
    assert_eq!(surviving.realized_gross_pnl, dec("50"));
    assert_eq!(store.total_changes(), changes_before);

    // Saving risk on the removed identity FILL-1 fails with TradeNotFound and never touches FILL-3.
    let err = store
        .upsert_trade_risk(&TradeRiskInput {
            expected_identity: TradeIdentity {
                account_id: "DEMO-A".to_string(),
                contract: "SYN-IDX".to_string(),
                opening_fill_id: "FILL-1".to_string(),
                opening_side: PositionSide::Long,
                opening_role: LegRole::Open,
                opening_quantity: "1".to_string(),
                currency: "USD".to_string(),
            },
            initial_risk: Some("25".to_string()),
        })
        .expect_err("removed opening fill must reject risk save");
    assert!(matches!(err, StorageError::TradeNotFound { .. }));
    assert_eq!(
        store
            .get_trade_by_anchor(&anchor_2)
            .expect("get anchor 2 after rejected save")
            .expect("exists")
            .initial_risk,
        None
    );

    // Verify open_readonly supports get_trade_by_anchor without modifying disk bytes.
    drop(store);
    let bytes_before = fs::read(&db_path).expect("read before");
    let ro = JournalStore::open_readonly(&db_path).expect("open readonly");
    assert_eq!(ro.get_trade_by_anchor(&anchor_1).expect("ro 1"), None);
    assert_eq!(
        ro.get_trade_by_anchor(&anchor_2)
            .expect("ro 2")
            .expect("exists")
            .legs[0]
            .fill_id,
        "FILL-3"
    );
    drop(ro);
    assert_eq!(fs::read(&db_path).expect("read after"), bytes_before);
    assert!(!wal_sidecars_exist(&db_path));
}

#[test]
fn reversal_opening_change_after_batch_undo_rejects_stale_trade_identity_in_transaction() {
    let (_dir, db_path, mut store) = open_temp_store();

    create_account(&mut store, "DEMO-A", "Demo Primary", AccountKind::Demo);
    create_instrument(&mut store, "SYN-IDX", "SYN-IDX", "USD", "5");

    let mapping = CsvMappingProfile::from_json_str(
        &store
            .get_import_mapping("generic-executions-iso")
            .expect("get mapping")
            .expect("builtin mapping")
            .mapping_json,
    )
    .expect("parse mapping");
    let opts = ImportPreviewOptions::default();

    // Batch 1: open a short position of 1 contract.
    let csv_batch_1 = concat!(
        "fill_id,timestamp,account_id,contract,side,quantity,price,commission,fee\n",
        "B1-SHORT-1,2026-01-05T14:30:00Z,DEMO-A,SYN-IDX,sell,1,4200,0,0\n",
    );
    let p1 = store
        .preview_csv_import(
            ImportInput::Bytes {
                label: "batch1.csv",
                bytes: csv_batch_1.as_bytes(),
            },
            &mapping,
            &opts,
        )
        .expect("preview batch 1");
    let exp1 = ImportConfirmationExpectation::from_preview(&p1).expect("expect 1");
    let c1 = store
        .confirm_csv_import(
            ImportInput::Bytes {
                label: "batch1.csv",
                bytes: csv_batch_1.as_bytes(),
            },
            &mapping,
            &opts,
            &exp1,
        )
        .expect("confirm batch 1");
    let batch1_id = c1.batch.expect("batch 1").batch_id;

    // Batch 2: Buy 2 at 4210 (closes short 1 + reversal-opens long 1) and Sell 2 at 4220
    // (closes long 1 + reversal-opens short 1).
    let csv_batch_2 = concat!(
        "fill_id,timestamp,account_id,contract,side,quantity,price,commission,fee\n",
        "B2-BUY-2,2026-01-05T14:35:00Z,DEMO-A,SYN-IDX,buy,2,4210,0,0\n",
        "B2-SELL-2,2026-01-05T14:40:00Z,DEMO-A,SYN-IDX,sell,2,4220,0,0\n",
    );
    let p2 = store
        .preview_csv_import(
            ImportInput::Bytes {
                label: "batch2.csv",
                bytes: csv_batch_2.as_bytes(),
            },
            &mapping,
            &opts,
        )
        .expect("preview batch 2");
    let exp2 = ImportConfirmationExpectation::from_preview(&p2).expect("expect 2");
    store
        .confirm_csv_import(
            ImportInput::Bytes {
                label: "batch2.csv",
                bytes: csv_batch_2.as_bytes(),
            },
            &mapping,
            &opts,
            &exp2,
        )
        .expect("confirm batch 2");

    // Inspect the reversal-opened long trade (B2-BUY-2): Long, ReversalOpen, qty 1, USD.
    let log_before = store
        .query_trades(&TradeLogQuery::default())
        .expect("query before undo");
    let reversal_entry = log_before
        .items
        .iter()
        .find(|e| e.opening_fill_id == "B2-BUY-2")
        .expect("reversal-opened long trade exists");
    let stale_reversal_identity = TradeIdentity {
        account_id: "DEMO-A".to_string(),
        contract: "SYN-IDX".to_string(),
        opening_fill_id: "B2-BUY-2".to_string(),
        opening_side: PositionSide::Long,
        opening_role: LegRole::ReversalOpen,
        opening_quantity: "1".to_string(),
        currency: "USD".to_string(),
    };
    assert_eq!(reversal_entry.trade_identity, stale_reversal_identity);
    assert_eq!(reversal_entry.realized_gross_pnl, dec("50"));

    let reversal_detail = store
        .get_trade_by_identity(&stale_reversal_identity)
        .expect("get reversal detail")
        .expect("reversal detail exists");
    assert_eq!(
        TradeIdentity::from_trade(&reversal_detail).expect("id from detail"),
        stale_reversal_identity
    );

    // Undo Batch 1: B2-BUY-2 now opens a regular 2-contract long trade (gross P&L = 100 USD).
    store.undo_import_batch(&batch1_id).expect("undo batch 1");

    let expected_new_identity = TradeIdentity {
        account_id: "DEMO-A".to_string(),
        contract: "SYN-IDX".to_string(),
        opening_fill_id: "B2-BUY-2".to_string(),
        opening_side: PositionSide::Long,
        opening_role: LegRole::Open,
        opening_quantity: "2".to_string(),
        currency: "USD".to_string(),
    };

    // Read-only get_trade_by_identity rejects the stale reversal identity with TradeIdentityMismatch.
    let changes_before = store.total_changes();
    let get_err = store
        .get_trade_by_identity(&stale_reversal_identity)
        .expect_err("stale reversal identity must fail lookup");
    assert!(
        matches!(
            get_err,
            StorageError::TradeIdentityMismatch {
                ref expected,
                ref actual,
            } if **expected == stale_reversal_identity && **actual == expected_new_identity
        ),
        "expected TradeIdentityMismatch, got: {get_err}"
    );
    assert_eq!(store.total_changes(), changes_before);

    // Saving risk 25 with the stale reversal identity MUST be rejected inside the transaction.
    let save_err = store
        .upsert_trade_risk(&TradeRiskInput {
            expected_identity: stale_reversal_identity.clone(),
            initial_risk: Some("25".to_string()),
        })
        .expect_err("stale reversal identity must be rejected when saving risk");
    assert!(
        matches!(
            save_err,
            StorageError::TradeIdentityMismatch {
                ref expected,
                ref actual,
            } if **expected == stale_reversal_identity && **actual == expected_new_identity
        ),
        "expected TradeIdentityMismatch, got: {save_err}"
    );

    // Zero risk was written and the changed 2-contract trade remains NotCalculable (never 4R).
    assert!(store
        .list_trade_risks(Some("DEMO-A"))
        .expect("list risks")
        .is_empty());
    let live_trade = store
        .get_trade_by_identity(&expected_new_identity)
        .expect("get live trade by new identity")
        .expect("live trade exists");
    assert_eq!(live_trade.realized_gross_pnl, dec("100"));
    assert_eq!(live_trade.initial_risk, None);
    assert_eq!(live_trade.r_multiple, RMultiple::NotCalculable);

    // Saving risk 25 with the CURRENT trade identity succeeds and computes 4R.
    store
        .upsert_trade_risk(&TradeRiskInput {
            expected_identity: expected_new_identity.clone(),
            initial_risk: Some("25".to_string()),
        })
        .expect("save risk with live identity succeeds");
    let live_with_risk = store
        .get_trade_by_identity(&expected_new_identity)
        .expect("get live with risk")
        .expect("exists");
    assert_eq!(live_with_risk.r_multiple, RMultiple::Calculated(dec("4")));

    // Clearing risk with the stale reversal identity MUST also be rejected inside the transaction
    // without touching the active risk on the current trade.
    let del_err = store
        .delete_trade_risk(&stale_reversal_identity)
        .expect_err("stale reversal identity must be rejected when clearing risk");
    assert!(matches!(
        del_err,
        StorageError::TradeIdentityMismatch { .. }
    ));
    assert_eq!(
        store
            .get_trade_by_identity(&expected_new_identity)
            .expect("get after rejected clear")
            .expect("exists")
            .r_multiple,
        RMultiple::Calculated(dec("4"))
    );

    // Clearing risk with the current trade identity succeeds and resets R to NotCalculable.
    store
        .delete_trade_risk(&expected_new_identity)
        .expect("clear risk with live identity");
    assert_eq!(
        store
            .get_trade_by_identity(&expected_new_identity)
            .expect("get after clear")
            .expect("exists")
            .r_multiple,
        RMultiple::NotCalculable
    );

    // Verify open_readonly also enforces get_trade_by_identity without writing to disk.
    drop(store);
    let bytes_before = fs::read(&db_path).expect("read before");
    let ro = JournalStore::open_readonly(&db_path).expect("open readonly");
    assert!(matches!(
        ro.get_trade_by_identity(&stale_reversal_identity),
        Err(StorageError::TradeIdentityMismatch { .. })
    ));
    assert_eq!(
        ro.get_trade_by_identity(&expected_new_identity)
            .expect("ro current")
            .expect("exists")
            .realized_gross_pnl,
        dec("100")
    );
    drop(ro);
    assert_eq!(fs::read(&db_path).expect("read after"), bytes_before);
    assert!(!wal_sidecars_exist(&db_path));
}
