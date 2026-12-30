use std::str::FromStr;

use filljournal_calc::{
    calculate_positions_and_trades, calculate_positions_and_trades_with_risks, ContractSpec,
    Decimal, Fill, MonetaryAmount, PositionSide, RMultiple, Side, TradeStatus, UtcTimestamp,
};
use filljournal_demo::{
    generate_default_dataset, AccountKind as DemoAccountKind, AssetClass as DemoAssetClass,
    Side as DemoSide,
};
use filljournal_storage::{
    AccountKind, AssetClass, CreateAccountInput, CreateInstrumentInput, JournalStore, NewFillInput,
    StorageError, TradeRiskAnchor, TradeRiskInput, UpdateAccountInput, UpdateInstrumentInput,
    MAX_SAFE_SEQUENCE,
};
use rusqlite::{Connection, OpenFlags};
use tempfile::TempDir;

struct TempJournal {
    store: JournalStore,
    _temp_dir: TempDir,
}

fn open_temp_store() -> TempJournal {
    let temp_dir = TempDir::new().expect("create temp dir");
    let db_path = temp_dir.path().join("filljournal.sqlite3");
    let store = JournalStore::open(&db_path).expect("open temp store");
    TempJournal {
        store,
        _temp_dir: temp_dir,
    }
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
    tick_size: Option<&str>,
) {
    store
        .create_instrument(&CreateInstrumentInput {
            symbol: symbol.to_string(),
            root_symbol: Some(root_symbol.to_string()),
            name: format!("Synthetic {symbol}"),
            asset_class: AssetClass::Future,
            currency: currency.to_string(),
            multiplier: multiplier.to_string(),
            tick_size: tick_size.map(ToOwned::to_owned),
        })
        .expect("create instrument");
}

