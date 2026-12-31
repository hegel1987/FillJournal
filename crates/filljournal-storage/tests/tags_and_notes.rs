use std::fs;
use std::path::Path;

use filljournal_calc::{Decimal, LegRole, PositionSide, Side};
use filljournal_import::{CsvMappingProfile, ImportInput, ImportPreviewOptions};
use filljournal_storage::{
    AccountKind, AssetClass, CreateAccountInput, CreateInstrumentInput, CreateTagInput,
    ImportConfirmationExpectation, JournalStore, NewFillInput, RenameTagInput, SetTradeNoteInput,
    StorageError, TagFilterMode, TradeIdentity, TradeLogQuery, TradeTagMutationInput,
    UpdateInstrumentInput, MAX_TAG_NAME_CHARS, MAX_TRADE_NOTE_BYTES,
};
use rusqlite::{Connection, OpenFlags};
use tempfile::TempDir;

fn open_temp_store() -> (TempDir, std::path::PathBuf, JournalStore) {
    let dir = TempDir::new().expect("create temp dir");
    let db_path = dir.path().join("filljournal.sqlite3");
    let store = JournalStore::open(&db_path).expect("open temp store");
    (dir, db_path, store)
}

fn wal_sidecars_exist(db_path: &Path) -> bool {
    let wal = format!("{}-wal", db_path.display());
    let shm = format!("{}-shm", db_path.display());
    let journal = format!("{}-journal", db_path.display());
    Path::new(&wal).exists() || Path::new(&shm).exists() || Path::new(&journal).exists()
}

fn dec(raw: &str) -> Decimal {
    Decimal::from_str_exact(raw).expect("exact test decimal")
}

fn seed_account(store: &mut JournalStore, account_id: &str) {
    store
        .create_account(&CreateAccountInput {
            account_id: account_id.to_string(),
            display_name: format!("Synthetic {account_id}"),
            account_kind: AccountKind::Demo,
            base_currency: "USD".to_string(),
            broker: Some("Synthetic Broker".to_string()),
            notes: None,
        })
        .expect("create account");
}