#[test]
fn schema_stores_all_decimals_as_text_never_real() {
    let temp_dir = TempDir::new().expect("create temp dir");
    let db_path = temp_dir.path().join("filljournal.sqlite3");
    let mut store = JournalStore::open(&db_path).expect("open temp store");

    create_account(&mut store, "DEMO-A", "Demo Primary", AccountKind::Demo);
    create_instrument(
        &mut store,
        "SYN-PREC",
        "SYN-PREC",
        "USD",
        "1.25",
        Some("0.0001"),
    );

    // Repeating weighted-average price (100 + 100 + 101) / 3 = 100.33333333333333333333333333
    // plus high-scale 10-decimal-place fractional quantity and price.
    store
        .insert_fills(&[
            NewFillInput {
                fill_id: "F-1".to_string(),
                order_id: Some("O-1".to_string()),
                sequence: Some(1),
                timestamp_utc: "2026-01-05T14:30:00Z".to_string(),
                account_id: "DEMO-A".to_string(),
                contract: "SYN-PREC".to_string(),
                side: Side::Buy,
                quantity: "2.0000000000".to_string(),
                price: "100.0000000000".to_string(),
                commission: Some("0.1234567891".to_string()),
                fee: Some("0.0000000009".to_string()),
            },
            NewFillInput {
                fill_id: "F-2".to_string(),
                order_id: Some("O-2".to_string()),
                sequence: Some(2),
                timestamp_utc: "2026-01-05T14:31:00.123456789Z".to_string(),
                account_id: "DEMO-A".to_string(),
                contract: "SYN-PREC".to_string(),
                side: Side::Buy,
                quantity: "1.0000000000".to_string(),
                price: "101.0000000000".to_string(),
                commission: Some("0.10".to_string()),
                fee: Some("0.05".to_string()),
            },
            NewFillInput {
                fill_id: "F-3".to_string(),
                order_id: Some("O-3".to_string()),
                sequence: Some(3),
                timestamp_utc: "2026-01-05T14:32:00Z".to_string(),
                account_id: "DEMO-A".to_string(),
                contract: "SYN-PREC".to_string(),
                side: Side::Sell,
                quantity: "1.0000000000".to_string(),
                price: "102.5000000000".to_string(),
                commission: Some("0.10".to_string()),
                fee: Some("0.05".to_string()),
            },
        ])
        .expect("insert precision fills");

    let output = store
        .recalculate_all()
        .expect("recalculate precision trade");
    assert_eq!(output.trades.len(), 1);

    store
        .upsert_trade_risk(&TradeRiskInput {
            account_id: "DEMO-A".to_string(),
            contract: "SYN-PREC".to_string(),
            opening_fill_id: "F-1".to_string(),
            currency: "USD".to_string(),
            initial_risk: Some("3.00".to_string()),
        })
        .expect("upsert trade risk");

    let output_with_risk = store.recalculate_all().expect("recalculate with risk");
    let stored_trades = store.list_trades(None).expect("list stored trades");
    let stored_positions = store.list_positions(None).expect("list stored positions");
    assert_eq!(
        stored_trades, output_with_risk.trades,
        "28-digit repeating decimals must round-trip losslessly through SQLite TEXT"
    );
    assert_eq!(stored_positions, output_with_risk.positions);
    store.integrity_check().expect("integrity check");
    drop(store);

    // Inspect schema column types and SQLite runtime storage classes directly.
    let raw = Connection::open_with_flags(&db_path, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .expect("open readonly");
    let mut tbl_stmt = raw
        .prepare("SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%' ORDER BY name;")
        .expect("prepare tables");
    let tables: Vec<String> = tbl_stmt
        .query_map([], |row| row.get(0))
        .expect("query tables")
        .map(|row| row.expect("table name"))
        .collect();
    assert!(!tables.is_empty());

    for table in &tables {
        let mut info_stmt = raw
            .prepare(&format!("PRAGMA table_info({table});"))
            .expect("table_info");
        let cols: Vec<(String, String)> = info_stmt
            .query_map([], |row| Ok((row.get(1)?, row.get(2)?)))
            .expect("query cols")
            .map(|row| row.expect("col"))
            .collect();
        for (col_name, col_type) in cols {
            let upper = col_type.to_ascii_uppercase();
            assert!(
                !upper.contains("REAL")
                    && !upper.contains("FLOA")
                    && !upper.contains("DOUB")
                    && !upper.contains("NUM"),
                "table '{table}' column '{col_name}' must never use floating/REAL affinity (found '{col_type}')"
            );
        }
    }

    let (qty_type, qty_val, comm_type, comm_val): (String, String, String, String) = raw
        .query_row(
            "SELECT typeof(quantity), quantity, typeof(commission), commission FROM fills WHERE fill_id = 'F-1';",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .expect("check fill typeof");
    assert_eq!(qty_type, "text");
    assert_eq!(qty_val, "2.0000000000");
    assert_eq!(comm_type, "text");
    assert_eq!(comm_val, "0.1234567891");

    let (avg_type, avg_val, r_type): (String, String, String) = raw
        .query_row(
            "SELECT typeof(average_entry_price), average_entry_price, typeof(r_multiple) FROM trades;",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .expect("check trade typeof");
    assert_eq!(avg_type, "text");
    assert_eq!(avg_val, "100.33333333333333333333333333");
    assert_eq!(r_type, "text");
}

#[test]
fn foreign_keys_are_enforced_by_api_and_raw_sqlite() {
    let temp_dir = TempDir::new().expect("create temp dir");
    let db_path = temp_dir.path().join("filljournal.sqlite3");
    let mut store = JournalStore::open(&db_path).expect("open temp store");

    create_account(&mut store, "DEMO-A", "Demo Primary", AccountKind::Demo);
    create_instrument(&mut store, "SYN-IDX", "SYN-IDX", "USD", "5", Some("0.25"));

    // Unknown account fails with FK violation.
    let err = store
        .insert_fill(&NewFillInput {
            fill_id: "F-BAD-ACC".to_string(),
            order_id: None,
            sequence: None,
            timestamp_utc: "2026-01-05T14:30:00Z".to_string(),
            account_id: "NO-SUCH-ACC".to_string(),
            contract: "SYN-IDX".to_string(),
            side: Side::Buy,
            quantity: "1".to_string(),
            price: "100".to_string(),
            commission: Some("0.50".to_string()),
            fee: Some("0.10".to_string()),
        })
        .expect_err("unknown account must fail FK");
    assert!(matches!(err, StorageError::ForeignKeyViolation { .. }));

    // Unknown instrument fails with FK violation.
    let err = store
        .insert_fill(&NewFillInput {
            fill_id: "F-BAD-INST".to_string(),
            order_id: None,
            sequence: None,
            timestamp_utc: "2026-01-05T14:30:00Z".to_string(),
            account_id: "DEMO-A".to_string(),
            contract: "NO-SUCH-INST".to_string(),
            side: Side::Buy,
            quantity: "1".to_string(),
            price: "100".to_string(),
            commission: Some("0.50".to_string()),
            fee: Some("0.10".to_string()),
        })
        .expect_err("unknown instrument must fail FK");
    assert!(matches!(err, StorageError::ForeignKeyViolation { .. }));

    // Insert valid fill and verify account and instrument cannot be deleted while referenced.
    let stored = store
        .insert_fill(&NewFillInput {
            fill_id: "F-VALID".to_string(),
            order_id: None,
            sequence: Some(1),
            timestamp_utc: "2026-01-05T14:30:00Z".to_string(),
            account_id: "DEMO-A".to_string(),
            contract: "SYN-IDX".to_string(),
            side: Side::Buy,
            quantity: "1".to_string(),
            price: "100".to_string(),
            commission: Some("0.50".to_string()),
            fee: Some("0.10".to_string()),
        })
        .expect("insert valid fill");
    store.recalculate_all().expect("recalculate");

    assert!(matches!(
        store.delete_account("DEMO-A"),
        Err(StorageError::AccountHasFills { .. })
    ));
    assert!(matches!(
        store.delete_instrument("SYN-IDX"),
        Err(StorageError::InstrumentHasFills { .. })
    ));

    // Confirm SQLite's own foreign key constraint rejects raw deletes too.
    drop(store);
    {
        let raw = Connection::open(&db_path).expect("open raw");
        raw.execute_batch("PRAGMA foreign_keys = ON;")
            .expect("enable fk");
        assert!(
            raw.execute("DELETE FROM accounts WHERE account_id = 'DEMO-A';", [])
                .is_err(),
            "SQLite FK must reject deleting referenced account"
        );
        assert!(
            raw.execute("DELETE FROM instruments WHERE symbol = 'SYN-IDX';", [])
                .is_err(),
            "SQLite FK must reject deleting referenced instrument"
        );
    }

    // Deleting the fill clears derived state and allows deleting the account and instrument.
    let mut store = JournalStore::open(&db_path).expect("reopen");
    assert!(store.delete_fill(stored.id).expect("delete fill"));
    assert!(store.list_trades(None).expect("trades").is_empty());
    assert!(store.list_positions(None).expect("positions").is_empty());
    assert!(store.delete_account("DEMO-A").expect("delete account"));
    assert!(store
        .delete_instrument("SYN-IDX")
        .expect("delete instrument"));
    store.integrity_check().expect("integrity check");
}

#[test]
fn account_management_and_strict_account_separation() {
    let mut temp = open_temp_store();
    let store = &mut temp.store;

    create_account(store, "DEMO-A", "Demo Primary", AccountKind::Demo);
    create_account(store, "DEMO-B", "Demo Secondary", AccountKind::Demo);
    create_account(store, "PAPER-A", "Paper Account", AccountKind::Paper);

    // Duplicate account rejected.
    assert!(matches!(
        store.create_account(&CreateAccountInput {
            account_id: "DEMO-A".to_string(),
            display_name: "Dup".to_string(),
            account_kind: AccountKind::Demo,
            base_currency: "USD".to_string(),
            broker: None,
            notes: None,
        }),
        Err(StorageError::DuplicateAccount { .. })
    ));

    // Update & archive/unarchive lifecycle.
    let updated = store
        .update_account(&UpdateAccountInput {
            account_id: "DEMO-A".to_string(),
            display_name: "Demo Primary Updated".to_string(),
            account_kind: AccountKind::Sim,
            base_currency: "USD".to_string(),
            broker: Some("Sim Broker".to_string()),
            is_archived: false,
            notes: Some("Synthetic evaluation account".to_string()),
        })
        .expect("update account");
    assert_eq!(updated.display_name, "Demo Primary Updated");
    assert_eq!(updated.account_kind, AccountKind::Sim);

    let archived = store
        .set_account_archived("PAPER-A", true)
        .expect("archive PAPER-A");
    assert!(archived.is_archived);
    assert_eq!(
        store.list_accounts(false).expect("active accounts").len(),
        2
    );
    assert_eq!(store.list_accounts(true).expect("all accounts").len(), 3);

    store
        .set_account_archived("PAPER-A", false)
        .expect("unarchive PAPER-A");
    assert_eq!(
        store.list_accounts(false).expect("active accounts").len(),
        3
    );

    // Two accounts trading the same instrument at overlapping timestamps with the same fill_id.
    create_instrument(store, "SYN-IDX", "SYN-IDX", "USD", "5", Some("0.25"));
    store
        .insert_fills(&[
            NewFillInput {
                fill_id: "EXEC-001".to_string(),
                order_id: Some("ORD-A1".to_string()),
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
                fill_id: "EXEC-001".to_string(),
                order_id: Some("ORD-B1".to_string()),
                sequence: Some(1),
                timestamp_utc: "2026-01-05T14:30:00Z".to_string(),
                account_id: "DEMO-B".to_string(),
                contract: "SYN-IDX".to_string(),
                side: Side::Sell,
                quantity: "3".to_string(),
                price: "4205".to_string(),
                commission: Some("1.50".to_string()),
                fee: Some("0.75".to_string()),
            },
            NewFillInput {
                fill_id: "EXEC-002".to_string(),
                order_id: Some("ORD-A2".to_string()),
                sequence: Some(2),
                timestamp_utc: "2026-01-05T14:35:00Z".to_string(),
                account_id: "DEMO-A".to_string(),
                contract: "SYN-IDX".to_string(),
                side: Side::Sell,
                quantity: "2".to_string(),
                price: "4210".to_string(),
                commission: Some("1.00".to_string()),
                fee: Some("0.50".to_string()),
            },
            NewFillInput {
                fill_id: "EXEC-002".to_string(),
                order_id: Some("ORD-B2".to_string()),
                sequence: Some(2),
                timestamp_utc: "2026-01-05T14:36:00Z".to_string(),
                account_id: "DEMO-B".to_string(),
                contract: "SYN-IDX".to_string(),
                side: Side::Buy,
                quantity: "1".to_string(),
                price: "4200".to_string(),
                commission: Some("0.50".to_string()),
                fee: Some("0.25".to_string()),
            },
        ])
        .expect("insert overlapping multi-account fills");

    let output = store.recalculate_all().expect("recalculate all");
    assert_eq!(output.trades.len(), 2);
    assert_eq!(output.positions.len(), 1);
    assert_eq!(output.positions[0].account_id, "DEMO-B");
    assert_eq!(output.positions[0].side, PositionSide::Short);
    assert_eq!(output.positions[0].quantity, dec("2"));

    let demo_a_trades = store.list_trades(Some("DEMO-A")).expect("DEMO-A trades");
    let demo_b_trades = store.list_trades(Some("DEMO-B")).expect("DEMO-B trades");
    assert_eq!(demo_a_trades.len(), 1);
    assert_eq!(demo_a_trades[0].status, TradeStatus::Closed);
    assert_eq!(demo_a_trades[0].realized_gross_pnl, dec("100"));
    assert_eq!(
        demo_a_trades[0].realized_net_pnl,
        MonetaryAmount::Known(dec("97"))
    );
    assert_eq!(demo_b_trades.len(), 1);
    assert_eq!(demo_b_trades[0].status, TradeStatus::Open);
    assert_eq!(demo_b_trades[0].realized_gross_pnl, dec("25"));
    assert_eq!(
        demo_b_trades[0].realized_net_pnl,
        MonetaryAmount::Known(dec("23.5"))
    );

    assert_eq!(output.account_currency_summaries.len(), 2);
    assert_eq!(
        output
            .account_currency_summary("DEMO-A", "USD")
            .expect("DEMO-A summary")
            .realized_net_pnl,
        MonetaryAmount::Known(dec("97"))
    );
    assert_eq!(
        output
            .account_currency_summary("DEMO-B", "USD")
            .expect("DEMO-B summary")
            .realized_net_pnl,
        MonetaryAmount::Known(dec("23.5"))
    );

    // Add a new fill to DEMO-A and recalculate ONLY DEMO-A; DEMO-B must stay untouched.
    store
        .insert_fill(&NewFillInput {
            fill_id: "EXEC-003".to_string(),
            order_id: Some("ORD-A3".to_string()),
            sequence: Some(3),
            timestamp_utc: "2026-01-05T15:00:00Z".to_string(),
            account_id: "DEMO-A".to_string(),
            contract: "SYN-IDX".to_string(),
            side: Side::Buy,
            quantity: "1".to_string(),
            price: "4212".to_string(),
            commission: Some("0.50".to_string()),
            fee: Some("0.25".to_string()),
        })
        .expect("insert DEMO-A open fill");

    let demo_a_recalc = store
        .recalculate_account("DEMO-A")
        .expect("recalculate DEMO-A only");
    assert_eq!(demo_a_recalc.trades.len(), 2);
    assert_eq!(demo_a_recalc.positions.len(), 1);
    assert_eq!(
        store.list_trades(Some("DEMO-B")).expect("DEMO-B unchanged"),
        demo_b_trades
    );
    assert_eq!(store.list_positions(None).expect("all positions").len(), 2);
    store.integrity_check().expect("integrity check");
}

#[test]
fn recalculate_reversal_missing_costs_and_r_multiples() {
    let temp_dir = TempDir::new().expect("create temp dir");
    let db_path = temp_dir.path().join("filljournal.sqlite3");
    let mut store = JournalStore::open(&db_path).expect("open temp store");

    create_account(&mut store, "DEMO-A", "Demo Primary", AccountKind::Demo);
    create_instrument(&mut store, "SYN-REV", "SYN-REV", "USD", "1", Some("0.01"));
    create_instrument(&mut store, "SYN-MISS", "SYN-MISS", "USD", "1", Some("0.01"));

    // Synthetic reversal: Buy 2 @ 100, Sell 3 @ 104, Buy 1 @ 101; cost 0.10/contract (0.06 comm + 0.04 fee).
    // Expected: Long net = 7.60, Short net = 2.80, total = 10.40.
    store
        .insert_fills(&[
            NewFillInput {
                fill_id: "R-1".to_string(),
                order_id: None,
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
                order_id: None,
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
                order_id: None,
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
            // Missing fee trade: fee is None (must remain SQL NULL and yield MonetaryAmount::Unknown).
            NewFillInput {
                fill_id: "M-1".to_string(),
                order_id: None,
                sequence: Some(1),
                timestamp_utc: "2026-01-05T14:40:00Z".to_string(),
                account_id: "DEMO-A".to_string(),
                contract: "SYN-MISS".to_string(),
                side: Side::Buy,
                quantity: "1".to_string(),
                price: "50".to_string(),
                commission: Some("0.25".to_string()),
                fee: None,
            },
            NewFillInput {
                fill_id: "M-2".to_string(),
                order_id: None,
                sequence: Some(2),
                timestamp_utc: "2026-01-05T14:45:00Z".to_string(),
                account_id: "DEMO-A".to_string(),
                contract: "SYN-MISS".to_string(),
                side: Side::Sell,
                quantity: "1".to_string(),
                price: "55".to_string(),
                commission: Some("0.25".to_string()),
                fee: Some("0.10".to_string()),
            },
        ])
        .expect("insert fills");

    let initial = store.recalculate_all().expect("initial recalculate");
    assert_eq!(initial.trades.len(), 3);

    // Attach initial risks covering Calculated, NotCalculable (zero risk), and Unknown (positive risk + missing fee).
    store
        .upsert_trade_risk(&TradeRiskInput {
            account_id: "DEMO-A".to_string(),
            contract: "SYN-REV".to_string(),
            opening_fill_id: "R-1".to_string(),
            currency: "USD".to_string(),
            initial_risk: Some("2.00".to_string()),
        })
        .expect("risk 1");
    store
        .upsert_trade_risk(&TradeRiskInput {
            account_id: "DEMO-A".to_string(),
            contract: "SYN-REV".to_string(),
            opening_fill_id: "R-2".to_string(),
            currency: "USD".to_string(),
            initial_risk: Some("0".to_string()),
        })
        .expect("risk 2");
    store
        .upsert_trade_risk(&TradeRiskInput {
            account_id: "DEMO-A".to_string(),
            contract: "SYN-MISS".to_string(),
            opening_fill_id: "M-1".to_string(),
            currency: "USD".to_string(),
            initial_risk: Some("2.50".to_string()),
        })
        .expect("risk 3");

    let output = store.recalculate_all().expect("recalculate with risks");
    assert_eq!(
        output.trades[0].realized_net_pnl,
        MonetaryAmount::Known(dec("7.6"))
    );
    assert_eq!(
        output.trades[0].r_multiple,
        RMultiple::Calculated(dec("3.8"))
    );
    assert_eq!(
        output.trades[1].realized_net_pnl,
        MonetaryAmount::Known(dec("2.8"))
    );
    assert_eq!(output.trades[1].r_multiple, RMultiple::NotCalculable);
    assert_eq!(output.trades[2].realized_gross_pnl, dec("5"));
    assert_eq!(output.trades[2].realized_cost, MonetaryAmount::Unknown);
    assert_eq!(output.trades[2].realized_net_pnl, MonetaryAmount::Unknown);
    assert_eq!(output.trades[2].r_multiple, RMultiple::Unknown);
    assert!(output.trades[2].has_missing_fee);
    assert!(output.trades[2].has_missing_cost);

    // Persisted rows match calc output verbatim.
    assert_eq!(store.list_trades(None).expect("list trades"), output.trades);
    drop(store);

    // Confirm SQLite stored NULL for omitted fee, never "0".
    let raw = Connection::open_with_flags(&db_path, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .expect("open readonly");
    let fee_val: Option<String> = raw
        .query_row("SELECT fee FROM fills WHERE fill_id = 'M-1';", [], |row| {
            row.get(0)
        })
        .expect("read fee");
    assert_eq!(fee_val, None, "omitted fee must stay NULL, never 0");
}

#[test]
fn recalculate_reflects_instrument_multiplier_update_and_fill_deletion() {
    let mut temp = open_temp_store();
    let store = &mut temp.store;

    create_account(store, "DEMO-A", "Demo Primary", AccountKind::Demo);
    create_instrument(store, "SYN-IDX", "SYN-IDX", "USD", "5", Some("0.25"));

    let fills = store
        .insert_fills(&[
            NewFillInput {
                fill_id: "F-1".to_string(),
                order_id: None,
                sequence: Some(1),
                timestamp_utc: "2026-01-05T14:30:00Z".to_string(),
                account_id: "DEMO-A".to_string(),
                contract: "SYN-IDX".to_string(),
                side: Side::Buy,
                quantity: "2".to_string(),
                price: "100".to_string(),
                commission: Some("1".to_string()),
                fee: Some("0".to_string()),
            },
            NewFillInput {
                fill_id: "F-2".to_string(),
                order_id: None,
                sequence: Some(2),
                timestamp_utc: "2026-01-05T14:35:00Z".to_string(),
                account_id: "DEMO-A".to_string(),
                contract: "SYN-IDX".to_string(),
                side: Side::Sell,
                quantity: "2".to_string(),
                price: "110".to_string(),
                commission: Some("1".to_string()),
                fee: Some("0".to_string()),
            },
        ])
        .expect("insert fills");

    let before = store.recalculate_all().expect("recalculate at 5x");
    assert_eq!(before.trades[0].realized_gross_pnl, dec("100"));
    assert_eq!(
        before.trades[0].realized_net_pnl,
        MonetaryAmount::Known(dec("98"))
    );

    store
        .update_instrument(&UpdateInstrumentInput {
            symbol: "SYN-IDX".to_string(),
            root_symbol: "SYN-IDX".to_string(),
            name: "Synthetic Index Updated".to_string(),
            asset_class: AssetClass::Future,
            currency: "USD".to_string(),
            multiplier: "10".to_string(),
            tick_size: Some("0.25".to_string()),
        })
        .expect("update multiplier");

    let after = store.recalculate_all().expect("recalculate at 10x");
    assert_eq!(after.trades[0].realized_gross_pnl, dec("200"));
    assert_eq!(
        after.trades[0].realized_net_pnl,
        MonetaryAmount::Known(dec("198"))
    );

    // Deleting the closing fill re-opens the position automatically.
    store.delete_fill(fills[1].id).expect("delete closing fill");
    let trades = store.list_trades(None).expect("list trades");
    let positions = store.list_positions(None).expect("list positions");
    assert_eq!(trades.len(), 1);
    assert_eq!(trades[0].status, TradeStatus::Open);
    assert_eq!(positions.len(), 1);
    assert_eq!(positions[0].quantity, dec("2"));
}

#[test]
fn seeded_demo_dataset_round_trips_through_sqlite_matching_calc_engine() {
    let temp_dir = TempDir::new().expect("create temp dir");
    let db_path = temp_dir.path().join("filljournal.sqlite3");
    let dataset = generate_default_dataset();

    let mut expected_contracts = Vec::new();
    let mut expected_fills = Vec::new();

    {
        let mut store = JournalStore::open(&db_path).expect("open temp store");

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
            let multiplier_dec = Decimal::new(inst.point_value_cents, 2);
            let tick_size_dec = Decimal::new(inst.tick_size_cents, 2);
            store
                .create_instrument(&CreateInstrumentInput {
                    symbol: inst.symbol.clone(),
                    root_symbol: Some(inst.symbol.clone()),
                    name: inst.name.clone(),
                    asset_class,
                    currency: inst.currency.clone(),
                    multiplier: multiplier_dec.to_string(),
                    tick_size: Some(tick_size_dec.to_string()),
                })
                .expect("create demo instrument");

            expected_contracts.push(ContractSpec {
                contract: inst.symbol.clone(),
                instrument: inst.symbol.clone(),
                currency: inst.currency.clone(),
                multiplier: multiplier_dec,
            });
        }

        let mut inputs = Vec::with_capacity(dataset.fills.len());
        for (idx, fill) in dataset.fills.iter().enumerate() {
            let side = match fill.side {
                DemoSide::Buy => Side::Buy,
                DemoSide::Sell => Side::Sell,
            };
            let qty_dec = Decimal::from(fill.fill_quantity);
            let price_dec = Decimal::new(fill.price_cents, 2);
            let commission_dec = Decimal::new(fill.commission_cents, 2);
            let fee_dec = fill.fee_cents.map(|c| Decimal::new(c, 2));
            let sequence = Some(u64::try_from(idx + 1).expect("seq"));

            inputs.push(NewFillInput {
                fill_id: fill.fill_id.clone(),
                order_id: Some(fill.order_id.clone()),
                sequence,
                timestamp_utc: fill.timestamp_utc.clone(),
                account_id: fill.account_id.clone(),
                contract: fill.instrument.clone(),
                side,
                quantity: qty_dec.to_string(),
                price: price_dec.to_string(),
                commission: Some(commission_dec.to_string()),
                fee: fee_dec.map(|d| d.to_string()),
            });

            expected_fills.push(Fill {
                fill_id: fill.fill_id.clone(),
                order_id: Some(fill.order_id.clone()),
                sequence,
                timestamp_utc: UtcTimestamp::from_str(&fill.timestamp_utc).expect("valid utc"),
                account_id: fill.account_id.clone(),
                contract: fill.instrument.clone(),
                side,
                quantity: qty_dec,
                price: price_dec,
                commission: Some(commission_dec),
                fee: fee_dec,
            });
        }

        store.insert_fills(&inputs).expect("insert demo fills");
    }

    // Reopen from disk and recalculate exclusively via filljournal-calc.
    let mut reopened = JournalStore::open(&db_path).expect("reopen demo db");
    let from_storage = reopened.recalculate_all().expect("recalculate from sqlite");
    let direct_calc = calculate_positions_and_trades(&expected_fills, &expected_contracts)
        .expect("direct filljournal-calc");

    assert_eq!(from_storage, direct_calc);
    assert_eq!(
        reopened.list_trades(None).expect("stored trades"),
        direct_calc.trades
    );
    assert_eq!(
        reopened.list_positions(None).expect("stored positions"),
        direct_calc.positions
    );
    assert!(
        from_storage.trades.iter().any(|t| t.has_missing_fee),
        "demo dataset must preserve missing-fee unknown propagation"
    );
    reopened.integrity_check().expect("integrity check");
}

#[test]
fn multi_currency_separation_and_input_validation() {
    let mut temp = open_temp_store();
    let store = &mut temp.store;

    create_account(store, "DEMO-MULTI", "Multi Currency", AccountKind::Demo);
    create_instrument(store, "SYN-USD", "SYN-USD", "USD", "1", Some("0.01"));
    create_instrument(store, "SYN-EUR", "SYN-EUR", "EUR", "1", Some("0.01"));

    // Invalid inputs rejected cleanly without corrupting storage.
    assert!(matches!(
        store.create_account(&CreateAccountInput {
            account_id: "BAD-CUR".to_string(),
            display_name: "Bad Currency".to_string(),
            account_kind: AccountKind::Demo,
            base_currency: "usd".to_string(),
            broker: None,
            notes: None,
        }),
        Err(StorageError::Validation {
            field: "base_currency",
            ..
        })
    ));

    let bad_timestamp = NewFillInput {
        fill_id: "BAD-TS".to_string(),
        order_id: None,
        sequence: None,
        timestamp_utc: "2026-01-05T14:30:00+02:00".to_string(),
        account_id: "DEMO-MULTI".to_string(),
        contract: "SYN-USD".to_string(),
        side: Side::Buy,
        quantity: "1".to_string(),
        price: "100".to_string(),
        commission: None,
        fee: None,
    };
    assert!(matches!(
        store.insert_fill(&bad_timestamp),
        Err(StorageError::TimestampParse {
            field: "timestamp_utc",
            ..
        })
    ));

    let overscale_qty = NewFillInput {
        fill_id: "BAD-DEC".to_string(),
        order_id: None,
        sequence: None,
        timestamp_utc: "2026-01-05T14:30:00Z".to_string(),
        account_id: "DEMO-MULTI".to_string(),
        contract: "SYN-USD".to_string(),
        side: Side::Buy,
        quantity: "1.00000000001".to_string(),
        price: "100".to_string(),
        commission: None,
        fee: None,
    };
    assert!(matches!(
        store.insert_fill(&overscale_qty),
        Err(StorageError::DecimalParse {
            field: "quantity",
            ..
        })
    ));

    // Batch insert rolls back completely if any fill is a duplicate.
    let valid_fill = NewFillInput {
        fill_id: "U-1".to_string(),
        order_id: None,
        sequence: Some(1),
        timestamp_utc: "2026-01-05T14:30:00Z".to_string(),
        account_id: "DEMO-MULTI".to_string(),
        contract: "SYN-USD".to_string(),
        side: Side::Buy,
        quantity: "1".to_string(),
        price: "100".to_string(),
        commission: Some("0.50".to_string()),
        fee: Some("0.10".to_string()),
    };
    assert!(matches!(
        store.insert_fills(&[valid_fill.clone(), valid_fill.clone()]),
        Err(StorageError::DuplicateFill { .. })
    ));
    assert!(
        store.list_fills(None, None).expect("fills").is_empty(),
        "failed batch insert must roll back all fills"
    );

    // Separate USD and EUR round-trips stay strictly separated in currency summaries.
    store
        .insert_fills(&[
            valid_fill,
            NewFillInput {
                fill_id: "U-2".to_string(),
                order_id: None,
                sequence: Some(2),
                timestamp_utc: "2026-01-05T14:35:00Z".to_string(),
                account_id: "DEMO-MULTI".to_string(),
                contract: "SYN-USD".to_string(),
                side: Side::Sell,
                quantity: "1".to_string(),
                price: "110".to_string(),
                commission: Some("0.50".to_string()),
                fee: Some("0.10".to_string()),
            },
            NewFillInput {
                fill_id: "E-1".to_string(),
                order_id: None,
                sequence: Some(1),
                timestamp_utc: "2026-01-05T14:30:00Z".to_string(),
                account_id: "DEMO-MULTI".to_string(),
                contract: "SYN-EUR".to_string(),
                side: Side::Buy,
                quantity: "2".to_string(),
                price: "50".to_string(),
                commission: Some("0.40".to_string()),
                fee: Some("0.10".to_string()),
            },
            NewFillInput {
                fill_id: "E-2".to_string(),
                order_id: None,
                sequence: Some(2),
                timestamp_utc: "2026-01-05T14:35:00Z".to_string(),
                account_id: "DEMO-MULTI".to_string(),
                contract: "SYN-EUR".to_string(),
                side: Side::Sell,
                quantity: "2".to_string(),
                price: "53".to_string(),
                commission: Some("0.40".to_string()),
                fee: Some("0.10".to_string()),
            },
        ])
        .expect("insert multi-currency fills");

    let output = store.recalculate_all().expect("recalculate multi-currency");
    let direct = calculate_positions_and_trades_with_risks(
        &store
            .list_fills(None, None)
            .expect("fills")
            .iter()
            .map(|f| f.to_calc_fill().expect("calc fill"))
            .collect::<Vec<_>>(),
        &store
            .list_instruments()
            .expect("instruments")
            .iter()
            .map(|i| i.to_contract_spec().expect("spec"))
            .collect::<Vec<_>>(),
        &[],
    )
    .expect("direct calc");

    assert_eq!(output, direct);
    assert_eq!(output.currency_summaries.len(), 2);
    assert_eq!(
        output
            .currency_summary("EUR")
            .expect("EUR")
            .realized_net_pnl,
        MonetaryAmount::Known(dec("5"))
    );
    assert_eq!(
        output
            .currency_summary("USD")
            .expect("USD")
            .realized_net_pnl,
        MonetaryAmount::Known(dec("8.8"))
    );
}

#[test]
fn trade_risks_cannot_cross_account_boundaries_and_global_matches_account_recalc() {
    let temp_dir = TempDir::new().expect("create temp dir");
    let db_path = temp_dir.path().join("filljournal.sqlite3");
    let mut store = JournalStore::open(&db_path).expect("open temp store");

    create_account(&mut store, "ACC-A", "Account A", AccountKind::Demo);
    create_account(&mut store, "ACC-B", "Account B", AccountKind::Demo);
    create_instrument(&mut store, "SYN-X", "SYN-X", "USD", "1", Some("0.01"));

    // Before fills or recalculation exist, saving a risk under ACC-B for A-1 must fail.
    let err = store
        .upsert_trade_risk(&TradeRiskInput {
            account_id: "ACC-B".to_string(),
            contract: "SYN-X".to_string(),
            opening_fill_id: "A-1".to_string(),
            currency: "USD".to_string(),
            initial_risk: Some("5".to_string()),
        })
        .expect_err("cross-account risk before fills must be rejected");
    assert!(
        matches!(err, StorageError::TradeNotFound { .. }),
        "expected TradeNotFound, got: {err}"
    );

    // Record a round trip for ACC-A on SYN-X, still BEFORE recalculation.
    store
        .insert_fills(&[
            NewFillInput {
                fill_id: "A-1".to_string(),
                order_id: None,
                sequence: Some(1),
                timestamp_utc: "2026-01-05T00:00:01Z".to_string(),
                account_id: "ACC-A".to_string(),
                contract: "SYN-X".to_string(),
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
                timestamp_utc: "2026-01-05T00:00:02Z".to_string(),
                account_id: "ACC-A".to_string(),
                contract: "SYN-X".to_string(),
                side: Side::Sell,
                quantity: "1".to_string(),
                price: "110".to_string(),
                commission: Some("0".to_string()),
                fee: Some("0".to_string()),
            },
            NewFillInput {
                fill_id: "B-1".to_string(),
                order_id: None,
                sequence: Some(1),
                timestamp_utc: "2026-01-05T00:00:01Z".to_string(),
                account_id: "ACC-B".to_string(),
                contract: "SYN-X".to_string(),
                side: Side::Buy,
                quantity: "1".to_string(),
                price: "100".to_string(),
                commission: Some("0".to_string()),
                fee: Some("0".to_string()),
            },
        ])
        .expect("insert fills");

    // Attempting to save risk under ACC-B for ACC-A's opening fill A-1 before recalculation is rejected.
    let err = store
        .upsert_trade_risk(&TradeRiskInput {
            account_id: "ACC-B".to_string(),
            contract: "SYN-X".to_string(),
            opening_fill_id: "A-1".to_string(),
            currency: "USD".to_string(),
            initial_risk: Some("5".to_string()),
        })
        .expect_err("cross-account risk before recalculation must be rejected");
    assert!(matches!(err, StorageError::TradeNotFound { .. }));

    // Global and account-specific recalculation agree: ACC-A has no risk.
    let global = store.recalculate_all().expect("global recalculate");
    let global_a: Vec<_> = global
        .trades
        .iter()
        .filter(|t| t.account_id == "ACC-A")
        .cloned()
        .collect();
    let account_a = store
        .recalculate_account("ACC-A")
        .expect("account A recalculate");
    assert_eq!(global_a, account_a.trades);
    assert_eq!(account_a.trades[0].initial_risk, None);
    assert_eq!(account_a.trades[0].r_multiple, RMultiple::NotCalculable);

    // Even if raw SQL tries to bind ACC-B's risk to ACC-A's fill or tamper trade_id, both SQLite FK
    // and recalculation reject it.
    drop(store);
    {
        let raw = Connection::open(&db_path).expect("open raw");
        raw.execute_batch("PRAGMA foreign_keys = ON;")
            .expect("enable fk");
        assert!(
            raw.execute(
                "INSERT INTO trade_risks (
                    account_id, contract, opening_fill_id,
                    opening_side, opening_role, opening_quantity,
                    trade_id, currency, initial_risk, updated_at_utc
                 ) VALUES ('ACC-B', 'SYN-X', 'A-1', 'long', 'open', '1', 'ACC-A:SYN-X:1', 'USD', '5', '2026-01-05T00:00:05Z');",
                [],
            )
            .is_err(),
            "SQLite FK must reject ACC-B referencing ACC-A's opening fill"
        );

        // Tamper ACC-B's own fill risk row with ACC-A's trade_id to verify defense-in-depth rejection.
        raw.execute(
            "INSERT INTO trade_risks (
                account_id, contract, opening_fill_id,
                opening_side, opening_role, opening_quantity,
                trade_id, currency, initial_risk, updated_at_utc
             ) VALUES ('ACC-B', 'SYN-X', 'B-1', 'long', 'open', '1', 'ACC-A:SYN-X:1', 'USD', '5', '2026-01-05T00:00:05Z');",
            [],
        )
        .expect("insert tampered trade_id on B-1");
    }

    let mut reopened = JournalStore::open(&db_path).expect("reopen");
    assert!(matches!(
        reopened.recalculate_all(),
        Err(StorageError::TradeAccountMismatch { .. })
    ));
    assert!(matches!(
        reopened.recalculate_account("ACC-B"),
        Err(StorageError::TradeAccountMismatch { .. })
    ));
}

#[test]
fn historical_fill_insertion_preserves_risk_on_original_trade_and_invalidates_ambiguous_merges() {
    let mut temp = open_temp_store();
    let store = &mut temp.store;

    create_account(store, "ACC-A", "Account A", AccountKind::Demo);
    create_instrument(store, "SYN-X", "SYN-X", "USD", "1", Some("0.01"));
    create_instrument(store, "SYN-Y", "SYN-Y", "USD", "1", Some("0.01"));

    // Part A: Record round trip at 00:00:03-04 and assign risk USD 5 to ACC-A:SYN-X:1.
    store
        .insert_fills(&[
            NewFillInput {
                fill_id: "F-3".to_string(),
                order_id: None,
                sequence: Some(1),
                timestamp_utc: "2026-01-05T00:00:03Z".to_string(),
                account_id: "ACC-A".to_string(),
                contract: "SYN-X".to_string(),
                side: Side::Buy,
                quantity: "1".to_string(),
                price: "100".to_string(),
                commission: Some("0".to_string()),
                fee: Some("0".to_string()),
            },
            NewFillInput {
                fill_id: "F-4".to_string(),
                order_id: None,
                sequence: Some(2),
                timestamp_utc: "2026-01-05T00:00:04Z".to_string(),
                account_id: "ACC-A".to_string(),
                contract: "SYN-X".to_string(),
                side: Side::Sell,
                quantity: "1".to_string(),
                price: "110".to_string(),
                commission: Some("0".to_string()),
                fee: Some("0".to_string()),
            },
        ])
        .expect("insert initial round trip");

    let initial = store.recalculate_all().expect("initial recalc");
    assert_eq!(initial.trades.len(), 1);
    assert_eq!(initial.trades[0].trade_id, "ACC-A:SYN-X:1");

    let stored_risk = store
        .upsert_trade_risk(&TradeRiskInput {
            account_id: "ACC-A".to_string(),
            contract: "SYN-X".to_string(),
            opening_fill_id: "F-3".to_string(),
            currency: "USD".to_string(),
            initial_risk: Some("5".to_string()),
        })
        .expect("assign risk USD 5 to original trade");
    assert_eq!(stored_risk.opening_fill_id, "F-3");
    assert_eq!(stored_risk.trade_id.as_deref(), Some("ACC-A:SYN-X:1"));

    let with_risk = store.recalculate_all().expect("recalc with risk");
    assert_eq!(with_risk.trades[0].initial_risk, Some(dec("5")));
    assert_eq!(
        with_risk.trades[0].r_multiple,
        RMultiple::Calculated(dec("2"))
    );

    // Insert an earlier historical round trip at 00:00:01-02.
    store
        .insert_fills(&[
            NewFillInput {
                fill_id: "F-1".to_string(),
                order_id: None,
                sequence: Some(1),
                timestamp_utc: "2026-01-05T00:00:01Z".to_string(),
                account_id: "ACC-A".to_string(),
                contract: "SYN-X".to_string(),
                side: Side::Buy,
                quantity: "1".to_string(),
                price: "90".to_string(),
                commission: Some("0".to_string()),
                fee: Some("0".to_string()),
            },
            NewFillInput {
                fill_id: "F-2".to_string(),
                order_id: None,
                sequence: Some(2),
                timestamp_utc: "2026-01-05T00:00:02Z".to_string(),
                account_id: "ACC-A".to_string(),
                contract: "SYN-X".to_string(),
                side: Side::Sell,
                quantity: "1".to_string(),
                price: "95".to_string(),
                commission: Some("0".to_string()),
                fee: Some("0".to_string()),
            },
        ])
        .expect("insert earlier historical round trip");

    let after_backfill = store.recalculate_all().expect("recalc after backfill");
    assert_eq!(after_backfill.trades.len(), 2);

    // Newly inserted earlier trade (ACC-A:SYN-X:1, opened by F-1) must NOT steal F-3's risk.
    assert_eq!(after_backfill.trades[0].trade_id, "ACC-A:SYN-X:1");
    assert_eq!(after_backfill.trades[0].legs[0].fill_id, "F-1");
    assert_eq!(after_backfill.trades[0].initial_risk, None);
    assert_eq!(
        after_backfill.trades[0].r_multiple,
        RMultiple::NotCalculable
    );

    // Original trade (now ACC-A:SYN-X:2, still opened by F-3) preserves USD 5 risk and R = 2.
    assert_eq!(after_backfill.trades[1].trade_id, "ACC-A:SYN-X:2");
    assert_eq!(after_backfill.trades[1].legs[0].fill_id, "F-3");
    assert_eq!(after_backfill.trades[1].initial_risk, Some(dec("5")));
    assert_eq!(
        after_backfill.trades[1].r_multiple,
        RMultiple::Calculated(dec("2"))
    );

    let risks = store
        .list_trade_risks(Some("ACC-A"))
        .expect("list risks after backfill");
    assert_eq!(risks.len(), 1);
    assert_eq!(risks[0].opening_fill_id, "F-3");
    assert_eq!(risks[0].trade_id.as_deref(), Some("ACC-A:SYN-X:2"));

    // Part B: Assign risk to #1 (F-1) as well, then insert an even earlier trade so #1->#2 and #2->#3 shift together.
    store
        .upsert_trade_risk(&TradeRiskInput {
            account_id: "ACC-A".to_string(),
            contract: "SYN-X".to_string(),
            opening_fill_id: "F-1".to_string(),
            currency: "USD".to_string(),
            initial_risk: Some("2.5".to_string()),
        })
        .expect("assign risk to F-1");

    store
        .insert_fills(&[
            NewFillInput {
                fill_id: "F-0A".to_string(),
                order_id: None,
                sequence: Some(1),
                timestamp_utc: "2026-01-05T00:00:00Z".to_string(),
                account_id: "ACC-A".to_string(),
                contract: "SYN-X".to_string(),
                side: Side::Buy,
                quantity: "1".to_string(),
                price: "80".to_string(),
                commission: Some("0".to_string()),
                fee: Some("0".to_string()),
            },
            NewFillInput {
                fill_id: "F-0B".to_string(),
                order_id: None,
                sequence: Some(2),
                timestamp_utc: "2026-01-05T00:00:00.5Z".to_string(),
                account_id: "ACC-A".to_string(),
                contract: "SYN-X".to_string(),
                side: Side::Sell,
                quantity: "1".to_string(),
                price: "81".to_string(),
                commission: Some("0".to_string()),
                fee: Some("0".to_string()),
            },
        ])
        .expect("insert earliest round trip");

    let after_double_shift = store.recalculate_all().expect("recalc after double shift");
    assert_eq!(after_double_shift.trades.len(), 3);
    assert_eq!(after_double_shift.trades[0].initial_risk, None);
    assert_eq!(after_double_shift.trades[1].initial_risk, Some(dec("2.5")));
    assert_eq!(
        after_double_shift.trades[1].r_multiple,
        RMultiple::Calculated(dec("2"))
    );
    assert_eq!(after_double_shift.trades[2].initial_risk, Some(dec("5")));
    assert_eq!(
        after_double_shift.trades[2].r_multiple,
        RMultiple::Calculated(dec("2"))
    );

    // Part C: Earlier unclosed fill that changes the original opening fill's role/size invalidates the risk.
    store
        .insert_fills(&[
            NewFillInput {
                fill_id: "M-3".to_string(),
                order_id: None,
                sequence: Some(1),
                timestamp_utc: "2026-01-05T00:00:03Z".to_string(),
                account_id: "ACC-A".to_string(),
                contract: "SYN-Y".to_string(),
                side: Side::Buy,
                quantity: "2".to_string(),
                price: "100".to_string(),
                commission: Some("0".to_string()),
                fee: Some("0".to_string()),
            },
            NewFillInput {
                fill_id: "M-4".to_string(),
                order_id: None,
                sequence: Some(2),
                timestamp_utc: "2026-01-05T00:00:04Z".to_string(),
                account_id: "ACC-A".to_string(),
                contract: "SYN-Y".to_string(),
                side: Side::Sell,
                quantity: "2".to_string(),
                price: "105".to_string(),
                commission: Some("0".to_string()),
                fee: Some("0".to_string()),
            },
        ])
        .expect("insert SYN-Y round trip");

    store.recalculate_all().expect("recalc SYN-Y");
    store
        .upsert_trade_risk(&TradeRiskInput {
            account_id: "ACC-A".to_string(),
            contract: "SYN-Y".to_string(),
            opening_fill_id: "M-3".to_string(),
            currency: "USD".to_string(),
            initial_risk: Some("4".to_string()),
        })
        .expect("assign risk on M-3");

    // Insert earlier Sell 1 at 00:00:01 so M-3 (Buy 2) turns into ReversalClose(1) + ReversalOpen(1).
    store
        .insert_fill(&NewFillInput {
            fill_id: "M-0".to_string(),
            order_id: None,
            sequence: Some(1),
            timestamp_utc: "2026-01-05T00:00:01Z".to_string(),
            account_id: "ACC-A".to_string(),
            contract: "SYN-Y".to_string(),
            side: Side::Sell,
            quantity: "1".to_string(),
            price: "102".to_string(),
            commission: Some("0".to_string()),
            fee: Some("0".to_string()),
        })
        .expect("insert earlier opposite unclosed fill");

    let after_merge = store.recalculate_all().expect("recalc after merge");
    let syn_y_trades: Vec<_> = after_merge
        .trades
        .iter()
        .filter(|t| t.contract == "SYN-Y")
        .collect();
    // Sell 1 (M-0) -> Buy 2 (M-3 reversal to Long 1) -> Sell 2 (M-4 reversal to Short 1) = 3 trades.
    assert_eq!(syn_y_trades.len(), 3);
    for trade in syn_y_trades {
        assert_eq!(
            trade.initial_risk, None,
            "invalidated risk must not transfer to restructured trade"
        );
        assert_eq!(trade.r_multiple, RMultiple::NotCalculable);
    }

    let m3_risk = store
        .list_trade_risks(Some("ACC-A"))
        .expect("list risks")
        .into_iter()
        .find(|r| r.contract == "SYN-Y" && r.opening_fill_id == "M-3")
        .expect("M-3 risk row exists");
    assert_eq!(
        m3_risk.trade_id, None,
        "restructured trade risk must be explicitly invalidated (trade_id = None)"
    );
    store.integrity_check().expect("integrity check");
}

#[test]
fn execution_sequence_enforces_safe_ipc_integer_bound() {
    let temp_dir = TempDir::new().expect("create temp dir");
    let db_path = temp_dir.path().join("filljournal.sqlite3");
    let mut store = JournalStore::open(&db_path).expect("open temp store");

    create_account(&mut store, "DEMO-SEQ", "Sequence Test", AccountKind::Demo);
    create_instrument(&mut store, "SYN-SEQ", "SYN-SEQ", "USD", "1", Some("0.01"));

    // Maximum JavaScript safe integer (2^53 - 1) is preserved losslessly through SQLite and calc.
    let saved = store
        .insert_fill(&NewFillInput {
            fill_id: "SEQ-MAX".to_string(),
            order_id: None,
            sequence: Some(MAX_SAFE_SEQUENCE),
            timestamp_utc: "2026-01-05T14:30:00Z".to_string(),
            account_id: "DEMO-SEQ".to_string(),
            contract: "SYN-SEQ".to_string(),
            side: Side::Buy,
            quantity: "1".to_string(),
            price: "100".to_string(),
            commission: Some("0".to_string()),
            fee: Some("0".to_string()),
        })
        .expect("max safe sequence succeeds");
    assert_eq!(saved.sequence, Some(MAX_SAFE_SEQUENCE));

    let calc = store.recalculate_all().expect("recalculate");
    assert_eq!(calc.trades[0].legs[0].sequence, Some(MAX_SAFE_SEQUENCE));
    assert_eq!(
        store.list_trades(None).expect("list trades")[0].legs[0].sequence,
        Some(MAX_SAFE_SEQUENCE)
    );

    // Sequences beyond 2^53 - 1 (e.g. 9007199254740993) are rejected explicitly rather than rounded.
    for unsafe_seq in [MAX_SAFE_SEQUENCE + 1, 9_007_199_254_740_993_u64] {
        let err = store
            .insert_fill(&NewFillInput {
                fill_id: format!("SEQ-{unsafe_seq}"),
                order_id: None,
                sequence: Some(unsafe_seq),
                timestamp_utc: "2026-01-05T14:31:00Z".to_string(),
                account_id: "DEMO-SEQ".to_string(),
                contract: "SYN-SEQ".to_string(),
                side: Side::Buy,
                quantity: "1".to_string(),
                price: "100".to_string(),
                commission: Some("0".to_string()),
                fee: Some("0".to_string()),
            })
            .expect_err("unsafe sequence must be rejected");
        assert!(
            matches!(
                err,
                StorageError::Validation {
                    field: "sequence",
                    ..
                }
            ),
            "expected sequence validation error, got: {err}"
        );
    }

    // SQLite CHECK constraint also blocks unsafe sequences on direct SQL inserts.
    drop(store);
    let raw = Connection::open(&db_path).expect("open raw");
    raw.execute_batch("PRAGMA foreign_keys = ON;")
        .expect("enable fk");
    assert!(
        raw.execute(
            "INSERT INTO fills (
                account_id, contract, fill_id, order_id, sequence,
                timestamp_utc, timestamp_secs, timestamp_subsec_nanos,
                side, quantity, price, commission, fee, created_at_utc
             ) VALUES (
                'DEMO-SEQ', 'SYN-SEQ', 'SEQ-RAW', NULL, 9007199254740993,
                '2026-01-05T14:32:00Z', 1767623520, 0,
                'buy', '1', '100', '0', '0', '2026-01-05T14:32:00Z'
             );",
            [],
        )
        .is_err(),
        "SQLite CHECK constraint must reject unsafe IPC sequence 9007199254740993"
    );
}

#[test]
fn editing_or_deleting_risk_after_historical_backfill_targets_original_opening_fill() {
    let mut temp = open_temp_store();
    let store = &mut temp.store;

    create_account(store, "ACC-A", "Account A", AccountKind::Demo);
    create_instrument(store, "SYN-X", "SYN-X", "USD", "1", Some("0.01"));

    // Record round trip opened by F-3 and assign USD 5 risk.
    store
        .insert_fills(&[
            NewFillInput {
                fill_id: "F-3".to_string(),
                order_id: None,
                sequence: Some(1),
                timestamp_utc: "2026-01-05T00:00:03Z".to_string(),
                account_id: "ACC-A".to_string(),
                contract: "SYN-X".to_string(),
                side: Side::Buy,
                quantity: "1".to_string(),
                price: "100".to_string(),
                commission: Some("0".to_string()),
                fee: Some("0".to_string()),
            },
            NewFillInput {
                fill_id: "F-4".to_string(),
                order_id: None,
                sequence: Some(2),
                timestamp_utc: "2026-01-05T00:00:04Z".to_string(),
                account_id: "ACC-A".to_string(),
                contract: "SYN-X".to_string(),
                side: Side::Sell,
                quantity: "1".to_string(),
                price: "114".to_string(),
                commission: Some("0".to_string()),
                fee: Some("0".to_string()),
            },
        ])
        .expect("insert F-3..F-4");

    store.recalculate_all().expect("initial recalc");
    store
        .upsert_trade_risk(&TradeRiskInput {
            account_id: "ACC-A".to_string(),
            contract: "SYN-X".to_string(),
            opening_fill_id: "F-3".to_string(),
            currency: "USD".to_string(),
            initial_risk: Some("5".to_string()),
        })
        .expect("assign USD 5 to F-3");

    // Insert an earlier round trip opened by F-1, WITHOUT recalculating yet.
    store
        .insert_fills(&[
            NewFillInput {
                fill_id: "F-1".to_string(),
                order_id: None,
                sequence: Some(1),
                timestamp_utc: "2026-01-05T00:00:01Z".to_string(),
                account_id: "ACC-A".to_string(),
                contract: "SYN-X".to_string(),
                side: Side::Buy,
                quantity: "1".to_string(),
                price: "90".to_string(),
                commission: Some("0".to_string()),
                fee: Some("0".to_string()),
            },
            NewFillInput {
                fill_id: "F-2".to_string(),
                order_id: None,
                sequence: Some(2),
                timestamp_utc: "2026-01-05T00:00:02Z".to_string(),
                account_id: "ACC-A".to_string(),
                contract: "SYN-X".to_string(),
                side: Side::Sell,
                quantity: "1".to_string(),
                price: "97".to_string(),
                commission: Some("0".to_string()),
                fee: Some("0".to_string()),
            },
        ])
        .expect("insert earlier F-1..F-2");

    // Before recalculation, list_trade_risks exposes the stable opening_fill_id ("F-3")
    // and clears stale cached positional trade_id so it never misleads callers.
    let listed_before_recalc = store
        .list_trade_risks(Some("ACC-A"))
        .expect("list risks before recalc");
    assert_eq!(listed_before_recalc.len(), 1);
    assert_eq!(listed_before_recalc[0].opening_fill_id, "F-3");
    assert_eq!(listed_before_recalc[0].trade_id, None);
    assert_eq!(listed_before_recalc[0].initial_risk.as_deref(), Some("5"));

    // Edit the listed risk to USD 7 BEFORE recalculating, using its stable identity.
    let edited = store
        .upsert_trade_risk(&TradeRiskInput {
            account_id: listed_before_recalc[0].account_id.clone(),
            contract: listed_before_recalc[0].contract.clone(),
            opening_fill_id: listed_before_recalc[0].opening_fill_id.clone(),
            currency: listed_before_recalc[0].currency.clone(),
            initial_risk: Some("7".to_string()),
        })
        .expect("edit F-3 risk to USD 7");
    assert_eq!(edited.opening_fill_id, "F-3");
    assert_eq!(edited.trade_id.as_deref(), Some("ACC-A:SYN-X:2"));
    assert_eq!(edited.initial_risk.as_deref(), Some("7"));

    // Still only 1 stored risk row—F-1 must NOT have received a risk.
    let listed_after_edit = store
        .list_trade_risks(Some("ACC-A"))
        .expect("list risks after edit");
    assert_eq!(listed_after_edit.len(), 1);
    assert_eq!(listed_after_edit[0].opening_fill_id, "F-3");
    assert_eq!(listed_after_edit[0].initial_risk.as_deref(), Some("7"));

    // Recalculate: F-1 (#1) has no risk, F-3 (#2) has USD 7 risk and R = 14 / 7 = 2.
    let calc = store.recalculate_all().expect("recalculate");
    assert_eq!(calc.trades.len(), 2);
    assert_eq!(calc.trades[0].legs[0].fill_id, "F-1");
    assert_eq!(calc.trades[0].initial_risk, None);
    assert_eq!(calc.trades[0].r_multiple, RMultiple::NotCalculable);
    assert_eq!(calc.trades[1].legs[0].fill_id, "F-3");
    assert_eq!(calc.trades[1].initial_risk, Some(dec("7")));
    assert_eq!(calc.trades[1].r_multiple, RMultiple::Calculated(dec("2")));

    // Insert another earlier round trip without recalculating, then delete F-3's risk by stable anchor.
    store
        .insert_fills(&[
            NewFillInput {
                fill_id: "F-0A".to_string(),
                order_id: None,
                sequence: Some(1),
                timestamp_utc: "2026-01-05T00:00:00Z".to_string(),
                account_id: "ACC-A".to_string(),
                contract: "SYN-X".to_string(),
                side: Side::Buy,
                quantity: "1".to_string(),
                price: "80".to_string(),
                commission: Some("0".to_string()),
                fee: Some("0".to_string()),
            },
            NewFillInput {
                fill_id: "F-0B".to_string(),
                order_id: None,
                sequence: Some(2),
                timestamp_utc: "2026-01-05T00:00:00.5Z".to_string(),
                account_id: "ACC-A".to_string(),
                contract: "SYN-X".to_string(),
                side: Side::Sell,
                quantity: "1".to_string(),
                price: "82".to_string(),
                commission: Some("0".to_string()),
                fee: Some("0".to_string()),
            },
        ])
        .expect("insert F-0A..F-0B");

    assert!(store
        .delete_trade_risk(&TradeRiskAnchor {
            account_id: "ACC-A".to_string(),
            contract: "SYN-X".to_string(),
            opening_fill_id: "F-3".to_string(),
        })
        .expect("delete F-3 risk by stable anchor before recalc"));
    assert!(store
        .list_trade_risks(Some("ACC-A"))
        .expect("risks empty")
        .is_empty());
    let after_delete = store.recalculate_all().expect("recalculate after delete");
    assert!(after_delete
        .trades
        .iter()
        .all(|t| t.initial_risk.is_none() && t.r_multiple == RMultiple::NotCalculable));
    store.integrity_check().expect("integrity check");
}

#[test]
fn instrument_currency_update_rejects_conflicting_risks_atomically_and_preserves_recalculation() {
    let temp_dir = TempDir::new().expect("create temp dir");
    let db_path = temp_dir.path().join("filljournal.sqlite3");
    let mut store = JournalStore::open(&db_path).expect("open temp store");

    create_account(&mut store, "ACC-A", "Account A", AccountKind::Demo);
    create_account(&mut store, "ACC-B", "Account B", AccountKind::Demo);
    create_instrument(&mut store, "SYN-X", "SYN-X", "USD", "1", Some("0.01"));
    create_instrument(
        &mut store,
        "SYN-OTHER",
        "SYN-OTHER",
        "EUR",
        "1",
        Some("0.01"),
    );

    store
        .insert_fills(&[
            NewFillInput {
                fill_id: "A-1".to_string(),
                order_id: None,
                sequence: Some(1),
                timestamp_utc: "2026-01-05T00:00:01Z".to_string(),
                account_id: "ACC-A".to_string(),
                contract: "SYN-X".to_string(),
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
                timestamp_utc: "2026-01-05T00:00:02Z".to_string(),
                account_id: "ACC-A".to_string(),
                contract: "SYN-X".to_string(),
                side: Side::Sell,
                quantity: "1".to_string(),
                price: "110".to_string(),
                commission: Some("0".to_string()),
                fee: Some("0".to_string()),
            },
            NewFillInput {
                fill_id: "B-1".to_string(),
                order_id: None,
                sequence: Some(1),
                timestamp_utc: "2026-01-05T00:00:01Z".to_string(),
                account_id: "ACC-B".to_string(),
                contract: "SYN-OTHER".to_string(),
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
                timestamp_utc: "2026-01-05T00:00:02Z".to_string(),
                account_id: "ACC-B".to_string(),
                contract: "SYN-OTHER".to_string(),
                side: Side::Sell,
                quantity: "1".to_string(),
                price: "55".to_string(),
                commission: Some("0".to_string()),
                fee: Some("0".to_string()),
            },
        ])
        .expect("insert fills");

    store
        .upsert_trade_risk(&TradeRiskInput {
            account_id: "ACC-A".to_string(),
            contract: "SYN-X".to_string(),
            opening_fill_id: "A-1".to_string(),
            currency: "USD".to_string(),
            initial_risk: Some("5".to_string()),
        })
        .expect("assign USD 5 risk");

    // Updating SYN-X from USD to EUR while a USD risk exists must fail atomically.
    let err = store
        .update_instrument(&UpdateInstrumentInput {
            symbol: "SYN-X".to_string(),
            root_symbol: "SYN-X".to_string(),
            name: "Synthetic X".to_string(),
            asset_class: AssetClass::Future,
            currency: "EUR".to_string(),
            multiplier: "1".to_string(),
            tick_size: Some("0.01".to_string()),
        })
        .expect_err("currency change conflicting with stored risk must be rejected");
    assert!(matches!(
        err,
        StorageError::InstrumentCurrencyConflict {
            ref symbol,
            ref existing_currency,
            ref requested_currency,
            conflicting_risk_count: 1,
        } if symbol == "SYN-X" && existing_currency == "USD" && requested_currency == "EUR"
    ));

    // Instrument currency stayed USD, and global recalculation succeeds for all accounts.
    assert_eq!(
        store
            .get_instrument("SYN-X")
            .expect("get SYN-X")
            .expect("SYN-X exists")
            .currency,
        "USD"
    );
    let recalc_ok = store
        .recalculate_all()
        .expect("global recalculate succeeds after rejected currency update");
    assert_eq!(recalc_ok.trades.len(), 2);

    // After removing the conflicting USD risk, updating currency to EUR succeeds cleanly.
    store
        .delete_trade_risk(&TradeRiskAnchor {
            account_id: "ACC-A".to_string(),
            contract: "SYN-X".to_string(),
            opening_fill_id: "A-1".to_string(),
        })
        .expect("delete USD risk");

    let updated = store
        .update_instrument(&UpdateInstrumentInput {
            symbol: "SYN-X".to_string(),
            root_symbol: "SYN-X".to_string(),
            name: "Synthetic X EUR".to_string(),
            asset_class: AssetClass::Future,
            currency: "EUR".to_string(),
            multiplier: "1".to_string(),
            tick_size: Some("0.01".to_string()),
        })
        .expect("currency update succeeds once conflicting risk is removed");
    assert_eq!(updated.currency, "EUR");

    // Assign an EUR risk, then simulate direct SQL tampering of instrument currency to GBP:
    // recalculation still invalidates the mismatched risk rather than crashing unrelated accounts.
    store
        .upsert_trade_risk(&TradeRiskInput {
            account_id: "ACC-A".to_string(),
            contract: "SYN-X".to_string(),
            opening_fill_id: "A-1".to_string(),
            currency: "EUR".to_string(),
            initial_risk: Some("5".to_string()),
        })
        .expect("assign EUR risk");
    drop(store);

    {
        let raw = Connection::open(&db_path).expect("open raw");
        raw.execute(
            "UPDATE instruments SET currency = 'GBP' WHERE symbol = 'SYN-X';",
            [],
        )
        .expect("tamper instrument currency to GBP");
    }

    let mut reopened = JournalStore::open(&db_path).expect("reopen");
    let after_tamper = reopened.recalculate_all().expect(
        "global recalculation must not break unrelated accounts on mismatched risk currency",
    );
    let acc_a_trade = after_tamper
        .trades
        .iter()
        .find(|t| t.account_id == "ACC-A")
        .expect("ACC-A trade");
    assert_eq!(acc_a_trade.currency, "GBP");
    assert_eq!(acc_a_trade.initial_risk, None);
    assert_eq!(acc_a_trade.r_multiple, RMultiple::NotCalculable);

    let acc_b_trade = after_tamper
        .trades
        .iter()
        .find(|t| t.account_id == "ACC-B")
        .expect("ACC-B trade");
    assert_eq!(
        acc_b_trade.realized_net_pnl,
        MonetaryAmount::Known(dec("5"))
    );
    reopened.integrity_check().expect("integrity check");
}