fn seed_instrument(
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

fn import_csv_batch(store: &mut JournalStore, label: &str, csv_body: &str) -> String {
    let mapping = CsvMappingProfile::from_json_str(
        &store
            .get_import_mapping("generic-executions-iso")
            .expect("get mapping")
            .expect("builtin mapping")
            .mapping_json,
    )
    .expect("parse mapping");
    let opts = ImportPreviewOptions::default();
    let preview = store
        .preview_csv_import(
            ImportInput::Bytes {
                label,
                bytes: csv_body.as_bytes(),
            },
            &mapping,
            &opts,
        )
        .expect("preview csv");
    assert!(
        preview.ready_to_import,
        "preview must be ready: {preview:?}"
    );
    let expectation = ImportConfirmationExpectation::from_preview(&preview).expect("expectation");
    let committed = store
        .confirm_csv_import(
            ImportInput::Bytes {
                label,
                bytes: csv_body.as_bytes(),
            },
            &mapping,
            &opts,
            &expectation,
        )
        .expect("confirm csv");
    committed.batch.expect("batch created").batch_id
}

#[test]
fn tags_crud_attachment_filtering_and_account_isolation() {
    let (_dir, db_path, mut store) = open_temp_store();
    seed_account(&mut store, "DEMO-A");
    seed_account(&mut store, "DEMO-B");
    seed_instrument(&mut store, "SYN-IDX", "SYN-IDX", "USD", "5");

    // Two distinct accounts sharing the exact same contract and fill IDs must remain isolated.
    store
        .insert_fills(&[
            NewFillInput {
                fill_id: "SHARED-OPEN-1".to_string(),
                order_id: None,
                sequence: Some(1),
                timestamp_utc: "2026-01-05T14:30:00Z".to_string(),
                account_id: "DEMO-A".to_string(),
                contract: "SYN-IDX".to_string(),
                side: Side::Buy,
                quantity: "1".to_string(),
                price: "4200".to_string(),
                commission: Some("1.00".to_string()),
                fee: Some("0.50".to_string()),
            },
            NewFillInput {
                fill_id: "SHARED-CLOSE-1".to_string(),
                order_id: None,
                sequence: Some(2),
                timestamp_utc: "2026-01-05T14:35:00Z".to_string(),
                account_id: "DEMO-A".to_string(),
                contract: "SYN-IDX".to_string(),
                side: Side::Sell,
                quantity: "1".to_string(),
                price: "4205".to_string(),
                commission: Some("1.00".to_string()),
                fee: Some("0.50".to_string()),
            },
            NewFillInput {
                fill_id: "SHARED-OPEN-1".to_string(),
                order_id: None,
                sequence: Some(1),
                timestamp_utc: "2026-01-05T14:30:00Z".to_string(),
                account_id: "DEMO-B".to_string(),
                contract: "SYN-IDX".to_string(),
                side: Side::Buy,
                quantity: "1".to_string(),
                price: "4200".to_string(),
                commission: Some("1.00".to_string()),
                fee: Some("0.50".to_string()),
            },
            NewFillInput {
                fill_id: "SHARED-CLOSE-1".to_string(),
                order_id: None,
                sequence: Some(2),
                timestamp_utc: "2026-01-05T14:35:00Z".to_string(),
                account_id: "DEMO-B".to_string(),
                contract: "SYN-IDX".to_string(),
                side: Side::Sell,
                quantity: "1".to_string(),
                price: "4195".to_string(),
                commission: Some("1.00".to_string()),
                fee: Some("0.50".to_string()),
            },
        ])
        .expect("insert fills");
    let calc = store.recalculate_all().expect("recalculate");
    assert_eq!(calc.trades.len(), 2);

    let id_a = TradeIdentity::from_trade(
        calc.trades
            .iter()
            .find(|t| t.account_id == "DEMO-A")
            .expect("trade A"),
    )
    .expect("identity A");
    let id_b = TradeIdentity::from_trade(
        calc.trades
            .iter()
            .find(|t| t.account_id == "DEMO-B")
            .expect("trade B"),
    )
    .expect("identity B");

    // Create tags and reject case-insensitive duplicates and invalid names.
    let breakout = store
        .create_tag(&CreateTagInput {
            name: "  Breakout  ".to_string(),
        })
        .expect("create breakout");
    assert_eq!(breakout.name, "Breakout");
    assert_eq!(breakout.trade_count, 0);

    let pullback = store
        .create_tag(&CreateTagInput {
            name: "pullback".to_string(),
        })
        .expect("create pullback");
    let rules = store
        .create_tag(&CreateTagInput {
            name: "Rules Followed".to_string(),
        })
        .expect("create rules");

    assert!(matches!(
        store.create_tag(&CreateTagInput {
            name: "breakout".to_string()
        }),
        Err(StorageError::DuplicateTag { .. })
    ));
    assert!(matches!(
        store.create_tag(&CreateTagInput {
            name: "   ".to_string()
        }),
        Err(StorageError::Validation { field: "name", .. })
    ));
    assert!(matches!(
        store.create_tag(&CreateTagInput {
            name: "bad\nname".to_string()
        }),
        Err(StorageError::Validation { field: "name", .. })
    ));
    assert!(matches!(
        store.create_tag(&CreateTagInput {
            name: "x".repeat(MAX_TAG_NAME_CHARS + 1)
        }),
        Err(StorageError::Validation { field: "name", .. })
    ));

    // Attach tags: DEMO-A gets [Breakout, Rules Followed]; DEMO-B gets [pullback].
    let ann_a = store
        .attach_trade_tag(&TradeTagMutationInput {
            expected_identity: id_a.clone(),
            tag_id: breakout.tag_id,
        })
        .expect("attach breakout to A");
    assert_eq!(ann_a.tags.len(), 1);
    // Idempotent re-attach does not duplicate.
    let ann_a_dup = store
        .attach_trade_tag(&TradeTagMutationInput {
            expected_identity: id_a.clone(),
            tag_id: breakout.tag_id,
        })
        .expect("idempotent attach");
    assert_eq!(ann_a_dup.tags.len(), 1);

    let ann_a = store
        .attach_trade_tag(&TradeTagMutationInput {
            expected_identity: id_a.clone(),
            tag_id: rules.tag_id,
        })
        .expect("attach rules to A");
    assert_eq!(ann_a.tags.len(), 2);

    store
        .attach_trade_tag(&TradeTagMutationInput {
            expected_identity: id_b.clone(),
            tag_id: pullback.tag_id,
        })
        .expect("attach pullback to B");

    // Verify account isolation on identical opening_fill_id.
    let read_b = store
        .get_trade_annotations(&id_b)
        .expect("get B annotations")
        .expect("B exists");
    assert_eq!(read_b.tags.len(), 1);
    assert_eq!(read_b.tags[0].name, "pullback");
    assert!(read_b.note.is_none());

    // Set note on DEMO-A with raw HTML / script content — stored verbatim without executing.
    let malicious_note =
        "<script>alert('xss')</script>\n<img src=x onerror=alert(1)>\n**Safe** review";
    let saved_note = store
        .set_trade_note(&SetTradeNoteInput {
            expected_identity: id_a.clone(),
            body: malicious_note.to_string(),
        })
        .expect("save note");
    assert_eq!(saved_note.body, malicious_note);

    // Note validation bounds.
    assert!(matches!(
        store.set_trade_note(&SetTradeNoteInput {
            expected_identity: id_a.clone(),
            body: "   \n\t  ".to_string(),
        }),
        Err(StorageError::Validation { field: "body", .. })
    ));
    assert!(matches!(
        store.set_trade_note(&SetTradeNoteInput {
            expected_identity: id_a.clone(),
            body: "bad\0nul".to_string(),
        }),
        Err(StorageError::Validation { field: "body", .. })
    ));
    assert!(matches!(
        store.set_trade_note(&SetTradeNoteInput {
            expected_identity: id_a.clone(),
            body: "a".repeat(MAX_TRADE_NOTE_BYTES + 1),
        }),
        Err(StorageError::Validation { field: "body", .. })
    ));

    // Filter by single tag, multiple tags (All vs Any), and invalid tag_id.
    let changes_before_queries = store.total_changes();
    let by_breakout = store
        .query_trades(&TradeLogQuery {
            tag_ids: vec![breakout.tag_id],
            ..Default::default()
        })
        .expect("filter by breakout");
    assert_eq!(by_breakout.total_items, 1);
    assert_eq!(by_breakout.items[0].account_id, "DEMO-A");
    assert!(by_breakout.items[0].has_note);
    assert_eq!(by_breakout.items[0].tags.len(), 2);

    let by_all_two = store
        .query_trades(&TradeLogQuery {
            tag_ids: vec![breakout.tag_id, rules.tag_id],
            tag_match_mode: TagFilterMode::All,
            ..Default::default()
        })
        .expect("filter all two");
    assert_eq!(by_all_two.total_items, 1);
    assert_eq!(by_all_two.items[0].account_id, "DEMO-A");

    let by_all_disjoint = store
        .query_trades(&TradeLogQuery {
            tag_ids: vec![breakout.tag_id, pullback.tag_id],
            tag_match_mode: TagFilterMode::All,
            ..Default::default()
        })
        .expect("filter all disjoint");
    assert_eq!(by_all_disjoint.total_items, 0);

    let by_any_disjoint = store
        .query_trades(&TradeLogQuery {
            tag_ids: vec![breakout.tag_id, pullback.tag_id],
            tag_match_mode: TagFilterMode::Any,
            ..Default::default()
        })
        .expect("filter any disjoint");
    assert_eq!(by_any_disjoint.total_items, 2);

    assert!(matches!(
        store.query_trades(&TradeLogQuery {
            tag_ids: vec![0],
            ..Default::default()
        }),
        Err(StorageError::Validation {
            field: "tag_ids",
            ..
        })
    ));
    assert_eq!(
        store.total_changes(),
        changes_before_queries,
        "query_trades with tag filters must remain strictly read-only"
    );

    // Rename tag (case-only and full rename) updates attached trade displays and rejects conflicts.
    let case_renamed = store
        .rename_tag(&RenameTagInput {
            tag_id: pullback.tag_id,
            name: "Pullback".to_string(),
        })
        .expect("case-only rename");
    assert_eq!(case_renamed.name, "Pullback");
    assert_eq!(case_renamed.trade_count, 1);

    let renamed = store
        .rename_tag(&RenameTagInput {
            tag_id: breakout.tag_id,
            name: "Opening Range Breakout".to_string(),
        })
        .expect("rename breakout");
    assert_eq!(renamed.name, "Opening Range Breakout");
    assert_eq!(renamed.trade_count, 1);

    assert!(matches!(
        store.rename_tag(&RenameTagInput {
            tag_id: pullback.tag_id,
            name: "opening range breakout".to_string(),
        }),
        Err(StorageError::DuplicateTag { .. })
    ));

    let after_rename = store
        .get_trade_annotations(&id_a)
        .expect("get annotations after rename")
        .expect("exists");
    assert!(after_rename
        .tags
        .iter()
        .any(|t| t.tag_id == breakout.tag_id && t.name == "Opening Range Breakout"));

    // Detach one tag from A and delete another tag globally.
    let after_detach = store
        .detach_trade_tag(&TradeTagMutationInput {
            expected_identity: id_a.clone(),
            tag_id: rules.tag_id,
        })
        .expect("detach rules");
    assert_eq!(after_detach.tags.len(), 1);
    assert_eq!(after_detach.tags[0].tag_id, breakout.tag_id);

    assert!(store.delete_tag(pullback.tag_id).expect("delete pullback"));
    assert!(matches!(
        store.delete_tag(pullback.tag_id),
        Err(StorageError::TagNotFound { .. })
    ));
    let read_b_after = store
        .get_trade_annotations(&id_b)
        .expect("read B after tag delete")
        .expect("B exists");
    assert!(read_b_after.tags.is_empty());

    // Delete note on A.
    assert!(store.delete_trade_note(&id_a).expect("delete note"));
    assert!(matches!(
        store.delete_trade_note(&id_a),
        Err(StorageError::TradeNoteNotFound { .. })
    ));
    assert!(store
        .get_trade_annotations(&id_a)
        .expect("get annotations after note delete")
        .expect("exists")
        .note
        .is_none());

    // Verify open_readonly reads tags and annotations with zero disk modification.
    store.integrity_check().expect("integrity check");
    drop(store);

    let bytes_before = fs::read(&db_path).expect("read before");
    let ro = JournalStore::open_readonly(&db_path).expect("open readonly");
    let ro_tags = ro.list_tags().expect("readonly list tags");
    assert_eq!(ro_tags.len(), 2);
    let ro_page = ro
        .query_trades(&TradeLogQuery {
            tag_ids: vec![breakout.tag_id],
            ..Default::default()
        })
        .expect("readonly query by tag");
    assert_eq!(ro_page.total_items, 1);
    assert_eq!(ro_page.items[0].tags[0].name, "Opening Range Breakout");
    let ro_ann = ro
        .get_trade_annotations(&id_a)
        .expect("readonly annotations")
        .expect("exists");
    assert_eq!(ro_ann.tags.len(), 1);
    drop(ro);

    assert_eq!(fs::read(&db_path).expect("read after"), bytes_before);
    assert!(!wal_sidecars_exist(&db_path));

    // Verify zero REAL columns exist in the v4 schema tables.
    let raw = Connection::open_with_flags(&db_path, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .expect("open raw readonly");
    for table in ["tags", "trade_tags", "trade_notes"] {
        let mut stmt = raw
            .prepare(&format!("PRAGMA table_info({table});"))
            .expect("table_info");
        let col_types: Vec<String> = stmt
            .query_map([], |row| row.get::<_, String>(2))
            .expect("query cols")
            .map(|r| r.expect("col type"))
            .collect();
        assert!(!col_types.is_empty());
        assert!(
            col_types
                .iter()
                .all(|ty| !ty.eq_ignore_ascii_case("REAL") && !ty.eq_ignore_ascii_case("FLOAT")),
            "table {table} must never use REAL columns: {col_types:?}"
        );
    }
}

#[test]
fn tags_and_notes_survive_recalculation_batch_undo_and_instrument_updates() {
    let (_dir, _db_path, mut store) = open_temp_store();
    seed_account(&mut store, "DEMO-A");
    seed_instrument(&mut store, "SYN-IDX", "SYN-IDX", "USD", "5");

    // Batch 1: Trade 1 (positional DEMO-A:SYN-IDX:1, opening fill B1-OPEN).
    let batch1_id = import_csv_batch(
        &mut store,
        "batch1.csv",
        concat!(
            "fill_id,timestamp,account_id,contract,side,quantity,price,commission,fee\n",
            "B1-OPEN,2026-01-05T14:30:00Z,DEMO-A,SYN-IDX,buy,1,4200,1.00,0.50\n",
            "B1-CLOSE,2026-01-05T14:35:00Z,DEMO-A,SYN-IDX,sell,1,4204,1.00,0.50\n",
        ),
    );

    // Batch 2: Trade 2 (positional DEMO-A:SYN-IDX:2, opening fill B2-OPEN).
    let _batch2_id = import_csv_batch(
        &mut store,
        "batch2.csv",
        concat!(
            "fill_id,timestamp,account_id,contract,side,quantity,price,commission,fee\n",
            "B2-OPEN,2026-01-05T15:00:00Z,DEMO-A,SYN-IDX,buy,2,4210,2.00,1.00\n",
            "B2-CLOSE,2026-01-05T15:10:00Z,DEMO-A,SYN-IDX,sell,2,4215,2.00,1.00\n",
        ),
    );

    let initial_trades = store.list_trades(Some("DEMO-A")).expect("initial trades");
    assert_eq!(initial_trades.len(), 2);
    assert_eq!(initial_trades[0].trade_id, "DEMO-A:SYN-IDX:1");
    assert_eq!(initial_trades[0].legs[0].fill_id, "B1-OPEN");
    assert_eq!(initial_trades[1].trade_id, "DEMO-A:SYN-IDX:2");
    assert_eq!(initial_trades[1].legs[0].fill_id, "B2-OPEN");

    let id_t1 = TradeIdentity::from_trade(&initial_trades[0]).expect("id t1");
    let id_t2 = TradeIdentity::from_trade(&initial_trades[1]).expect("id t2");

    let tag_b1_only = store
        .create_tag(&CreateTagInput {
            name: "Batch1Only".to_string(),
        })
        .expect("create tag 1");
    let tag_breakout = store
        .create_tag(&CreateTagInput {
            name: "Breakout".to_string(),
        })
        .expect("create tag 2");
    let tag_planned = store
        .create_tag(&CreateTagInput {
            name: "Planned".to_string(),
        })
        .expect("create tag 3");

    // Tag and annotate Trade 1 (which will be deleted by Batch 1 undo).
    store
        .attach_trade_tag(&TradeTagMutationInput {
            expected_identity: id_t1.clone(),
            tag_id: tag_b1_only.tag_id,
        })
        .expect("attach tag to t1");
    store
        .set_trade_note(&SetTradeNoteInput {
            expected_identity: id_t1.clone(),
            body: "Batch 1 trade note — must NOT leak onto Trade 2 after undo.".to_string(),
        })
        .expect("note t1");

    // Tag and annotate Trade 2 (which will be renumbered from #2 to #1 after Batch 1 undo!).
    store
        .attach_trade_tag(&TradeTagMutationInput {
            expected_identity: id_t2.clone(),
            tag_id: tag_breakout.tag_id,
        })
        .expect("attach breakout to t2");
    store
        .attach_trade_tag(&TradeTagMutationInput {
            expected_identity: id_t2.clone(),
            tag_id: tag_planned.tag_id,
        })
        .expect("attach planned to t2");
    let t2_note_body = "Trade 2 survives renumbering, undo, and instrument recalculation.";
    store
        .set_trade_note(&SetTradeNoteInput {
            expected_identity: id_t2.clone(),
            body: t2_note_body.to_string(),
        })
        .expect("note t2");

    // 1. Explicit full recalculation preserves tags & notes.
    store.recalculate_all().expect("recalculate all");
    let after_recalc = store
        .get_trade_annotations(&id_t2)
        .expect("annotations after recalc")
        .expect("t2 exists");
    assert_eq!(after_recalc.tags.len(), 2);
    assert_eq!(after_recalc.note.as_ref().expect("note").body, t2_note_body);

    // 2. Undo Batch 1: Trade 1 is deleted, Trade 2 is renumbered to DEMO-A:SYN-IDX:1!
    store.undo_import_batch(&batch1_id).expect("undo batch 1");

    let trades_after_undo = store
        .list_trades(Some("DEMO-A"))
        .expect("trades after undo");
    assert_eq!(trades_after_undo.len(), 1);
    assert_eq!(
        trades_after_undo[0].trade_id, "DEMO-A:SYN-IDX:1",
        "Trade 2 must now occupy positional ID #1"
    );
    assert_eq!(trades_after_undo[0].legs[0].fill_id, "B2-OPEN");

    // Trade 2 keeps BOTH its tags and note, and did NOT inherit Trade 1's tag or note.
    let ann_after_undo = store
        .get_trade_annotations(&id_t2)
        .expect("annotations after undo")
        .expect("t2 still exists");
    let tag_names: Vec<&str> = ann_after_undo
        .tags
        .iter()
        .map(|t| t.name.as_str())
        .collect();
    assert_eq!(tag_names, vec!["Breakout", "Planned"]);
    assert_eq!(
        ann_after_undo.note.as_ref().expect("t2 note survived").body,
        t2_note_body
    );

    // Trade 1's deleted identity returns None and rejects stale writes.
    assert_eq!(store.get_trade_annotations(&id_t1).expect("t1 gone"), None);
    assert!(matches!(
        store.set_trade_note(&SetTradeNoteInput {
            expected_identity: id_t1.clone(),
            body: "stale write to deleted trade".to_string(),
        }),
        Err(StorageError::TradeNotFound { .. })
    ));

    // Batch1Only tag now has 0 active trades and filtering by Breakout returns renumbered Trade 2.
    let all_tags = store.list_tags().expect("list tags after undo");
    assert_eq!(
        all_tags
            .iter()
            .find(|t| t.tag_id == tag_b1_only.tag_id)
            .expect("b1 tag")
            .trade_count,
        0
    );
    let filtered = store
        .query_trades(&TradeLogQuery {
            tag_ids: vec![tag_breakout.tag_id],
            ..Default::default()
        })
        .expect("filter breakout after undo");
    assert_eq!(filtered.total_items, 1);
    assert_eq!(filtered.items[0].trade_id, "DEMO-A:SYN-IDX:1");
    assert_eq!(filtered.items[0].opening_fill_id, "B2-OPEN");
    assert!(filtered.items[0].has_note);

    // 3. Instrument update changing multiplier (5 -> 10) recalculates gross P&L (50 -> 100):
    // tags and notes MUST survive!
    store
        .update_instrument(&UpdateInstrumentInput {
            symbol: "SYN-IDX".to_string(),
            root_symbol: "SYN-IDX".to_string(),
            name: "Synthetic Index Updated Multiplier".to_string(),
            asset_class: AssetClass::Future,
            currency: "USD".to_string(),
            multiplier: "10".to_string(),
            tick_size: Some("0.25".to_string()),
        })
        .expect("update instrument multiplier");

    let after_mult_trade = store
        .get_trade_by_identity(&id_t2)
        .expect("get trade after multiplier")
        .expect("exists");
    assert_eq!(after_mult_trade.realized_gross_pnl, dec("100"));
    let ann_after_mult = store
        .get_trade_annotations(&id_t2)
        .expect("annotations after multiplier")
        .expect("exists");
    assert_eq!(ann_after_mult.tags.len(), 2);
    assert_eq!(
        ann_after_mult.note.as_ref().expect("note").body,
        t2_note_body
    );

    // 4. Instrument update changing root_symbol AND currency (USD -> EUR, no conflicting risks):
    // recalculates trade currency to EUR; tags and notes MUST still survive!
    store
        .update_instrument(&UpdateInstrumentInput {
            symbol: "SYN-IDX".to_string(),
            root_symbol: "SYN-EURO".to_string(),
            name: "Synthetic Euro Index".to_string(),
            asset_class: AssetClass::Future,
            currency: "EUR".to_string(),
            multiplier: "10".to_string(),
            tick_size: Some("0.25".to_string()),
        })
        .expect("update instrument root_symbol and currency");

    // Stale USD identity is cleanly rejected with TradeIdentityMismatch.
    assert!(matches!(
        store.set_trade_note(&SetTradeNoteInput {
            expected_identity: id_t2.clone(),
            body: "stale USD write".to_string(),
        }),
        Err(StorageError::TradeIdentityMismatch { .. })
    ));

    // Updated EUR identity retains BOTH tags and note verbatim.
    let id_t2_eur = TradeIdentity {
        currency: "EUR".to_string(),
        ..id_t2.clone()
    };
    let ann_after_eur = store
        .get_trade_annotations(&id_t2_eur)
        .expect("annotations after currency change")
        .expect("exists");
    let eur_tag_names: Vec<&str> = ann_after_eur.tags.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(eur_tag_names, vec!["Breakout", "Planned"]);
    assert_eq!(
        ann_after_eur
            .note
            .as_ref()
            .expect("note survived EUR change")
            .body,
        t2_note_body
    );

    // 5. Importing an earlier batch temporarily merges B2-OPEN into an add leg, then undoing
    // that earlier batch restores B2-OPEN as opening fill WITH its surviving tags and note!
    let early_batch_id = import_csv_batch(
        &mut store,
        "early_merge.csv",
        concat!(
            "fill_id,timestamp,account_id,contract,side,quantity,price,commission,fee\n",
            "EARLY-OPEN,2026-01-05T14:55:00Z,DEMO-A,SYN-IDX,buy,1,4208,1.00,0.50\n",
        ),
    );

    // While merged, EARLY-OPEN opens the trade and does NOT inherit B2-OPEN's tags or note.
    let merged_page = store
        .query_trades(&TradeLogQuery::default())
        .expect("query merged");
    assert_eq!(merged_page.total_items, 1);
    assert_eq!(merged_page.items[0].opening_fill_id, "EARLY-OPEN");
    assert!(merged_page.items[0].tags.is_empty());
    assert!(!merged_page.items[0].has_note);

    // Undo the erroneous earlier batch -> B2-OPEN becomes the opening fill again and
    // its tags and note automatically re-appear intact!
    store
        .undo_import_batch(&early_batch_id)
        .expect("undo early merge batch");
    let restored = store
        .get_trade_annotations(&id_t2_eur)
        .expect("annotations restored")
        .expect("t2 restored");
    let restored_tags: Vec<&str> = restored.tags.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(restored_tags, vec!["Breakout", "Planned"]);
    assert_eq!(
        restored.note.as_ref().expect("note restored").body,
        t2_note_body
    );

    store.integrity_check().expect("final integrity check");
}

#[test]
fn stale_reversal_identity_rejects_tag_and_note_writes_while_existing_annotations_survive_undo() {
    let (_dir, _db_path, mut store) = open_temp_store();
    seed_account(&mut store, "DEMO-A");
    seed_instrument(&mut store, "SYN-IDX", "SYN-IDX", "USD", "5");

    let batch1_id = import_csv_batch(
        &mut store,
        "rev_b1.csv",
        concat!(
            "fill_id,timestamp,account_id,contract,side,quantity,price,commission,fee\n",
            "B1-SHORT-1,2026-01-05T14:30:00Z,DEMO-A,SYN-IDX,sell,1,4200,0,0\n",
        ),
    );
    let _batch2_id = import_csv_batch(
        &mut store,
        "rev_b2.csv",
        concat!(
            "fill_id,timestamp,account_id,contract,side,quantity,price,commission,fee\n",
            "B2-BUY-2,2026-01-05T14:35:00Z,DEMO-A,SYN-IDX,buy,2,4210,0,0\n",
            "B2-SELL-2,2026-01-05T14:40:00Z,DEMO-A,SYN-IDX,sell,2,4220,0,0\n",
        ),
    );

    let reversal_identity = TradeIdentity {
        account_id: "DEMO-A".to_string(),
        contract: "SYN-IDX".to_string(),
        opening_fill_id: "B2-BUY-2".to_string(),
        opening_side: PositionSide::Long,
        opening_role: LegRole::ReversalOpen,
        opening_quantity: "1".to_string(),
        currency: "USD".to_string(),
    };
    let tag = store
        .create_tag(&CreateTagInput {
            name: "Reversal".to_string(),
        })
        .expect("create tag");
    store
        .attach_trade_tag(&TradeTagMutationInput {
            expected_identity: reversal_identity.clone(),
            tag_id: tag.tag_id,
        })
        .expect("attach tag");
    store
        .set_trade_note(&SetTradeNoteInput {
            expected_identity: reversal_identity.clone(),
            body: "Opened via B2-BUY-2".to_string(),
        })
        .expect("set note");

    // Undo Batch 1: B2-BUY-2 now opens a regular 2-contract long trade.
    store.undo_import_batch(&batch1_id).expect("undo batch 1");

    // Writes using the stale reversal identity must be rejected inside the transaction.
    assert!(matches!(
        store.set_trade_note(&SetTradeNoteInput {
            expected_identity: reversal_identity.clone(),
            body: "stale overwrite".to_string(),
        }),
        Err(StorageError::TradeIdentityMismatch { .. })
    ));
    assert!(matches!(
        store.detach_trade_tag(&TradeTagMutationInput {
            expected_identity: reversal_identity.clone(),
            tag_id: tag.tag_id,
        }),
        Err(StorageError::TradeIdentityMismatch { .. })
    ));
    assert!(matches!(
        store.delete_trade_note(&reversal_identity),
        Err(StorageError::TradeIdentityMismatch { .. })
    ));

    // Reading with the refreshed live identity shows the saved tag and note survived.
    let new_identity = TradeIdentity {
        account_id: "DEMO-A".to_string(),
        contract: "SYN-IDX".to_string(),
        opening_fill_id: "B2-BUY-2".to_string(),
        opening_side: PositionSide::Long,
        opening_role: LegRole::Open,
        opening_quantity: "2".to_string(),
        currency: "USD".to_string(),
    };
    let survived = store
        .get_trade_annotations(&new_identity)
        .expect("get annotations with refreshed identity")
        .expect("exists");
    assert_eq!(survived.tags.len(), 1);
    assert_eq!(survived.tags[0].name, "Reversal");
    assert_eq!(
        survived.note.as_ref().expect("note survived").body,
        "Opened via B2-BUY-2"
    );
}

#[test]
fn interleaved_note_and_tag_mutations_across_trades_preserve_strict_identity_isolation() {
    let (_dir, _db_path, mut store) = open_temp_store();
    seed_account(&mut store, "DEMO-A");
    seed_account(&mut store, "DEMO-B");
    seed_instrument(&mut store, "SYN-IDX", "SYN-IDX", "USD", "5");

    store
        .insert_fills(&[
            NewFillInput {
                fill_id: "SHARED-OPEN".to_string(),
                order_id: None,
                sequence: Some(1),
                timestamp_utc: "2026-01-05T14:30:00Z".to_string(),
                account_id: "DEMO-A".to_string(),
                contract: "SYN-IDX".to_string(),
                side: Side::Buy,
                quantity: "1".to_string(),
                price: "4200".to_string(),
                commission: Some("1.00".to_string()),
                fee: Some("0.50".to_string()),
            },
            NewFillInput {
                fill_id: "SHARED-CLOSE".to_string(),
                order_id: None,
                sequence: Some(2),
                timestamp_utc: "2026-01-05T14:35:00Z".to_string(),
                account_id: "DEMO-A".to_string(),
                contract: "SYN-IDX".to_string(),
                side: Side::Sell,
                quantity: "1".to_string(),
                price: "4205".to_string(),
                commission: Some("1.00".to_string()),
                fee: Some("0.50".to_string()),
            },
            NewFillInput {
                fill_id: "SHARED-OPEN".to_string(),
                order_id: None,
                sequence: Some(1),
                timestamp_utc: "2026-01-05T14:30:00Z".to_string(),
                account_id: "DEMO-B".to_string(),
                contract: "SYN-IDX".to_string(),
                side: Side::Buy,
                quantity: "2".to_string(),
                price: "4200".to_string(),
                commission: Some("1.00".to_string()),
                fee: Some("0.50".to_string()),
            },
            NewFillInput {
                fill_id: "SHARED-CLOSE".to_string(),
                order_id: None,
                sequence: Some(2),
                timestamp_utc: "2026-01-05T14:35:00Z".to_string(),
                account_id: "DEMO-B".to_string(),
                contract: "SYN-IDX".to_string(),
                side: Side::Sell,
                quantity: "2".to_string(),
                price: "4204".to_string(),
                commission: Some("1.00".to_string()),
                fee: Some("0.50".to_string()),
            },
        ])
        .expect("insert fills");
    let calc = store.recalculate_all().expect("recalculate");

    let id_a = TradeIdentity::from_trade(
        calc.trades
            .iter()
            .find(|t| t.account_id == "DEMO-A")
            .expect("DEMO-A trade"),
    )
    .expect("id A");
    let id_b = TradeIdentity::from_trade(
        calc.trades
            .iter()
            .find(|t| t.account_id == "DEMO-B")
            .expect("DEMO-B trade"),
    )
    .expect("id B");

    let tag_a = store
        .create_tag(&CreateTagInput {
            name: "Alpha".to_string(),
        })
        .expect("create tag Alpha");
    let tag_b = store
        .create_tag(&CreateTagInput {
            name: "Beta".to_string(),
        })
        .expect("create tag Beta");

    // Seed DEMO-B note & tag, then write DEMO-A note & tag, detach DEMO-A tag, and delete DEMO-A note.
    store
        .set_trade_note(&SetTradeNoteInput {
            expected_identity: id_b.clone(),
            body: "DEMO-B private note".to_string(),
        })
        .expect("set B note");
    store
        .attach_trade_tag(&TradeTagMutationInput {
            expected_identity: id_b.clone(),
            tag_id: tag_b.tag_id,
        })
        .expect("attach B tag");

    store
        .set_trade_note(&SetTradeNoteInput {
            expected_identity: id_a.clone(),
            body: "DEMO-A private note".to_string(),
        })
        .expect("set A note");
    store
        .attach_trade_tag(&TradeTagMutationInput {
            expected_identity: id_a.clone(),
            tag_id: tag_a.tag_id,
        })
        .expect("attach A tag");

    // Cross-account wrong quantity identity is rejected atomically.
    let mismatched_b = TradeIdentity {
        opening_quantity: id_a.opening_quantity.clone(),
        ..id_b.clone()
    };
    assert!(matches!(
        store.set_trade_note(&SetTradeNoteInput {
            expected_identity: mismatched_b,
            body: "must be rejected".to_string(),
        }),
        Err(StorageError::TradeIdentityMismatch { .. })
    ));

    store
        .detach_trade_tag(&TradeTagMutationInput {
            expected_identity: id_a.clone(),
            tag_id: tag_a.tag_id,
        })
        .expect("detach A tag");
    store.delete_trade_note(&id_a).expect("delete A note");

    // DEMO-B retains its own note and tag untouched; DEMO-A has neither.
    let ann_b = store
        .get_trade_annotations(&id_b)
        .expect("get B annotations")
        .expect("B exists");
    assert_eq!(ann_b.tags.len(), 1);
    assert_eq!(ann_b.tags[0].name, "Beta");
    assert_eq!(
        ann_b.note.as_ref().expect("B note preserved").body,
        "DEMO-B private note"
    );

    let ann_a = store
        .get_trade_annotations(&id_a)
        .expect("get A annotations")
        .expect("A exists");
    assert!(ann_a.tags.is_empty());
    assert!(ann_a.note.is_none());
}
